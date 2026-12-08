//! Núcleo de análise do nebforge/LSP (Stage 9.2): escopos, símbolos,
//! diagnósticos, outline e índice de definições/referências, com
//! overlay de buffers abertos e leitura de `.neblint`.
//!
//! Posições internas: linha/coluna 1-based em code points (como o
//! lexer). A conversão para UTF-16 acontece só na fronteira LSP.

pub mod config;
pub mod model;
pub mod walk;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nebrt::ast::{Expr, Stmt};
use nebrt::error::{NebError, Pos};
use rustneb::{lexer, parser, resolver};

use model::scope_at as scope_at_in;

pub use model::{
    ClassInfo, Diagnostic, LintConfig, OutlineEntry, PosRange, RefSite, Scope, ScopeKind,
    Severity, Symbol, SymbolKind, TextEdit,
};


/// Análise completa de um documento (com imports resolvidos).
pub struct Analysis {
    pub file: String,
    pub source: String,
    pub diagnostics: Vec<Diagnostic>,
    pub outline: Vec<model::OutlineEntry>,
    pub definitions: Vec<Symbol>,
    /// Referências por nome de símbolo definido neste arquivo.
    pub references: HashMap<String, Vec<RefSite>>,
    /// Escopos (módulo + funções/classes) do arquivo principal.
    pub scopes: Vec<Scope>,
    /// Módulos importados analisados: nome do módulo -> escopo-global.
    pub modules: HashMap<String, ModuleIndex>,
    pub config: LintConfig,
}



pub struct ModuleIndex {
    pub path: String,
    pub symbols: HashMap<String, Symbol>,
}

impl Analysis {
    /// Escopo mais interno contendo a posição (linha/col 1-based).
    pub fn scope_at(&self, line: usize, col: usize) -> Option<&Scope> {
        scope_at_in(&self.scopes, line, col)
    }

    pub fn definition_at(&self, line: usize, col: usize) -> Option<&Symbol> {
        let name = word_at_pos(&self.source, line, col);
        self.definitions.iter().find(|s| s.name == name)
    }

    pub fn symbol_at(&self, line: usize, col: usize) -> Option<&Symbol> {
        self.definition_at(line, col)
    }

    pub fn references_of(&self, name: &str) -> Vec<&RefSite> {
        self.references.get(name).map(|v| v.iter().collect()).unwrap_or_default()
    }
}

/// Overlay de buffers abertos: uri/path -> texto. Documentos abertos
/// têm prioridade sobre o disco.
#[derive(Default, Clone)]
pub struct Overlay {
    docs: HashMap<String, String>,
}

impl Overlay {
    pub fn new() -> Self { Self::default() }
    pub fn set(&mut self, path: &str, text: String) { self.docs.insert(path.to_string(), text); }
    pub fn remove(&mut self, path: &str) { self.docs.remove(path); }
    pub fn get(&self, path: &str) -> Option<&String> { self.docs.get(path) }
    pub fn is_open(&self, path: &str) -> bool { self.docs.contains_key(path) }
}

/// Lê um arquivo usando o overlay antes do disco.
pub fn read_with_overlay(overlay: &Overlay, path: &str) -> Option<String> {
    if let Some(t) = overlay.get(path) { return Some(t.clone()); }
    std::fs::read_to_string(path).ok()
}

/// Localiza um módulo com as regras do interpretador (pasta do arquivo,
/// ".", $NEB_STDLIB). Devolve (caminho, fonte).
pub fn locate_module(overlay: &Overlay, current_file: &str, module: &str) -> Option<(String, String)> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = Path::new(current_file).parent() { dirs.push(parent.to_path_buf()); }
    dirs.push(PathBuf::from("."));
    if let Ok(val) = std::env::var("NEB_STDLIB") {
        for d in std::env::split_paths(&val) { dirs.push(d); }
    }
    for base in &dirs {
        for ext in ["neb", "modneb"] {
            let cand = base.join(format!("{}.{}", module, ext));
            let cand_str = cand.to_string_lossy().to_string();
            if Path::new(&cand_str).exists() {
                if let Some(src) = read_with_overlay(overlay, &cand_str) {
                    return Some((cand_str, src));
                }
            }
        }
    }
    None
}

/// Analisa um documento (arquivo em disco ou overlay).
pub fn analyze_file(path: &str, overlay: &Overlay) -> Result<Analysis, NebError> {
    let source = read_with_overlay(overlay, path)
        .ok_or_else(|| NebError::runtime(format!("não consegui ler '{}'", path), path, None))?;
    Ok(analyze_text(path, &source, overlay))
}

