use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Severity {
    Erro,
    Aviso,
    Dica,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self { Severity::Erro => "erro", Severity::Aviso => "aviso", Severity::Dica => "dica" }
    }
    pub fn lsp(&self) -> u32 {
        match self { Severity::Erro => 1, Severity::Aviso => 2, Severity::Dica => 4 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextEdit {
    pub line: usize, pub col: usize,
    pub end_line: usize, pub end_col: usize,
    pub new_text: String,
}

#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    /// 1-based, code points.
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub related: Vec<(usize, usize, String)>,
    pub fixes: Vec<TextEdit>,
    pub meta: HashMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SymbolKind {
    Variable,
    Constant,
    Parameter,
    Function,
    Method,
    Class,
    Field,
    Enum,
    ModuleScope,
    Import,
}

#[derive(Debug, Clone)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    /// Tipo anotado (`declarar x: inteiro`) ou inferido de literal.
    pub ty: Option<String>,
    pub annotation: Option<String>,
    /// Parâmetros (funções/métodos) e se têm padrão.
    pub params: Vec<String>,
    pub has_defaults: Vec<bool>,
    /// Texto-fonte do padrão de cada parâmetro (p/ hover/assinatura).
    pub param_defaults: Vec<Option<String>>,
    /// Docstring por comentário: bloco `#` imediatamente acima da definição.
    pub doc: Option<String>,
    pub param_types: Vec<Option<String>>,
    pub return_type: Option<String>,
    /// Classe/método associado (para métodos e campos).
    pub owner_class: Option<String>,
    pub class_info: Option<ClassInfo>,
    /// Posição da definição (1-based).
    pub line: usize,
    pub col: usize,
    /// Escopo dono (índice em Analysis.scopes) quando aplicável.
    pub scope_id: usize,
}

#[derive(Debug, Clone)]
pub struct ClassInfo {
    pub name: String,
    pub parent: Option<String>,
    pub methods: HashMap<String, Symbol>,
    pub attributes: Vec<String>,
    /// Tipo inferido/anotado de cada atributo (para `esse.campo.` e
    /// `obj.campo.` resolverem a classe do campo no completion).
    pub attr_types: HashMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct RefSite {
    pub line: usize,
    pub col: usize,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct OutlineEntry {
    pub name: String,
    pub kind: SymbolKind,
    pub line: usize,
    pub col: usize,
    /// Profundidade no outline (0 = topo).
    pub depth: usize,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScopeKind {
    Module,
    Function,
    Class,
    Block,
}

#[derive(Debug, Clone)]
pub struct Scope {
    pub id: usize,
    pub kind: ScopeKind,
    /// Intervalo (linhas 1-based, inclusivo) que o escopo cobre.
    pub start_line: usize,
    pub end_line: usize,
    pub start_col: usize,
    pub end_col: usize,
    pub name: String,
    /// Pai (índice) para cadeias inner→outer.
    pub parent: Option<usize>,
    pub symbols: Vec<Symbol>,
}

pub fn scope_at(scopes: &[Scope], line: usize, col: usize) -> Option<&Scope> {
    let mut best: Option<&Scope> = None;
    for sc in scopes {
        if line < sc.start_line || line > sc.end_line { continue; }
        if line == sc.start_line && col < sc.start_col { continue; }
        if line == sc.end_line && col > sc.end_col { continue; }
        match best {
            None => best = Some(sc),
            Some(b) => {
                let span_new = sc.end_line - sc.start_line;
                let span_old = b.end_line - b.start_line;
                if span_new < span_old || (span_new == span_old && sc.id > b.id) { best = Some(sc); }
            }
        }
    }
    best
}

#[derive(Debug, Clone, PartialEq)]
pub struct PosRange {
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

#[derive(Debug, Clone)]
pub struct LintConfig {
    pub ignore: Vec<String>,
    pub dicas: bool,
    /// Caminho do arquivo .neblint encontrado, se houver.
    pub path: Option<String>,
}

impl Default for LintConfig {
    fn default() -> Self { LintConfig { ignore: Vec::new(), dicas: false, path: None } }
}
