pub mod error;
pub mod lexer;
pub mod ast;
pub mod parser;
pub mod value;
pub mod interpreter;
pub mod resolver;
pub mod ir;
pub mod fmt;
pub mod dump;
pub mod bytecode;
pub mod native;

/// Executa um programa Nebula. Roda numa thread com pilha grande para que
/// recursão profunda dê um erro do Nebula em vez de estourar a pilha do processo.
pub fn run(filename: &str, source: &str) -> Result<(), String> {
    run_bundled(filename, source, std::collections::HashMap::new())
}

/// Como `run`, mas com módulos já embutidos (usado pelo .exe gerado).
pub fn run_bundled(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        return run_inner(filename, source, modules);
    }
    let filename = filename.to_string();
    let source = source.to_string();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run_inner(&filename, &source, modules))
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o interpretador encerrou de forma inesperada".to_string()))
}

fn run_inner(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| enrich(e, filename, source, &modules).to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| enrich(e, filename, source, &modules).to_string())?;
    let _res = resolver::resolve(&ast, filename).map_err(|e| enrich(e, filename, source, &modules).to_string())?;
    let bundle_clone = modules.clone();
    let mut interp = interpreter::Interpreter::new_with_file(filename);
    interp.bundle = modules;
    interp.run(&ast).map_err(|e| enrich(e, filename, source, &bundle_clone).to_string())?;
    Ok(())
}

/// Como `run`, mas usando o backend IR (interpreter da IR, somente para teste).
pub fn run_ir(filename: &str, source: &str) -> Result<(), String> {
    run_ir_bundled(filename, source, std::collections::HashMap::new())
}

pub fn run_ir_bundled(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        return run_ir_inner(filename, source, modules);
    }
    let filename = filename.to_string();
    let source = source.to_string();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run_ir_inner(&filename, &source, modules))
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o interpretador encerrou de forma inesperada".to_string()))
}

fn run_ir_inner(filename: &str, source: &str, modules: std::collections::HashMap<String, String>) -> Result<(), String> {
    let compiled = ir::compile_source(filename, source).map_err(|e| enrich(e, filename, source, &modules).to_string())?;
    let bundle_clone = modules.clone();
    let mut interp = ir::IRInterp::new(modules);
    interp.run_compiled(compiled).map_err(|e| enrich(e, filename, source, &bundle_clone).to_string())
}

