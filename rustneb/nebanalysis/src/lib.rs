//! Núcleo de análise do nebforge/LSP (Stage 9.2): escopos, símbolos,
//! diagnósticos, outline e índice de definições/referências, com
//! overlay de buffers abertos e leitura de `.neblint`.
//!
//! Posições internas: linha/coluna 1-based em code points (como o
//! lexer). A conversão para UTF-16 acontece só na fronteira LSP.

pub mod config;
pub mod lint;
pub mod model;
pub mod server;
pub mod walk;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nebrt::ast::{Expr, Stmt};
use nebrt::error::{NebError, Pos};
use nebrt::{lexer, parser};
use nebrt::resolver;

use model::scope_at as scope_at_in;

pub use model::{
    ClassInfo, Diagnostic, LintConfig, OutlineEntry, PosRange, RefSite, Scope, ScopeKind,
    Severity, Symbol, SymbolKind, TextEdit,
};


/// Análise completa de um documento (com imports resolvidos).
#[derive(Clone)]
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



#[derive(Clone)]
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
    if let Some(parent) = Path::new(current_file).parent() {
        dirs.push(parent.to_path_buf());
        if let Some(grand) = parent.parent() { dirs.push(grand.to_path_buf()); }
    }
    dirs.push(PathBuf::from("."));
    if let Ok(val) = std::env::var("NEB_STDLIB") {
        for d in std::env::split_paths(&val) { dirs.push(d); }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() { dirs.push(dir.join("stdlib")); }
    }
    let mut expandidos: Vec<PathBuf> = Vec::new();
    for base in &dirs {
        expandidos.push(base.clone());
        for sub in ["compilador", "nativo", "ferramentas"] {
            expandidos.push(base.join(sub));
        }
    }
    for base in &expandidos {
        for ext in ["neb", "modneb"] {
            let cand = base.join(format!("{}.{}", module, ext));
            let cand_str = cand.to_string_lossy().to_string();
            if let Some(src) = overlay.get(&cand_str) {
                return Some((cand_str, src.clone()));
            }
            if Path::new(&cand_str).exists() {
                if let Some(src) = read_with_overlay(overlay, &cand_str) {
                    return Some((cand_str, src));
                }
            }
        }
    }
    None
}

/// Diretórios de busca de módulos (mesma ordem de `locate_module`).
fn module_search_dirs(current_file: &str) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = Path::new(current_file).parent() {
        dirs.push(parent.to_path_buf());
        if let Some(grand) = parent.parent() { dirs.push(grand.to_path_buf()); }
    }
    dirs.push(PathBuf::from("."));
    if let Ok(val) = std::env::var("NEB_STDLIB") {
        for d in std::env::split_paths(&val) { dirs.push(d); }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() { dirs.push(dir.join("stdlib")); }
    }
    let mut expandidos: Vec<PathBuf> = Vec::new();
    for base in &dirs {
        expandidos.push(base.clone());
        for sub in ["compilador", "nativo", "ferramentas"] {
            expandidos.push(base.join(sub));
        }
    }
    expandidos
}

