pub mod error;
pub mod lexer;
pub mod ast;
pub mod parser;
pub mod value;
pub mod interpreter;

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
    let mut interp = interpreter::Interpreter::new_with_file(filename);
    interp.bundle = modules;
    interp.run(&ast).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn check(filename: &str, source: &str) -> Result<(), String> {
    let tokens = lexer::Lexer::new(filename, source).tokenize().map_err(|e| e.to_string())?;
    let _ast = parser::Parser::new_with_file(tokens, filename).parse().map_err(|e| e.to_string())?;
    Ok(())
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