/// Compila e devolve a IR em texto legível (para `neb ir` / `neb build --emit-ir`).
pub fn emit_ir(filename: &str, source: &str) -> Result<String, String> {
    let compiled = ir::compile_source(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    Ok(ir::dump_module(&compiled))
}

/// Anexa o trecho da linha do erro, quando a fonte está disponível
/// (principal, módulos do bundle ou arquivo em disco).
fn enrich(mut e: error::NebError, main_file: &str, main_source: &str, bundle: &std::collections::HashMap<String, String>) -> error::NebError {
    if e.source_line.is_some() || e.pos.is_none() { return e; }
    let src: Option<String> = if e.file == main_file {
        Some(main_source.to_string())
    } else if let Some(mname) = e.file.strip_suffix(".neb") {
        bundle.get(mname).cloned().or_else(|| std::fs::read_to_string(&e.file).ok())
    } else {
        std::fs::read_to_string(&e.file).ok()
    };
    if let Some(src) = src {
        e = e.with_snippet(&src);
    }
    e
}

/// Diagnóstico estruturado de `neb check` (Stage 9.3).
#[derive(Debug, Clone)]
pub struct CheckDiagnostic {
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    pub code: String,
    pub severity: String,
    pub message: String,
}

/// Análise completa via `nebanalysis` (linter NEB*, Stage 9.3).
pub fn check_diagnostics(filename: &str, source: &str) -> Result<Vec<CheckDiagnostic>, String> {
    let overlay = nebanalysis::Overlay::new();
    let analysis = nebanalysis::analyze_text(filename, source, &overlay);
    let mut out: Vec<CheckDiagnostic> = Vec::new();
    for d in &analysis.diagnostics {
        out.push(CheckDiagnostic {
            file: filename.to_string(),
            line: d.line,
            column: d.col,
            end_line: d.end_line,
            end_column: d.end_col,
            code: d.code.clone(),
            severity: d.severity.as_str().to_string(),
            message: d.message.clone(),
        });
    }
    out.sort_by(|a, b| (a.line, a.column, a.code.clone()).cmp(&(b.line, b.column, b.code.clone())));
    Ok(out)
}

/// Formata um diagnóstico como o S0 (tipo: msg + Arquivo + trecho).
pub fn format_check_diagnostic(d: &CheckDiagnostic, source: &str) -> String {
    let sev_name = match d.severity.as_str() {
        "erro" => "Erro de Sintaxe",
        "aviso" => "Aviso",
        _ => "Dica",
    };
    let code_part = if d.code.is_empty() { String::new() } else { format!(" [{}]", d.code) };
    let mut s = format!("{}: {}{}\n  Arquivo {}, linha {}, coluna {}", sev_name, d.message, code_part, d.file, d.line, d.column);
    if let Some(line_text) = source.lines().nth(d.line.saturating_sub(1)) {
        let indent = " ".repeat(d.column.saturating_sub(1));
        let carets = "^".repeat((d.end_column.saturating_sub(d.column)).max(1));
        s.push_str(&format!("\n  {}\n  {}{}", line_text, indent, carets));
    }
    s
}

/// JSON estável de diagnósticos (forma da Diagnostic.to_dict do pyneb).
pub fn check_diagnostics_json(diags: &[CheckDiagnostic]) -> String {
    let mut nd: Vec<nebanalysis::Diagnostic> = Vec::new();
    for d in diags {
        nd.push(nebanalysis::Diagnostic {
            code: d.code.clone(),
            severity: match d.severity.as_str() {
                "erro" => nebanalysis::Severity::Erro,
                "dica" => nebanalysis::Severity::Dica,
                _ => nebanalysis::Severity::Aviso,
            },
            message: d.message.clone(),
            line: d.line, col: d.column,
            end_line: d.end_line, end_col: d.end_column,
            related: Vec::new(), fixes: Vec::new(), meta: Default::default(),
        });
    }
    let file = diags.first().map(|d| d.file.clone()).unwrap_or_default();
    nebanalysis::diagnostics_json(&nd, &file)
}

pub fn check(filename: &str, source: &str) -> Result<Vec<String>, String> {
    let diags = check_diagnostics(filename, source)?;
    let mut out: Vec<String> = Vec::new();
    for d in &diags {
        if d.severity != "erro" {
            out.push(format_check_diagnostic(d, source));
        }
    }
    Ok(out)
}

/// Dump canônico da AST com recuperação de erros (Stage 9.1): devolve a
/// AST parcial (com nós `erro`) e os erros encontrados, para o LSP.
pub fn dump_ast_recovering(filename: &str, source: &str) -> Result<(String, Vec<String>), String> {
    let empty = std::collections::HashMap::new();
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| enrich(e, filename, source, &empty).to_string())?;
    let mut parser = parser::Parser::new_with_file(tokens, filename);
    let (stmts, errors) = parser.parse_recovering();
    let dump = dump::dump_program(&stmts);
    let errs: Vec<String> = errors.iter().map(|e| enrich(e.clone(), filename, source, &empty).to_string()).collect();
    Ok((dump, errs))
}

/// Dump canônico da AST (para `neb dump-ast`, testes diferenciais do nebforge).
pub fn dump_ast(filename: &str, source: &str) -> Result<String, String> {
    let empty = std::collections::HashMap::new();
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| enrich(e, filename, source, &empty).to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| enrich(e, filename, source, &empty).to_string())?;
    Ok(dump::dump_program(&ast))
}

/// Formata um programa Nebula (para `neb fmt`).
pub fn format_source(filename: &str, source: &str) -> Result<String, String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    let ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    Ok(fmt::format_program(&ast))
}

