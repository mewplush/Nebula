pub mod error;
pub mod lexer;
pub mod ast;
pub mod parser;
pub mod value;
pub mod interpreter;
pub mod resolver;
pub mod ir;
pub mod bytecode;
pub mod native;

/// Executa um programa Nebula. Roda numa thread com pilha grande para que
/// recursão profunda dê um erro do Nebula em vez de estourar a pilha do processo.
pub fn run(filename: &str, source: &str) -> Result<(), String> {
    run_bundled(filename, source, std::collections::HashMap::new())
}

/// Como `run`, mas com módulos já embutidos (usado pelo .exe gerado).
pub fn run_bundled(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let filename = filename.to_string();
    let source = source.to_string();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run_inner(&filename, &source, modules))
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o interpretador encerrou de forma inesperada".to_string()))
}

fn run_inner(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| e.to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| e.to_string())?;
    let _res = resolver::resolve(&ast, filename).map_err(|e| e.to_string())?;
    let mut interp = interpreter::Interpreter::new_with_file(filename);
    interp.bundle = modules;
    interp.run(&ast).map_err(|e| e.to_string())?;
    Ok(())
}

/// Como `run`, mas usando o backend IR (interpreter da IR, somente para teste).
pub fn run_ir(filename: &str, source: &str) -> Result<(), String> {
    run_ir_bundled(filename, source, std::collections::HashMap::new())
}

pub fn run_ir_bundled(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let filename = filename.to_string();
    let source = source.to_string();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run_ir_inner(&filename, &source, modules))
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o interpretador encerrou de forma inesperada".to_string()))
}

fn run_ir_inner(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let compiled = ir::compile_source(filename, source).map_err(|e| e.to_string())?;
    let mut interp = ir::IRInterp::new(modules);
    interp.run_compiled(compiled)
}

/// Compila e devolve a IR em texto legível (para `neb ir` / `neb build --emit-ir`).
pub fn emit_ir(filename: &str, source: &str) -> Result<String, String> {
    let compiled = ir::compile_source(filename, source).map_err(|e| e.to_string())?;
    Ok(ir::dump_module(&compiled))
}

pub fn check(filename: &str, source: &str) -> Result<(), String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| e.to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| e.to_string())?;
    let _res = resolver::resolve(&ast, filename).map_err(|e| e.to_string())?;
    Ok(())
}

/// Compila um programa inteiro (principal + todos os módulos importados,
/// onde quer que o import apareça) para módulos IR.
pub fn compile_module_list(filename: &str, source: &str) -> Result<Vec<(String, ir::IRModule)>, String> {
    use std::collections::{HashSet, VecDeque};
    let parse = |file: &str, src: &str| -> Result<Vec<ast::Stmt>, String> {
        let tokens = lexer::Lexer::new(file, src).tokenize().map_err(|e| e.to_string())?;
        parser::Parser::new_with_file(tokens, file).parse().map_err(|e| e.to_string())
    };
    let main_ast = parse(filename, source)?;
    let mut modules: Vec<(String, ir::IRModule)> = Vec::new();
    modules.push((String::new(), ir::compile_ast(&main_ast, filename).map_err(|e| e.to_string())?));
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let mut names = Vec::new();
    collect_import_names(&main_ast, &mut names);
    for n in names { queue.push_back((n, filename.to_string())); }
    let mut seen: HashSet<String> = HashSet::new();
    while let Some((name, importer)) = queue.pop_front() {
        if !seen.insert(name.clone()) { continue; }
        let (path, src) = interpreter::locate_module(&importer, &name)
            .ok_or_else(|| format!("Módulo '{}' não encontrado (importado em {})", name, importer))?;
        let mod_ast = parse(&path, &src)?;
        let mut sub = Vec::new();
        collect_import_names(&mod_ast, &mut sub);
        for n in sub { queue.push_back((n, path.clone())); }
        // módulos importados expõem só definições (mesma regra do interpretador de referência)
        let filtered: Vec<ast::Stmt> = mod_ast.into_iter().filter(|st| match st {
            ast::Stmt::FuncDef { .. } | ast::Stmt::ClassDef { .. } | ast::Stmt::Import { .. } => true,
            ast::Stmt::Decl { value, .. } => nebrt::ops::is_pure(value),
            _ => false,
        }).collect();
        let compiled = ir::compile_ast(&filtered, &path).map_err(|e| e.to_string())?;
        modules.push((name, compiled));
    }
    Ok(modules)
}