/// Analisa texto em memória (buffer do editor).
pub fn analyze_text(file: &str, source: &str, overlay: &Overlay) -> Analysis {
    let config = config::load_for(file);
    let (stmts, parse_errors) = lex_and_parse(file, source);

    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    for e in &parse_errors {
        let p0 = e.pos.unwrap_or(Pos::new(1, 1));
        let (line, col) = (p0.line, p0.col);
        diagnostics.push(Diagnostic {
            code: "NEB001".to_string(),
            severity: model::Severity::Erro,
            message: e.details.clone(),
            line, col,
            end_line: line, end_col: col + 1,
            related: Vec::new(),
            fixes: Vec::new(),
            meta: HashMap::new(),
        });
    }

    // Avisos do resolver (código definido em 9.3; aqui só detalhes).
    if let Ok(res) = resolver::resolve(&stmts, file) {
        for w in &res.warnings {
            diagnostics.push(Diagnostic {
                code: String::new(),
                severity: model::Severity::Aviso,
                message: w.details.clone(),
                line: w.pos.line, col: w.pos.col,
                end_line: w.pos.line, end_col: w.pos.col + 1,
                related: Vec::new(),
                fixes: Vec::new(),
                meta: HashMap::new(),
            });
        }
    }

    let mut builder = walk::Builder::new(file, source);
    let scopes = builder.build(&stmts);
    let outline = builder.outline.clone();
    let definitions = builder.definitions.clone();
    let references = builder.references.clone();

    // Módulos importados (recursivo, cycle-safe).
    let mut modules: HashMap<String, ModuleIndex> = HashMap::new();
    let mut seen: Vec<String> = Vec::new();
    collect_module_indexes(file, &stmts, overlay, &mut modules, &mut seen);

    let mut a = Analysis {
        file: file.to_string(),
        source: source.to_string(),
        diagnostics,
        outline,
        definitions,
        references,
        scopes,
        modules,
        config,
    };
    a.apply_config();
    a
}

fn collect_module_indexes(
    current_file: &str,
    stmts: &[Stmt],
    overlay: &Overlay,
    modules: &mut HashMap<String, ModuleIndex>,
    seen: &mut Vec<String>,
) {
    let mut names: Vec<String> = Vec::new();
    rustneb::collect_import_names_pub(stmts, &mut names);
    for name in names {
        if seen.contains(&name) { continue; }
        seen.push(name.clone());
        if let Some((path, src)) = locate_module(overlay, current_file, &name) {
            let (_s, _e) = lex_and_parse(&path, &src);
            let mut b = walk::Builder::new(&path, &src);
            let _ = b.build(&_s);
            // Índice de símbolos públicos do módulo.
            let mut symbols: HashMap<String, Symbol> = HashMap::new();
            for sym in &b.definitions {
                if sym.kind == SymbolKind::ModuleScope { continue; }
                if sym.name.starts_with('_') { continue; }
                symbols.insert(sym.name.clone(), sym.clone());
            }
            modules.insert(name.clone(), ModuleIndex { path: path.clone(), symbols });
            collect_module_indexes(&path, &_s, overlay, modules, seen);
        }
    }
}

pub fn lex_and_parse(file: &str, source: &str) -> (Vec<Stmt>, Vec<NebError>) {
    match lexer::Lexer::new(file, source).tokenize() {
        Ok(toks) => {
            let mut p = parser::Parser::new_with_file(toks, file);
            p.parse_recovering()
        }
        Err(e) => (Vec::new(), vec![e]),
    }
}

/// Palavra (identificador) sob uma posição 1-based (code points).
pub fn word_at_pos(source: &str, line: usize, col: usize) -> String {
    let line_text = source.lines().nth(line.saturating_sub(1)).unwrap_or("");
    let chars: Vec<char> = line_text.chars().collect();
    if col == 0 || col > chars.len() + 1 { return String::new(); }
    let mut start = col - 1;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') { start -= 1; }
    let mut end = col - 1;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') { end += 1; }
    if end <= start { return String::new(); }
    chars[start..end].iter().collect()
}

/// Comprimento em code points de um lexema a partir de uma posição.
pub fn range_of(source: &str, line: usize, col: usize, len: usize) -> PosRange {
    let _ = source;
    PosRange { line, col, end_line: line, end_col: col + len.max(1) }
}