/// Executa os testes de um projeto (`neb test`): arquivos `test_*.neb` /
/// `*_test.neb` recursivamente, comparando com o `.out` irmão quando existir.
/// Devolve (relatório, tudo passou?).
pub fn run_tests_in_dir(dir: &str) -> (String, bool) {
    fn walk(base: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        let Ok(rd) = std::fs::read_dir(base) else { return };
        let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                let name = e.file_name().to_string_lossy().to_string();
                if name != "target" && name != ".git" {
                    walk(&p, out);
                }
            } else if p.extension().map(|x| x == "neb").unwrap_or(false) {
                let fname = e.file_name().to_string_lossy().to_string();
                if fname.starts_with("test_") || fname.ends_with("_test.neb") {
                    out.push(p);
                }
            }
        }
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("neb"));
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    walk(std::path::Path::new(dir), &mut files);
    files.sort();
    let mut report = String::new();
    let (mut passed, mut failed) = (0usize, 0usize);
    for f in &files {
        let display = f.to_string_lossy().replace('\\', "/");
        let output = std::process::Command::new(&exe)
            .arg("run")
            .arg(&display)
            .output();
        let ok = match output {
            Ok(out) => {
                let combined = if out.status.success() {
                    String::from_utf8_lossy(&out.stdout).to_string()
                } else {
                    String::from_utf8_lossy(&out.stderr).to_string()
                };
                let norm = |s: String| -> String {
                    let abs = std::fs::canonicalize(f).map(|c| c.to_string_lossy().to_string()).unwrap_or_default();
                    s.replace("\r\n", "\n")
                        .replace(&abs, &display)
                        .replace(&abs.replace('\\', "/"), &display)
                        .trim_end()
                        .to_string()
                };
                let combined = norm(combined);
                let expected_path = f.with_extension("out");
                if expected_path.exists() {
                    let expected = std::fs::read_to_string(&expected_path).unwrap_or_default();
                    norm(expected) == combined
                } else {
                    out.status.success()
                }
            }
            Err(_) => false,
        };
        // limpeza dos temporários usados por test_stdlib_files/test_bytes_*
        if let Some(parent) = f.parent() {
            let _ = std::fs::remove_file(parent.join("_tmp_saida.txt"));
            let _ = std::fs::remove_file(parent.join("_tmp_bytes.bin"));
        }
        if ok {
            passed += 1;
            report.push_str(&format!("✓ {}\n", display));
        } else {
            failed += 1;
            report.push_str(&format!("✗ {}\n", display));
        }
    }
    report.push_str(&format!("\n{} passaram, {} falharam\n", passed, failed));
    (report, failed == 0)
}

/// Compila um programa inteiro (principal + todos os módulos importados,
/// onde quer que o import apareça) para módulos IR.
pub fn compile_module_list(filename: &str, source: &str) -> Result<Vec<(String, ir::IRModule)>, error::NebError> {
    use std::collections::{HashSet, VecDeque};
    let parse = |file: &str, src: &str| -> Result<Vec<ast::Stmt>, error::NebError> {
        let tokens = lexer::Lexer::new(file, src).tokenize()?;
        parser::Parser::new_with_file(tokens, file).parse()
    };
    let main_ast = parse(filename, source)?;
    let mut modules: Vec<(String, ir::IRModule)> = Vec::new();
    modules.push((String::new(), ir::compile_ast(&main_ast, filename)?));
    let mut queue: VecDeque<(String, String)> = VecDeque::new();
    let mut names = Vec::new();
    collect_import_names(&main_ast, &mut names);
    for n in names { queue.push_back((n, filename.to_string())); }
    let mut seen: HashSet<String> = HashSet::new();
    while let Some((name, importer)) = queue.pop_front() {
        if !seen.insert(name.clone()) { continue; }
        let (path, src) = interpreter::locate_module(&importer, &name)
            .ok_or_else(|| error::NebError::runtime(format!("Módulo '{}' não encontrado (importado em {})", name, importer), &importer, None))?;
        let mod_ast = parse(&path, &src)?;
        let mut sub = Vec::new();
        collect_import_names(&mod_ast, &mut sub);
        for n in sub { queue.push_back((n, path.clone())); }
        // módulos importados expõem só definições (mesma regra do interpretador de referência)
        let filtered: Vec<ast::Stmt> = mod_ast.into_iter().filter(|st| match st {
            ast::Stmt::FuncDef { .. } | ast::Stmt::ClassDef { .. } | ast::Stmt::EnumDecl { .. } | ast::Stmt::Import { .. } => true,
            ast::Stmt::Decl { value, .. } => nebrt::ops::is_pure(value),
            _ => false,
        }).collect();
        let compiled = ir::compile_ast(&filtered, &path)?;
        modules.push((name, compiled));
    }
    Ok(modules)
}