/// Compila um programa inteiro para bytecode. Devolve os bytes codificados.
pub fn compile_program_bytes(filename: &str, source: &str) -> Result<Vec<u8>, String> {
    let modules = compile_module_list(filename, source)?;
    Ok(bytecode::encode_program(&modules))
}

/// Compila um programa para a seção nativa (payload v3), com o bytecode embutido de fallback.
pub fn build_native_payload(filename: &str, source: &str) -> Result<(String, Vec<u8>), String> {
    let modules = compile_module_list(filename, source)?;
    let bytecode = bytecode::encode_program(&modules);
    let (section, _texts) = native::build_native_section(&modules, &bytecode)?;
    let name = std::path::Path::new(filename).file_name().and_then(|s| s.to_str()).unwrap_or("main.neb").to_string();
    Ok((name, section))
}

/// Texto CLIF + hex do código gerado (para `neb build --emit-asm`).
pub fn emit_asm(filename: &str, source: &str) -> Result<String, String> {
    let modules = compile_module_list(filename, source)?;
    let bytecode = bytecode::encode_program(&modules);
    let (_section, texts) = native::build_native_section(&modules, &bytecode)?;
    let mut out = String::new();
    for (i, (text, code)) in texts.iter().enumerate() {
        out.push_str(&format!("; funcao #{} ({} bytes)\n{}\n; hex: {}\n\n", i, code.len(), text, hex_prefix(code, 48)));
    }
    Ok(out)
}

fn hex_prefix(bytes: &[u8], max: usize) -> String {
    let n = bytes.len().min(max);
    let mut s = String::new();
    for b in &bytes[..n] { s.push_str(&format!("{:02x} ", b)); }
    if bytes.len() > max { s.push_str("..."); }
    s.trim_end().to_string()
}

/// Executa um programa no backend nativo (com fallback ao bytecode embutido
/// apenas quando o carregamento do código nativo falha).
pub fn run_native(filename: &str, source: &str) -> Result<(), String> {
    let modules = compile_module_list(filename, source)?;
    let bytecode = bytecode::encode_program(&modules);
    let (section, _texts) = native::build_native_section(&modules, &bytecode)?;
    execute_native_section(&section)
}

/// Executa uma seção nativa (payload v3) na thread de execução.
pub fn execute_native_section(section: &[u8]) -> Result<(), String> {
    let section = section.to_vec();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || match native::execute_native_section(&section) {
            native::NativeRun::Ran(r) => r,
            native::NativeRun::LoadFailed(bc) => {
                if bc.is_empty() {
                    Err("backend nativo indisponível nesta plataforma".to_string())
                } else {
                    bytecode::execute_program(&bc)
                }
            }
        })
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o backend nativo encerrou de forma inesperada".to_string()))
}

/// Como `compile_program_bytes`, devolvendo também o nome do arquivo principal (para o payload).
pub fn encode_program_for_file(filename: &str, source: &str) -> Result<(String, Vec<u8>), String> {
    let bytes = compile_program_bytes(filename, source)?;
    let name = std::path::Path::new(filename).file_name().and_then(|s| s.to_str()).unwrap_or("main.neb").to_string();
    Ok((name, bytes))
}

/// Executa um programa Nebula no backend VM (bytecode). Pilha grande como no `run`.
pub fn run_vm(filename: &str, source: &str) -> Result<(), String> {
    let bytes = compile_program_bytes(filename, source)?;
    execute_program_bytes(&bytes)
}

/// Executa bytes de bytecode (payload do .exe gerado) na thread de execução.
pub fn execute_program_bytes(bytes: &[u8]) -> Result<(), String> {
    let bytes = bytes.to_vec();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || bytecode::execute_program(&bytes))
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("a VM encerrou de forma inesperada".to_string()))
}

fn collect_import_names(stmts: &[ast::Stmt], out: &mut Vec<String>) {
    for st in stmts { collect_import_stmt(st, out); }
}