/// Módulos disponíveis para importar (nome, caminho), na ordem de busca,
/// sem duplicatas — disco + documentos abertos no overlay. Usado pelo
/// completion de `importar` (antes só apareciam módulos já importados).
pub fn available_modules(overlay: &Overlay, current_file: &str) -> Vec<(String, String)> {
    let dirs = module_search_dirs(current_file);
    let mut out: Vec<(String, String)> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let push_if_new = |out: &mut Vec<(String, String)>, seen: &mut std::collections::HashSet<String>, name: String, path: String| {
        if seen.insert(name.clone()) {
            out.push((name, path));
        }
    };
    for base in &dirs {
        if let Ok(entries) = std::fs::read_dir(base) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_module = matches!(path.extension().and_then(|s| s.to_str()), Some("neb") | Some("modneb"));
                if path.is_file() && is_module {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        push_if_new(&mut out, &mut seen, stem.to_string(), path.to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    // Documentos abertos (overlay) cujos diretórios estão na busca.
    let dir_strs: Vec<String> = dirs.iter().map(|d| d.to_string_lossy().replace('\\', "/")).collect();
    for path in overlay.docs.keys() {
        let norm = path.replace('\\', "/");
        if let Some((dir, file)) = norm.rsplit_once('/') {
            if dir_strs.iter().any(|d| d == dir) {
                if let Some(stem) = Path::new(file).file_stem().and_then(|s| s.to_str()) {
                    push_if_new(&mut out, &mut seen, stem.to_string(), path.clone());
                }
            }
        }
    }
    out
}

/// Índice de um módulo sob demanda (para completion de `importar X de mod`
/// antes de o módulo estar no mapa da análise).
pub fn module_index_for(overlay: &Overlay, current_file: &str, module: &str) -> Option<ModuleIndex> {
    let (path, src) = locate_module(overlay, current_file, module)?;
    let (stmts, _errors) = lex_and_parse(&path, &src);
    let mut b = walk::Builder::new(&path, &src);
    let _ = b.build(&stmts);
    let mut symbols: HashMap<String, Symbol> = HashMap::new();
    for sym in &b.definitions {
        // Export = só definição de TOPO do módulo (escopo 0): métodos de
        // classes, parâmetros e locais NÃO são importáveis — incluí-los
        // fazia o completion de import listar `mdc`/`mmc`/... como se
        // fossem exports do módulo.
        if sym.kind == SymbolKind::ModuleScope { continue; }
        if sym.kind == SymbolKind::Method || sym.kind == SymbolKind::Parameter { continue; }
        if sym.scope_id != 0 { continue; }
        if sym.name.starts_with('_') { continue; }
        symbols.insert(sym.name.clone(), sym.clone());
    }
    Some(ModuleIndex { path, symbols })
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

    // Módulos importados (recursivo, cycle-safe) — coletados uma vez,
    // compartilhados entre linter e índice da análise.
    let mut modules: HashMap<String, ModuleIndex> = HashMap::new();
    let mut seen: Vec<String> = Vec::new();
    collect_module_indexes(file, &stmts, overlay, &mut modules, &mut seen);

    // Linter completo (Stage 9.3): roda sobre a AST recuperada.
    {
        let lint_diags = lint::lint_program(file, source, &stmts, &config, modules.clone(), overlay);
        diagnostics.extend(lint_diags);
    }

    let mut builder = walk::Builder::new(file, source);
    let mut scopes = builder.build(&stmts);
    let outline = builder.outline.clone();
    let mut definitions = builder.definitions.clone();
    fix_imported_call_types(&mut definitions, &mut scopes, &modules);
    let references = builder.references.clone();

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

/// A inferência de `x = Nome(...)` no walk não sabe se `Nome` importado é
/// classe ou função (o Builder não enxerga os módulos). Com os índices em
/// mãos: se for função/método de módulo, o "tipo" vira o retorno anotado
/// dela (ou nenhum); se for classe, fica como está.
fn fix_imported_call_types(
    definitions: &mut [Symbol],
    scopes: &mut [Scope],
    modules: &HashMap<String, ModuleIndex>,
) {
    use std::collections::HashMap as StdHashMap;
    let mut corrections: StdHashMap<(String, usize, usize), Option<String>> = StdHashMap::new();
    for sym in definitions.iter() {
        if sym.annotation.is_some() { continue; }
        if !matches!(sym.kind, SymbolKind::Variable | SymbolKind::Constant) { continue; }
        let Some(t) = &sym.ty else { continue };
        let mut found: Option<&Symbol> = None;
        for idx in modules.values() {
            if let Some(ms) = idx.symbols.get(t) { found = Some(ms); break; }
        }
        if let Some(ms) = found {
            match ms.kind {
                SymbolKind::Class | SymbolKind::Enum => {}
                SymbolKind::Function | SymbolKind::Method => {
                    corrections.insert((sym.name.clone(), sym.line, sym.col), ms.return_type.clone());
                }
                _ => {}
            }
        }
    }
    if corrections.is_empty() { return; }
    let apply = |sym: &mut Symbol| {
        if let Some(new_ty) = corrections.get(&(sym.name.clone(), sym.line, sym.col)) {
            sym.ty = new_ty.clone();
        }
    };
    for sym in definitions.iter_mut() { apply(sym); }
    for sc in scopes.iter_mut() {
        for sym in sc.symbols.iter_mut() { apply(sym); }
    }
}

fn collect_module_indexes(
    current_file: &str,
    stmts: &[Stmt],
    overlay: &Overlay,
    modules: &mut HashMap<String, ModuleIndex>,
    seen: &mut Vec<String>,
) {
    let mut names: Vec<String> = Vec::new();
    collect_import_names_local(stmts, &mut names);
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
                // Export = só definição de TOPO do módulo (escopo 0) — ver
                // module_index_for: método/parâmetro/local não é importável.
                if sym.kind == SymbolKind::ModuleScope { continue; }
                if sym.kind == SymbolKind::Method || sym.kind == SymbolKind::Parameter { continue; }
                if sym.scope_id != 0 { continue; }
                if sym.name.starts_with('_') { continue; }
                symbols.insert(sym.name.clone(), sym.clone());
            }
            modules.insert(name.clone(), ModuleIndex { path: path.clone(), symbols });
            collect_module_indexes(&path, &_s, overlay, modules, seen);
        }
    }
}

/// Nomes dos módulos importados (recursivo) — espelho de
/// `rustneb::collect_import_names` (lib.rs).
fn collect_import_names_local(stmts: &[Stmt], out: &mut Vec<String>) {
    for st in stmts { collect_import_stmt_local(st, out); }
}

fn collect_import_stmt_local(st: &Stmt, out: &mut Vec<String>) {
    match st {
        Stmt::Import { module, .. } => out.push(module.clone()),
        Stmt::Expr(e) => collect_import_expr_local(e, out),
        Stmt::Decl { value, .. } => collect_import_expr_local(value, out),
        Stmt::Assign { value, .. } => collect_import_expr_local(value, out),
        Stmt::MemberAssign { target, value, .. } => { collect_import_expr_local(target, out); collect_import_expr_local(value, out); }
        Stmt::IndexAssign { target, index, value, .. } => { collect_import_expr_local(target, out); collect_import_expr_local(index, out); collect_import_expr_local(value, out); }
        Stmt::If { cond, then_body, else_body, .. } => { collect_import_expr_local(cond, out); collect_import_names_local(then_body, out); collect_import_names_local(else_body, out); }
        Stmt::While { cond, body, .. } => { collect_import_expr_local(cond, out); collect_import_names_local(body, out); }
        Stmt::FuncDef { body, .. } => collect_import_names_local(body, out),
        Stmt::Return(Some(e), _) => collect_import_expr_local(e, out),
        Stmt::Return(None, _) => {}
        Stmt::Block(s) => collect_import_names_local(s, out),
        Stmt::ClassDef { methods, .. } => { for m in methods { collect_import_stmt_local(m, out); } }
        Stmt::ForEach { iter, body, .. } => { collect_import_expr_local(iter, out); collect_import_names_local(body, out); }
        Stmt::ForRange { start, end, step, body, .. } => {
            collect_import_expr_local(start, out); collect_import_expr_local(end, out);
            if let Some(s) = step { collect_import_expr_local(s, out); }
            collect_import_names_local(body, out);
        }
        Stmt::Conferir { cond, msg, name, .. } => {
            collect_import_expr_local(cond, out);
            if let Some(e) = msg { collect_import_expr_local(e, out); }
            if let Some(e) = name { collect_import_expr_local(e, out); }
        }
        Stmt::Raise { name, details, .. } => { collect_import_expr_local(name, out); collect_import_expr_local(details, out); }
        Stmt::TryCatch { try_body, catch_body, .. } => { collect_import_names_local(try_body, out); collect_import_names_local(catch_body, out); }
        Stmt::Switch { expr, cases, default, .. } => {
            collect_import_expr_local(expr, out);
            for (cv, body) in cases { collect_import_expr_local(cv, out); collect_import_names_local(body, out); }
            if let Some(b) = default { collect_import_names_local(b, out); }
        }
        _ => {}
    }
}

fn collect_import_expr_local(e: &Expr, out: &mut Vec<String>) {
    match e {
        Expr::Lambda { body, .. } => collect_import_stmt_local(body, out),
        Expr::Unary { expr, .. } => collect_import_expr_local(expr, out),
        Expr::Binary { left, right, .. } => { collect_import_expr_local(left, out); collect_import_expr_local(right, out); }
        Expr::Assign { value, .. } => collect_import_expr_local(value, out),
        Expr::Call { callee, args, .. } => { collect_import_expr_local(callee, out); for a in args { collect_import_expr_local(a, out); } }
        Expr::List(items, _) => { for it in items { collect_import_expr_local(it, out); } }
        Expr::Dict(pairs, _) => { for (k, v) in pairs { collect_import_expr_local(k, out); collect_import_expr_local(v, out); } }
        Expr::Index { target, index, .. } => { collect_import_expr_local(target, out); collect_import_expr_local(index, out); }
        Expr::Member { target, .. } => collect_import_expr_local(target, out),
        Expr::IfExpr { cond, then_b, else_b, .. } => { collect_import_expr_local(cond, out); collect_import_expr_local(then_b, out); collect_import_expr_local(else_b, out); }
        _ => {}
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
        // União (`a ou b`) e opcional (`a?` = `a ou nulo`): aceita se algum ramo aceitar.
        for part in ann.split(" ou ") {
            let p = part.trim();
            let (base_raw, optional) = match p.strip_suffix('?') {
                Some(b) => (b.trim(), true),
                None => (p, false),
            };
            let base0 = base_raw.split('[').next().unwrap_or(base_raw).trim();
            let base = if base0 == "string" { "texto" } else { base0 };
            if base == "qualquer" { return true; }
            if base == lit { return true; }
            if base == "numero" && (lit == "inteiro" || lit == "real") { return true; }
            if base == "real" && lit == "inteiro" { return true; }
            if optional && lit == "nulo" { return true; }
        }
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
        ClassInfo { name: name.to_string(), parent: None, methods: HashMap::new(), attributes: Vec::new(), attr_types: HashMap::new() }
    }
}


/// Formato textual de um diagnóstico (igual ao `neb check` do S0).
pub fn format_diagnostic_text(d: &Diagnostic, file: &str, source: &str) -> String {
    let sev_name = match d.severity {
        model::Severity::Erro => "Erro de Sintaxe",
        model::Severity::Aviso => "Aviso",
        model::Severity::Dica => "Dica",
    };
    let code_part = if d.code.is_empty() { String::new() } else { format!(" [{}]", d.code) };
    let mut s = format!("{}: {}{}\n  Arquivo {}, linha {}, coluna {}", sev_name, d.message, code_part, file, d.line, d.col);
    if let Some(line_text) = source.lines().nth(d.line.saturating_sub(1)) {
        let indent = " ".repeat(d.col.saturating_sub(1));
        let carets = "^".repeat((d.end_col.saturating_sub(d.col)).max(1));
        s.push_str(&format!("\n  {}\n  {}{}", line_text, indent, carets));
    }
    s
}

/// JSON estável (forma de `Diagnostic.to_dict` do pyneb), sem fixes.
pub fn diagnostics_json(diags: &[Diagnostic], file: &str) -> String {
    let mut items: Vec<String> = Vec::new();
    for d in diags {
        items.push(format!(
            "{{\"file\": {}, \"line\": {}, \"column\": {}, \"end_line\": {}, \"end_column\": {}, \"code\": {}, \"severity\": {}, \"message\": {}}}",
            json_escape(file), d.line, d.col, d.end_line, d.end_col,
            json_escape(&d.code), json_escape(d.severity.as_str()), json_escape(&d.message)
        ));
    }
    format!("[{}]", items.join(", "))
}

pub fn json_escape(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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

    #[test]
    fn esse_implicit_in_method() {
        // `funcao principal()` sem `esse` explícito roda no runtime (bind
        // injeta `esse`): lint não pode acusar NEB101/NEB402.
        let a = analyze("classe a\n  funcao principal()\n    esse.x = 0\n  fim\nfim\n");
        let bad: Vec<&str> = a.diagnostics.iter().map(|d| d.code.as_str())
            .filter(|c| *c == "NEB101" || *c == "NEB402").collect();
        assert!(bad.is_empty(), "diagnósticos indevidos: {:?}", bad);
    }

    #[test]
    fn union_and_optional_types() {
        // `número ou nulo` e o açúcar `número?` são anotações válidas (sem
        // NEB301); literal incompatível com todos os ramos continua NEB302.
        let ok = analyze("declarar __val: número ou nulo = nulo\ndeclarar y: número? = 5\n");
        let bad: Vec<&str> = ok.diagnostics.iter().map(|d| d.code.as_str())
            .filter(|c| *c == "NEB301" || *c == "NEB302").collect();
        assert!(bad.is_empty(), "anotação válida acusada: {:?}", bad);
        let bad2 = analyze("declarar __val: número ou nulo = \"texto\"\n");
        assert!(bad2.diagnostics.iter().any(|d| d.code == "NEB302"), "esperava NEB302: {:?}", bad2.diagnostics);
    }

    #[test]
    fn esse_member_assign_declares_attr() {
        // `esse.x = 0` declara o atributo x (runtime cria o campo): sem NEB404.
        let a = analyze("classe a\n  funcao principal()\n    esse.x = 0\n  fim\n  funcao ler usando (esse)\n    retornar esse.x\n  fim\nfim\n");
        let bad: Vec<&str> = a.diagnostics.iter().map(|d| d.code.as_str())
            .filter(|c| *c == "NEB404" || *c == "NEB101").collect();
        assert!(bad.is_empty(), "diagnósticos indevidos: {:?}", bad);
    }

    #[test]
    fn forward_references_within_module() {
        // Classe/função definida mais abaixo pode ser referenciada acima
        // (resolução em tempo de chamada) — sem NEB101 falso.
        let src = "classe A\n  funcao roda usando (esse)\n    retornar B()\n  fim\nfim\nclasse B\n  construtor(esse)\n  fim\nfim\nfuncao principal usando ()\n  retornar depois()\n fim\nfuncao depois usando ()\n  retornar limite\nfim\ndeclarar limite = 7\n";
        let a = analyze(src);
        let bad: Vec<String> = a.diagnostics.iter()
            .filter(|d| d.code == "NEB101")
            .map(|d| d.message.clone())
            .collect();
        assert!(bad.is_empty(), "forward reference acusada: {:?}", bad);
    }

    #[test]
    fn assign_to_outer_var_updates_it() {
        // Atribuir a variável de fora dentro de função atualiza a externa
        // (semântica real dos três motores) — sem NEB209/NEB202 falsos.
        let a = analyze("declarar x = 1\nfuncao muda usando ()\n  x = 2\nfim\nmuda()\nfalar(x)\n");
        let bad: Vec<String> = a.diagnostics.iter()
            .filter(|d| d.code == "NEB209" || d.code == "NEB202")
            .map(|d| format!("{}: {}", d.code, d.message))
            .collect();
        assert!(bad.is_empty(), "atribuição a global acusada: {:?}", bad);
    }

    #[test]
    fn loop_vars_declared_implicitly() {
        // `caminhando i até 10` e `para cada item em lista` declaram a
        // variável do laço: nada de NEB101 falso, e há símbolo p/ hover.
        let src = "funcao principal usando ()\n  caminhando i de 0 ate 10 faca\n    falar(i)\n  fim\n  para cada item em [1, 2] faca\n    falar(item)\n  fim\nfim\n";
        let a = analyze(src);
        let neb101: Vec<String> = a.diagnostics.iter()
            .filter(|d| d.code == "NEB101")
            .map(|d| d.message.clone())
            .collect();
        assert!(neb101.is_empty(), "falso positivo de laço: {:?}", neb101);
        let i = a.definitions.iter().find(|s| s.name == "i").expect("símbolo i");
        assert_eq!(i.ty.as_deref(), Some("inteiro"));
        assert!(a.definitions.iter().any(|s| s.name == "item"), "símbolo item");
    }

    #[test]
    fn method_without_esse_arity() {
        // Regressão (screenshot do parser.neb do nebforge): método definido
        // SEM `esse` explícito é chamado via esse.metodo(args) — o lint
        // descartava o 1º parâmetro real achando que era `esse` e acusava
        // NEB303 "'err1' espera 0 argumento(s), mas recebeu 1".
        let src = "classe B\n  funcao err1(msg)\n    retornar texto(msg)\n  fim\n  funcao falhar(msg)\n    retornar esse.err1(msg)\n  fim\n  funcao com_esse(esse, x)\n    retornar esse.err1(x)\n  fim\n  funcao ruim()\n    retornar esse.err1()\n  fim\nfim\n";
        let a = analyze(src);
        let neb303: Vec<String> = a.diagnostics.iter()
            .filter(|d| d.code == "NEB303")
            .map(|d| d.message.clone())
            .collect();
        assert_eq!(neb303.len(), 1, "esperava só o NEB303 do caso ruim: {:?}", neb303);
        assert!(neb303[0].contains("err1"), "NEB303 inesperado: {:?}", neb303);
    }
}