/// Helpers de tipos (espelho enxuto de typesystem.py para inferência).
pub mod types {
    pub fn type_name_of_literal(e: &nebrt::ast::Expr) -> Option<String> {
        use nebrt::ast::Expr;
        Some(match e {
            Expr::Int(..) => "inteiro".to_string(),
            Expr::Float(..) => "real".to_string(),
            Expr::Str(..) => "texto".to_string(),
            Expr::Bool(..) => "booleano".to_string(),
            Expr::Nulo(_) => "nulo".to_string(),
            Expr::List(..) => "lista".to_string(),
            Expr::Dict(..) => "dicionário".to_string(),
            Expr::Lambda { .. } => "função".to_string(),
            _ => return None,
        })
    }

    pub fn is_compatible(ann: &str, lit: &str) -> bool {
        let base_raw = ann.split('[').next().unwrap_or(ann).trim();
        let base = if base_raw == "string" { "texto" } else { base_raw };
        if base == "qualquer" { return true; }
        if base == lit { return true; }
        if base == "numero" && (lit == "inteiro" || lit == "real") { return true; }
        if base == "real" && lit == "inteiro" { return true; }
        false
    }
}

impl Analysis {
    fn apply_config(&mut self) {
        let cfg = self.config.clone();
        if cfg.dicas {
            // dicas já incluídas; nada a filtrar aqui (9.3 decide)
        }
        self.diagnostics.retain(|d| {
            if d.code.is_empty() { return true; }
            !cfg.ignore.contains(&d.code)
        });
        // Supressão por comentário (# neb-ignore ...) na linha do diagnóstico.
        let lines: Vec<&str> = self.source.lines().collect();
        self.diagnostics.retain(|d| !suppressed_at(&lines, d.line, &d.code));
    }
}

fn suppressed_at(lines: &[&str], line: usize, code: &str) -> bool {
    if line == 0 || line > lines.len() { return false; }
    let text = lines[line - 1];
    if text.contains("# neb-ignore-file") {
        let rest = text.split("# neb-ignore-file").nth(1).unwrap_or("");
        return rest.split(',').any(|c| c.trim() == code) || rest.trim().is_empty();
    }
    if let Some(idx) = text.find("# neb-ignore") {
        let rest = &text[idx + "# neb-ignore".len()..];
        if rest.trim().is_empty() { return true; }
        if rest.starts_with(':') {
            return rest[1..].split(',').any(|c| c.trim() == code);
        }
    }
    false
}

impl ClassInfo {
    pub fn new(name: &str) -> Self {
        ClassInfo { name: name.to_string(), parent: None, methods: HashMap::new(), attributes: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analyze(src: &str) -> Analysis {
        let overlay = Overlay::new();
        analyze_text("test.neb", src, &overlay)
    }

    #[test]
    fn outline_and_symbols() {
        let a = analyze("funcao soma(a, b)\n  retornar a + b\nfim\nclasse Ponto\n  construtor(x)\n    esse.x = x\n  fim\nfim\ndeclarar p = Ponto(1)\n");
        let names: Vec<&str> = a.outline.iter().map(|o| o.name.as_str()).collect();
        assert!(names.contains(&"soma"), "{:?}", names);
        assert!(names.contains(&"Ponto"), "{:?}", names);
        assert!(a.definitions.iter().any(|s| s.name == "p"));
        // referência a `soma`? uso de variável `x` como parâmetro
        let soma = a.definitions.iter().find(|s| s.name == "soma").unwrap();
        assert_eq!(soma.kind, SymbolKind::Function);
        assert_eq!(soma.params, vec!["a".to_string(), "b".to_string()]);
    }

    #[test]
    fn scope_at_finds_function() {
        let a = analyze("funcao f()\n  declarar x = 1\n  retornar x\nfim\n");
        let sc = a.scope_at(2, 3).expect("scope");
        assert_eq!(sc.kind, model::ScopeKind::Function);
    }

    #[test]
    fn recovery_keeps_symbols_after_error() {
        let a = analyze("declarar a = 1\nfalar(a + )\ndeclarar b = 2\nfalar(b)\n");
        assert!(a.diagnostics.iter().any(|d| d.code == "NEB001"));
        assert!(a.definitions.iter().any(|s| s.name == "b"));
    }

    #[test]
    fn word_at() {
        assert_eq!(word_at_pos("falar(ola_mundo)\n", 1, 9), "ola_mundo");
    }
}