fn collect_import_stmt(st: &ast::Stmt, out: &mut Vec<String>) {
    use ast::Stmt as S;
    match st {
        S::Import { module, .. } => out.push(module.clone()),
        S::Expr(e) => collect_import_expr(e, out),
        S::Decl { value, .. } => collect_import_expr(value, out),
        S::Assign { value, .. } => collect_import_expr(value, out),
        S::MemberAssign { target, value, .. } => { collect_import_expr(target, out); collect_import_expr(value, out); }
        S::IndexAssign { target, index, value, .. } => { collect_import_expr(target, out); collect_import_expr(index, out); collect_import_expr(value, out); }
        S::If { cond, then_body, else_body, .. } => { collect_import_expr(cond, out); collect_import_names(then_body, out); collect_import_names(else_body, out); }
        S::While { cond, body, .. } => { collect_import_expr(cond, out); collect_import_names(body, out); }
        S::FuncDef { body, .. } => collect_import_names(body, out),
        S::Return(Some(e), _) => collect_import_expr(e, out),
        S::Return(None, _) => {}
        S::Block(s) => collect_import_names(s, out),
        S::ClassDef { methods, .. } => { for m in methods { collect_import_stmt(m, out); } }
        S::ForEach { iter, body, .. } => { collect_import_expr(iter, out); collect_import_names(body, out); }
        S::ForRange { start, end, step, body, .. } => {
            collect_import_expr(start, out); collect_import_expr(end, out);
            if let Some(s) = step { collect_import_expr(s, out); }
            collect_import_names(body, out);
        }
        S::Conferir { cond, msg, name, .. } => {
            collect_import_expr(cond, out);
            if let Some(e) = msg { collect_import_expr(e, out); }
            if let Some(e) = name { collect_import_expr(e, out); }
        }
        S::Raise { name, details, .. } => { collect_import_expr(name, out); collect_import_expr(details, out); }
        S::TryCatch { try_body, catch_body, .. } => { collect_import_names(try_body, out); collect_import_names(catch_body, out); }
        S::Switch { expr, cases, default, .. } => {
            collect_import_expr(expr, out);
            for (cv, body) in cases { collect_import_expr(cv, out); collect_import_names(body, out); }
            if let Some(b) = default { collect_import_names(b, out); }
        }
        S::Break(_) | S::Continue(_) => {}
    }
}

fn collect_import_expr(e: &ast::Expr, out: &mut Vec<String>) {
    use ast::Expr as E;
    match e {
        E::Lambda { body, .. } => collect_import_stmt(body, out),
        E::Unary { expr, .. } => collect_import_expr(expr, out),
        E::Binary { left, right, .. } => { collect_import_expr(left, out); collect_import_expr(right, out); }
        E::Assign { value, .. } => collect_import_expr(value, out),
        E::Call { callee, args, .. } => { collect_import_expr(callee, out); for a in args { collect_import_expr(a, out); } }
        E::List(items, _) => { for it in items { collect_import_expr(it, out); } }
        E::Dict(pairs, _) => { for (k, v) in pairs { collect_import_expr(k, out); collect_import_expr(v, out); } }
        E::Index { target, index, .. } => { collect_import_expr(target, out); collect_import_expr(index, out); }
        E::Member { target, .. } => collect_import_expr(target, out),
        E::IfExpr { cond, then_b, else_b, .. } => { collect_import_expr(cond, out); collect_import_expr(then_b, out); collect_import_expr(else_b, out); }
        _ => {}
    }
}

/// Coleta (recursivamente) os módulos importados por um programa, validando a sintaxe de cada um.
pub fn collect_modules(filename: &str, source: &str) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    collect_into(filename, source, &mut out)?;
    Ok(out)
}

fn collect_into(filename: &str, source: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| e.to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| e.to_string())?;
    for st in &ast {
        if let ast::Stmt::Import { module, .. } = st {
            if out.iter().any(|(m, _)| m == module) { continue; }
            let (found, src) = interpreter::locate_module(filename, module)
                .ok_or_else(|| format!("Módulo '{}' não encontrado (importado em {})", module, filename))?;
            out.push((module.clone(), src.clone()));
            collect_into(&found, &src, out)?;
        }
    }
    Ok(())
}