/// Compila um programa inteiro para bytecode. Devolve os bytes codificados.
pub fn compile_program_bytes(filename: &str, source: &str) -> Result<Vec<u8>, error::NebError> {
    let modules = compile_module_list(filename, source)?;
    Ok(bytecode::encode_program(&modules))
}

/// Compila um programa para a seção nativa (payload v3), com o bytecode embutido de fallback.
pub fn build_native_payload(filename: &str, source: &str) -> Result<(String, Vec<u8>), String> {
    let modules = compile_module_list(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    let bytecode = bytecode::encode_program(&modules);
    let (section, _texts) = native::build_native_section(&modules, &bytecode)?;
    let name = std::path::Path::new(filename).file_name().and_then(|s| s.to_str()).unwrap_or("main.neb").to_string();
    Ok((name, section))
}

/// Texto CLIF + hex do código gerado (para `neb build --emit-asm`).
pub fn emit_asm(filename: &str, source: &str) -> Result<String, String> {
    let modules = compile_module_list(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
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
    let modules = compile_module_list(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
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
            native::NativeRun::Ran(r) => r.map_err(|e| enrich(e, "", "", &std::collections::HashMap::new()).to_string()),
            native::NativeRun::LoadFailed(bc) => {
                if bc.is_empty() {
                    Err("backend nativo indisponível nesta plataforma".to_string())
                } else {
                    bytecode::execute_program(&bc).map_err(|e| enrich(e, "", "", &std::collections::HashMap::new()).to_string())
                }
            }
        })
        .map_err(|e| format!("não consegui criar a thread de execução: {}", e))?;
    handle.join().unwrap_or_else(|_| Err("o backend nativo encerrou de forma inesperada".to_string()))
}

/// Como `compile_program_bytes`, devolvendo também o nome do arquivo principal (para o payload).
pub fn encode_program_for_file(filename: &str, source: &str) -> Result<(String, Vec<u8>), String> {
    let bytes = compile_program_bytes(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    let name = std::path::Path::new(filename).file_name().and_then(|s| s.to_str()).unwrap_or("main.neb").to_string();
    Ok((name, bytes))
}

/// Executa um programa Nebula no backend VM (bytecode). Pilha grande como no `run`.
pub fn run_vm(filename: &str, source: &str) -> Result<(), String> {
    let bytes = compile_program_bytes(filename, source).map_err(|e| enrich(e, filename, source, &std::collections::HashMap::new()).to_string())?;
    execute_program_bytes(&bytes)
}

/// Executa bytes de bytecode (payload do .exe gerado) na thread de execução.
pub fn execute_program_bytes(bytes: &[u8]) -> Result<(), String> {
    let bytes = bytes.to_vec();
    let handle = std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || bytecode::execute_program(&bytes).map_err(|e| enrich(e, "", "", &std::collections::HashMap::new()).to_string()))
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
        S::Break(_) | S::Continue(_) | S::EnumDecl { .. } | S::Error { .. } => {}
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

/// Nomes dos módulos importados (recursivo), para análise/LSP.
pub fn collect_import_names_pub(stmts: &[ast::Stmt], out: &mut Vec<String>) {
    collect_import_names(stmts, out);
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