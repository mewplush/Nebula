//! Linter do nebforge/LSP (Stage 9.3): porta dos 28 códigos NEB do
//! pyneb (`linter.py`), adaptada à AST do rustneb. Adaptações e
//! diferenças intencionais em relação ao pyneb são comentadas junto
//! a cada código/check.
//!
//! Tipos do pyneb lembrados aqui: primitivos `número`(=inteiro/real
//! no rustneb... ver nota), `string`, `booleano`, `nulo`, `lista`,
//! `dicionário`, especiais `qualquer`, `função`, `classe`. O rustneb
//! usa `inteiro/real/texto` como nomes de anotação correntes; o
//! linter aceita os dois vocabulários e normaliza.
//!
//! Mensagens idênticas ao pyneb quando a regra é a mesma.

use std::collections::{HashMap, HashSet};
use nebrt::ast::{BinOp, Expr, Stmt, UnOp};
use nebrt::error::Pos;
use crate::model::{Diagnostic, LintConfig, Severity, TextEdit};
use crate::{types, ModuleIndex, Overlay};

pub const RULES: &[(&str, &str, &str)] = &[
    ("NEB001", "erro", "erro de sintaxe"),
    ("NEB101", "erro", "nome não declarado"),
    ("NEB102", "erro", "atribuição a uma constante"),
    ("NEB104", "erro", "nome inexistente (ou privado) no módulo importado"),
    ("NEB105", "erro", "módulo não encontrado"),
    ("NEB106", "erro", "o módulo não tem esse membro"),
    ("NEB107", "aviso", "módulo importado com erros de sintaxe (análise limitada)"),
    ("NEB201", "aviso", "código inalcançável"),
    ("NEB202", "aviso", "variável ou função local nunca usada"),
    ("NEB203", "dica", "parâmetro nunca usado"),
    ("NEB204", "aviso", "importação nunca usada"),
    ("NEB205", "aviso", "função/classe definida duas vezes no mesmo escopo"),
    ("NEB206", "dica", "nome sombreia uma função nativa"),
    ("NEB207", "dica", "variável criada por atribuição, sem \"declarar\""),
    ("NEB209", "aviso", "atribuição dentro de função cria variável local (a global não muda)"),
    ("NEB210", "dica", "em métodos, \"declarar x\" cria o atributo esse.x (não uma variável local)"),
    ("NEB301", "erro", "tipo desconhecido ou inválido na anotação"),
    ("NEB302", "erro", "valor incompatível com o tipo da variável"),
    ("NEB303", "erro", "quantidade de argumentos incorreta"),
    ("NEB304", "erro", "argumento incompatível com o tipo do parâmetro"),
    ("NEB305", "erro", "retorno incompatível com o tipo declarado"),
    ("NEB306", "aviso", "função com tipo de retorno pode terminar sem retornar"),
    ("NEB401", "erro", "uso inválido de super"),
    ("NEB403", "erro", "superclasse inválida"),
    ("NEB404", "aviso", "atributo ou método inexistente na classe"),
    ("NEB501", "erro", "\"retornar\" fora de uma função"),
    ("NEB502", "erro", "\"parar\"/\"continuar\" fora de um laço"),
];

pub fn severity_of(code: &str) -> Severity {
    match RULES.iter().find(|(c, _, _)| *c == code) {
        Some((_, "erro", _)) => Severity::Erro,
        Some((_, "dica", _)) => Severity::Dica,
        _ => Severity::Aviso,
    }
}

const BUILTINS: &[&str] = &[
    "falar", "tipo", "tamanho", "len", "inteiro", "texto", "str", "mostrar", "entrada", "entrada_bytes", "faixa",
    "ler_arquivo", "escrever_arquivo", "arquivo_existe", "listar_diretorio",
    "ler_bytes", "escrever_bytes", "escrever_erro",
    "argumentos", "variavel_ambiente", "ambiente", "diretorio_atual", "sair",
    "dividir", "picotar", "juntar", "limpar", "substituir", "começa_com", "comeca_com",
    "termina_com", "encontrar", "subtexto", "codigo_char", "ord", "caractere", "chr",
    "maiusculo", "minusculo", "formatar",
    "numero", "real", "piso", "teto", "arredondar", "absoluto", "raiz_quadrada", "raiz",
    "seno", "cosseno", "tangente", "arco_seno", "arco_cosseno", "arco_tangente", "logaritmo", "log10", "exponencial",
    "anexar_arquivo", "remover_arquivo", "renomear_arquivo", "criar_diretorio", "remover_diretorio",
    "eh_diretorio", "eh_arquivo", "tamanho_arquivo", "data_modificacao", "definir_variavel_ambiente",
    "sistema_operacional", "arquitetura", "agora_millis", "monotonico_millis", "esperar_millis",
    "executar_processo", "comando_existe", "bytes_aleatorios", "escrever",
    "regex_compilar", "regex_testar", "regex_buscar", "regex_buscar_todas", "regex_substituir",
    "comprimir_bytes", "descomprimir_bytes", "real_bits_bytes", "real_de_bits", "janela_criar", "janela_membro", "janela_criar", "janela_membro",
    "bit_e", "bit_ou", "bit_ou_exclusivo", "deslocar_esquerda", "deslocar_direita",
    "ordenar", "fatiar", "estourar", "pop", "inserir", "remover", "inverter", "contem",
    "chaves", "valores", "apagar",
];

const PRIMITIVES: &[&str] = &[
    "número", "numero", "inteiro", "real", "texto", "string", "booleano", "nulo", "lista", "dicionário", "tupla",
];
const SPECIAL: &[&str] = &["qualquer", "função", "classe"];

/// `número?` é açúcar para `número ou nulo`.
fn expand_optional(ann: &str) -> String {
    let t = ann.trim();
    match t.strip_suffix('?') {
        Some(b) => format!("{} ou nulo", b.trim()),
        None => t.to_string(),
    }
}

fn split_union(ann: &str) -> Vec<String> {
    ann.split(" ou ").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn normalize_type_name(name: &str) -> &str {
    match name {
        "inteiro" | "real" | "número" | "numero" => "número",
        "texto" => "string",
        // tupla[...] é anotação sobre lista (a representação é lista)
        "tupla" => "lista",
        other => other,
    }
}

fn is_primitive(name: &str) -> bool { PRIMITIVES.contains(&name) }
fn is_special(name: &str) -> bool { SPECIAL.contains(&name) }

fn levenshtein(a: &str, b: &str) -> usize {
    let ca: Vec<char> = a.chars().collect();
    let cb: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=cb.len()).collect();
    let mut cur = vec![0usize; cb.len() + 1];
    for i in 1..=ca.len() {
        cur[0] = i;
        for j in 1..=cb.len() {
            let cost = if ca[i - 1] == cb[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[cb.len()]
}

fn close_matches(name: &str, candidates: &HashSet<String>, n: usize, cutoff: f64) -> Vec<String> {
    let mut scored: Vec<(usize, String)> = candidates.iter()
        .filter(|c| **c != name)
        .map(|c| (levenshtein(name, c), c.clone()))
        .filter(|(d, _)| {
            let maxlen = name.chars().count().max(1) as f64;
            (*d as f64) <= (1.0 - cutoff) * maxlen + 0.5
        })
        .collect();
    scored.sort();
    scored.truncate(n);
    scored.into_iter().map(|(_, c)| c).collect()
}

#[derive(Clone, PartialEq)]
enum SymKind {
    Variable, Parameter, Function, Class, Module, Import, LoopVar, CatchVar, Unknown,
}

#[derive(Clone)]
struct Sym {
    name: String,
    kind: SymKind,
    line: usize, col: usize,
    constant: bool,
    ty: Option<String>,
    inferred: Option<String>,
    params: Vec<(String, bool, Option<String>)>, // nome, tem_default, tipo
    return_type: Option<String>,
    is_method: bool,
    class_name: Option<String>,
    used: bool,
    imported: bool,
    import_line: Option<usize>,
    module: Option<String>, // nome do módulo (para kind Module)
    hoisted: bool,
}

#[derive(Clone)]
struct ClassInfoL {
    name: String,
    parent: Option<String>,
    parent_tok: Option<Pos>,
    parent_known: bool,
    methods: HashMap<String, Sym>,
    attrs: HashSet<String>,
}

impl ClassInfoL {
    fn chain<'a>(&'a self, classes: &'a HashMap<String, ClassInfoL>) -> Vec<&'a ClassInfoL> {
        let mut out = Vec::new();
        let mut cur = Some(self);
        let mut guard = 0;
        while let Some(c) = cur {
            out.push(c);
            guard += 1;
            if guard > 64 { break; }
            cur = c.parent.as_ref().and_then(|p| classes.get(p));
        }
        out
    }
    fn find_method<'a>(&'a self, classes: &'a HashMap<String, ClassInfoL>, name: &str) -> Option<&'a Sym> {
        for c in self.chain(classes) {
            if let Some(m) = c.methods.get(name) { return Some(m); }
        }
        None
    }
    fn has_attr(&self, classes: &HashMap<String, ClassInfoL>, name: &str) -> bool {
        self.chain(classes).iter().any(|c| c.attrs.contains(name))
    }
    fn fully_known(&self, classes: &HashMap<String, ClassInfoL>) -> bool {
        self.chain(classes).iter().all(|c| c.parent_known)
    }
}

struct ScopeL {
    kind: &'static str, // module | function | class
    symbols: HashMap<String, Sym>,
    parent: Option<usize>,
    func: Option<Sym>,
    class_name: Option<String>,
    is_method: bool,
    loop_depth: usize,
}

pub struct Linter {
    file: String,
    source: String,
    lines: Vec<String>,
    ignore: HashSet<String>,
    hints: bool,
    scopes: Vec<ScopeL>,
    classes: HashMap<String, ClassInfoL>,
    modules: HashMap<String, ModuleIndex>,
    module_paths: HashMap<String, String>,
    diagnostics: Vec<Diagnostic>,
    /// Símbolos usados por escopo (para NEB202/203/204): nome -> usado
    used_names: HashSet<String>,
}

impl Linter {
    pub fn new(file: &str, source: &str, config: &LintConfig, modules: HashMap<String, ModuleIndex>) -> Self {
        // Classes importadas entram no mapa (métodos de superclasse importada
        // são visíveis: `Bola` extende `Sprite` de outro módulo).
        let mut classes: HashMap<String, ClassInfoL> = HashMap::new();
        for idx in modules.values() {
            for sym in idx.symbols.values() {
                if sym.kind == crate::model::SymbolKind::Class {
                    if let Some(ci) = &sym.class_info {
                        classes.insert(sym.name.clone(), ClassInfoL {
                            name: sym.name.clone(),
                            parent: ci.parent.clone(),
                            parent_tok: None,
                            parent_known: true,
                            methods: ci.methods.iter().map(|(n, m)| (n.clone(), sym_from_model(m))).collect(),
                            attrs: ci.attributes.iter().cloned().collect(),
                        });
                    }
                }
            }
        }
        Linter {
            file: file.to_string(),
            source: source.to_string(),
            lines: source.lines().map(|s| s.to_string()).collect(),
            ignore: config.ignore.iter().cloned().collect(),
            hints: config.dicas,
            scopes: Vec::new(),
            classes,
            modules,
            module_paths: HashMap::new(),
            diagnostics: Vec::new(),
            used_names: HashSet::new(),
        }
    }

    fn report(&mut self, code: &str, pos: &Pos, end_col: usize, message: String, fixes: Vec<TextEdit>) {
        let sev = severity_of(code);
        if sev == Severity::Dica && !self.hints { return; }
        if self.ignore.contains(code) { return; }
        self.diagnostics.push(Diagnostic {
            code: code.to_string(),
            severity: sev,
            message,
            line: pos.line, col: pos.col,
            end_line: pos.line, end_col,
            related: Vec::new(),
            fixes,
            meta: HashMap::new(),
        });
    }

    fn word_range(&self, pos: &Pos, word: &str) -> (Pos, usize) {
        let len = word.chars().count().max(1);
        let _ = self.lines.get(pos.line.saturating_sub(1));
        (*pos, pos.col + len)
    }

    /// Coluna (1-based) da palavra `word` na linha, a partir de `from_col`.
    /// A AST guarda só o início do comando; o pyneb aponta no nome.
    fn find_word_col(&self, line: usize, word: &str, from_col: usize) -> usize {
        if line == 0 || line > self.lines.len() { return from_col; }
        let text = &self.lines[line - 1];
        let chars: Vec<char> = text.chars().collect();
        let w: Vec<char> = word.chars().collect();
        if w.is_empty() || chars.len() < w.len() { return from_col; }
        let start = from_col.saturating_sub(1);
        let mut i = start;
        while i + w.len() <= chars.len() {
            if chars[i..i + w.len()] == w[..] {
                let before_ok = i == 0 || !(chars[i - 1].is_alphanumeric() || chars[i - 1] == '_');
                let after_ok = i + w.len() >= chars.len() || !(chars[i + w.len()].is_alphanumeric() || chars[i + w.len()] == '_');
                if before_ok && after_ok { return i + 1; }
            }
            i += 1;
        }
        from_col
    }

    /// Posição do nome declarado (após a palavra-chave) numa Decl/FuncDef.
    fn name_pos(&self, pos: &Pos, name: &str) -> Pos {
        let col = self.find_word_col(pos.line, name, pos.col);
        Pos::new(pos.line, col)
    }

    fn lookup(&self, name: &str, mut scope: usize) -> Option<(usize, Sym)> {
        loop {
            if let Some(s) = self.scopes[scope].symbols.get(name) {
                return Some((scope, s.clone()));
            }
            match self.scopes[scope].parent { Some(p) => scope = p, None => return None }
        }
    }

    fn mark_used(&mut self, name: &str) { self.used_names.insert(name.to_string()); }

    fn is_used(&self, name: &str) -> bool { self.used_names.contains(name) }

    fn new_scope(&mut self, kind: &'static str, parent: Option<usize>) -> usize {
        let id = self.scopes.len();
        self.scopes.push(ScopeL {
            kind, symbols: HashMap::new(), parent,
            func: None, class_name: None, is_method: false, loop_depth: 0,
        });
        id
    }

    fn declare(&mut self, scope: usize, sym: Sym, pos: &Pos, duplicate_check: bool) {
        let existing = self.scopes[scope].symbols.get(&sym.name).cloned();
        if duplicate_check {
            if let Some(ex) = &existing {
                if !ex.hoisted
                    && (ex.kind == SymKind::Function || ex.kind == SymKind::Class)
                    && (sym.kind == SymKind::Function || sym.kind == SymKind::Class) {
                    let npos = self.name_pos(pos, &sym.name);
                    let (_, ec) = self.word_range(&npos, &sym.name);
                    self.report("NEB205", &npos, ec,
                        format!("'{}' já foi definido na linha {} deste escopo", sym.name, ex.line), Vec::new());
                }
            }
        }
        if BUILTINS.contains(&sym.name.as_str())
            && self.scopes[scope].kind != "class"
            && matches!(sym.kind, SymKind::Variable | SymKind::Function | SymKind::Class)
            && !sym.imported {
            let npos = self.name_pos(pos, &sym.name);
            let (_, ec) = self.word_range(&npos, &sym.name);
            self.report("NEB206", &npos, ec,
                format!("'{}' sombreia a função nativa de mesmo nome", sym.name), Vec::new());
        }
        self.scopes[scope].symbols.insert(sym.name.clone(), sym);
    }

    /// Declarações do módulo são visíveis por inteiro (hoisting): uma
    /// função/classe pode referenciar outra definida mais abaixo no
    /// arquivo (a resolução é em tempo de chamada). Os símbolos são
    /// provisórios (`hoisted`) e substituídos na visita normal.
    fn hoist_module_defs(&mut self, stmts: &[Stmt], scope: usize) {
        for st in stmts {
            match st {
                Stmt::FuncDef { name, params, param_types, defaults, return_type, pos, .. } => {
                    let params3: Vec<(String, bool, Option<String>)> = params.iter().enumerate().map(|(i, p)| {
                        (p.clone(), defaults.get(i).map(|d| d.is_some()).unwrap_or(false), param_types.get(i).cloned().unwrap_or(None))
                    }).collect();
                    let sym = Sym {
                        name: name.clone(), kind: SymKind::Function, ty: None, inferred: None,
                        line: pos.line, col: pos.col, constant: false,
                        params: params3, return_type: return_type.clone(), is_method: false,
                        class_name: None, used: false, imported: false,
                        import_line: None, module: None, hoisted: true,
                    };
                    self.scopes[scope].symbols.insert(name.clone(), sym);
                }
                Stmt::ClassDef { name, pos, .. } | Stmt::EnumDecl { name, pos, .. } => {
                    let sym = Sym {
                        name: name.clone(), kind: SymKind::Class, ty: None, inferred: None,
                        line: pos.line, col: pos.col, constant: false,
                        params: Vec::new(), return_type: None, is_method: false,
                        class_name: Some(name.clone()), used: false, imported: false,
                        import_line: None, module: None, hoisted: true,
                    };
                    self.scopes[scope].symbols.insert(name.clone(), sym);
                }
                Stmt::Decl { name, ty, constant, pos, .. } => {
                    if !self.scopes[scope].symbols.contains_key(name) {
                        let sym = Sym {
                            name: name.clone(),
                            kind: SymKind::Variable,
                            ty: ty.clone(), inferred: None,
                            line: pos.line, col: pos.col, constant: *constant,
                            params: Vec::new(), return_type: None, is_method: false,
                            class_name: None, used: false, imported: false,
                            import_line: None, module: None, hoisted: true,
                        };
                        self.scopes[scope].symbols.insert(name.clone(), sym);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn lint_stmts(&mut self, stmts: &[Stmt]) {
        let module_scope = self.new_scope("module", None);
        self.hoist_module_defs(stmts, module_scope);
        self.visit_stmts(stmts, module_scope);
        self.report_unused(module_scope);
        self.diagnostics.sort_by(|a, b| (a.line, a.col, a.code.clone()).cmp(&(b.line, b.col, b.code.clone())));
    }

    fn report_unused(&mut self, scope_id: usize) {
        let names: Vec<String> = self.scopes[scope_id].symbols.keys().cloned().collect();
        let kind = self.scopes[scope_id].kind;
        for name in names {
            let sym = self.scopes[scope_id].symbols.get(&name).cloned().unwrap();
            if self.is_used(&name) || name.starts_with('_') { continue; }
            let pos0 = Pos::new(sym.line, sym.col);
            let pos = if sym.kind == SymKind::Parameter
                || matches!(sym.kind, SymKind::Variable | SymKind::Function | SymKind::Import | SymKind::Module) {
                self.name_pos(&pos0, &name)
            } else {
                pos0
            };
            let (_, ec) = self.word_range(&pos, &name);
            if sym.imported {
                if sym.kind == SymKind::Module {
                    self.report("NEB204", &pos, ec,
                        format!("o módulo '{}' foi importado mas nunca é usado", name), Vec::new());
                } else {
                    self.report("NEB204", &pos, ec,
                        format!("'{}' foi importado mas nunca é usado", name), Vec::new());
                }
            } else if kind == "function" && !sym.hoisted {
                match sym.kind {
                    SymKind::Variable => {
                        self.report("NEB202", &pos, ec,
                            format!("a variável '{}' nunca é usada", name),
                            self.rename_unused_fixes(&pos, &name));
                    }
                    SymKind::Function => {
                        self.report("NEB202", &pos, ec,
                            format!("a função local '{}' nunca é usada", name),
                            self.rename_unused_fixes(&pos, &name));
                    }
                    SymKind::Parameter if name != "esse" => {
                        self.report("NEB203", &pos, ec,
                            format!("o parâmetro '{}' nunca é usado", name),
                            self.rename_unused_fixes(&pos, &name));
                    }
                    _ => {}
                }
            }
        }
    }

    fn rename_unused_fixes(&self, pos: &Pos, name: &str) -> Vec<TextEdit> {
        let (_, ec) = self.word_range(&pos, name);
        vec![TextEdit { line: pos.line, col: pos.col, end_line: pos.line, end_col: ec, new_text: format!("_{}", name) }]
    }

    fn suggestion_fixes(&self, pos: &Pos, word: &str, candidates: &HashSet<String>) -> Vec<TextEdit> {
        let mut out = Vec::new();
        for c in close_matches(word, candidates, 3, 0.6) {
            let (_, ec) = self.word_range(&pos, word);
            out.push(TextEdit { line: pos.line, col: pos.col, end_line: pos.line, end_col: ec, new_text: c });
        }
        out
    }

    fn visible_names(&self, mut scope: usize) -> HashSet<String> {
        let mut names: HashSet<String> = BUILTINS.iter().map(|s| s.to_string()).collect();
        loop {
            names.extend(self.scopes[scope].symbols.keys().cloned());
            match self.scopes[scope].parent { Some(p) => scope = p, None => break }
        }
        names
    }

    fn visible_classes(&self, mut scope: usize) -> HashSet<String> {
        let mut names = HashSet::new();
        loop {
            for (n, s) in &self.scopes[scope].symbols {
                if s.kind == SymKind::Class { names.insert(n.clone()); }
            }
            match self.scopes[scope].parent { Some(p) => scope = p, None => break }
        }
        names
    }

    fn method_scope(&self, mut scope: usize) -> Option<usize> {
        loop {
            if self.scopes[scope].kind == "function" && self.scopes[scope].is_method {
                return Some(scope);
            }
            match self.scopes[scope].parent { Some(p) => scope = p, None => return None }
        }
    }

    fn enclosing_function(&self, mut scope: usize) -> Option<usize> {
        loop {
            if self.scopes[scope].kind == "function" { return Some(scope); }
            match self.scopes[scope].parent { Some(p) => scope = p, None => return None }
        }
    }

    // ---------- tipos ----------

    fn class_of_type(&self, name: &str, scope: usize) -> Option<String> {
        let parts: Vec<&str> = name.split('.').collect();
        if parts.len() == 1 {
            if let Some((_, s)) = self.lookup(parts[0], scope) {
                if s.kind == SymKind::Class { return Some(s.name.clone()); }
            }
            return None;
        }
        // modulo.Classe
        if let Some((_, s)) = self.lookup(parts[0], scope) {
            if s.kind == SymKind::Module {
                if let Some(modname) = &s.module {
                    if let Some(idx) = self.modules.get(modname) {
                        if let Some(sym) = idx.symbols.get(parts[1]) {
                            if sym.kind == crate::model::SymbolKind::Class {
                                return Some(sym.name.clone());
                            }
                        }
                    }
                }
            }
        }
        None
    }

    fn check_type_name(&mut self, ann: &str, pos: &Pos, scope: usize) {
        // Variadic (`...Caminho`): valida o tipo do elemento.
        if let Some(rest) = ann.trim().strip_prefix("...") {
            return self.check_type_name(rest.trim(), pos, scope);
        }
        // União (`número ou nulo`) e opcional (`número?`): valida cada ramo.
        let expanded = expand_optional(ann);
        if expanded.contains(" ou ") {
            for part in split_union(&expanded) {
                self.check_type_name(&part, pos, scope);
            }
            return;
        }
        let ann = expanded.as_str();
        // parse simples: nome[args] (aninhado conta profundidade)
        let base = ann.split('[').next().unwrap_or(ann).trim();
        let base = base.split(' ').next().unwrap_or(base);
        let mut depth = 0i32;
        let mut args_count = 0usize;
        let mut has_bracket = false;
        for ch in ann.chars() {
            match ch {
                '[' => { has_bracket = true; if depth == 0 { args_count = 1; } depth += 1; }
                ']' => depth -= 1,
                ',' if depth == 1 => args_count += 1,
                _ => {}
            }
        }
        if !base.is_empty() && !is_primitive(base) && !is_special(base) {
            if self.class_of_type(base, scope).is_none() {
                let exists = self.lookup(base.split('.').next().unwrap_or(base), scope).is_some();
                let mut cands = self.visible_classes(scope);
                for p in PRIMITIVES.iter().chain(SPECIAL.iter()) { cands.insert(p.to_string()); }
                let fixes = self.suggestion_fixes(pos, base, &cands);
                let (_, ec) = self.word_range(&pos, base);
                if exists && !base.contains('.') {
                    self.report("NEB301", pos, ec,
                        format!("'{}' não é uma classe, então não pode ser usado como tipo", base), fixes);
                } else {
                    self.report("NEB301", pos, ec, format!("tipo desconhecido '{}'", base), fixes);
                }
            }
        }
        if has_bracket {
            let ok_arity = (normalize_type_name(base) == "lista" && args_count == 1)
                || (base == "tupla" && args_count >= 1)
                || (normalize_type_name(base) == "dicionário" && (args_count == 1 || args_count == 2));
            if !ok_arity {
                let (_, ec) = self.word_range(&pos, ann);
                if matches!(normalize_type_name(base), "lista" | "dicionário") {
                    let expect = if normalize_type_name(base) == "lista" { "1" } else { "1 ou 2" };
                    self.report("NEB301", pos, ec,
                        format!("o tipo '{}' espera {} parâmetro(s) de tipo", base, expect), Vec::new());
                } else {
                    self.report("NEB301", pos, ec,
                        format!("o tipo '{}' não aceita parâmetros de tipo", base), Vec::new());
                }
            }
            // tipos dos args: entre colchetes
            let inner = ann.split('[').nth(1).and_then(|s| s.strip_suffix(']')).unwrap_or("");
            for part in split_top(inner) {
                let part = part.trim();
                if !part.is_empty() {
                    self.check_type_name(part, pos, scope);
                }
            }
        }
    }

    fn compatible(&self, actual: &Option<String>, expected: &Option<String>, scope: usize) -> bool {
        let (Some(a), Some(e)) = (actual, expected) else { return true };
        // União/opcional dos dois lados: vale se algum ramo for compatível.
        let a_exp = expand_optional(a);
        let e_exp = expand_optional(e);
        if a_exp.contains(" ou ") {
            return split_union(&a_exp).iter().any(|b| self.compatible(&Some(b.clone()), &Some(e_exp.clone()), scope));
        }
        if e_exp.contains(" ou ") {
            return split_union(&e_exp).iter().any(|b| self.compatible(&Some(a_exp.clone()), &Some(b.clone()), scope));
        }
        let (a, e) = (&a_exp, &e_exp);
        let an = normalize_type_name(a.split('[').next().unwrap_or(a).trim());
        let en = normalize_type_name(e.split('[').next().unwrap_or(e).trim());
        if en == "qualquer" || an == "qualquer" { return true; }
        if is_primitive(en) || is_special(en) {
            if en == "número" && (an == "número") { return true; }
            if an != en { return false; }
            // args: lista[T], dicionário[K,V]
            let a_args = type_args(a);
            let e_args = type_args(e);
            if !e_args.is_empty() && !a_args.is_empty() {
                if en == "dicionário" {
                    return self.compatible(&a_args.last().cloned().flatten(), &e_args.last().cloned().flatten(), scope);
                }
                return self.compatible(&a_args[0].clone(), &e_args[0].clone(), scope);
            }
            return true;
        }
        // esperada é classe
        let exp_ci = self.class_of_type(en, scope);
        if is_primitive(an) || is_special(an) {
            return exp_ci.is_none();
        }
        let act_ci = if self.classes.contains_key(an) { Some(an.to_string()) } else { self.class_of_type(an, scope) };
        match (exp_ci, act_ci) {
            (Some(exp), Some(act)) => self.inherits(&act, &exp),
            _ => true,
        }
    }

    fn inherits(&self, class: &str, ancestor: &str) -> bool {
        if class == ancestor { return true; }
        let mut cur = self.classes.get(class).and_then(|c| c.parent.clone());
        let mut guard = 0;
        while let Some(p) = cur {
            if p == ancestor { return true; }
            guard += 1;
            if guard > 64 { break; }
            cur = self.classes.get(&p).and_then(|c| c.parent.clone());
        }
        false
    }

    fn infer(&mut self, e: &Expr, scope: usize) -> Option<String> {
        match e {
            Expr::Int(..) => Some("inteiro".to_string()),
            Expr::Float(..) => Some("real".to_string()),
            Expr::Str(..) => Some("texto".to_string()),
            Expr::Bool(..) => Some("booleano".to_string()),
            Expr::Nulo(_) => Some("nulo".to_string()),
            Expr::List(items, _) => {
                let kinds: Vec<Option<String>> = items.iter().map(|it| self.infer(it, scope)).collect();
                if let Some(first) = kinds.first().cloned().flatten() {
                    if kinds.iter().all(|k| k.as_deref() == Some(first.as_str())) {
                        return Some(format!("lista[{}]", first));
                    }
                }
                Some("lista".to_string())
            }
            Expr::Dict(_, _) => Some("dicionário".to_string()),
            Expr::Lambda { .. } => Some("função".to_string()),
            Expr::Var(name, _) => {
                if name == "nulo" { return Some("nulo".to_string()); }
                match self.lookup(name, scope) {
                    Some((_, s)) => {
                        match s.kind {
                            SymKind::Function => Some("função".to_string()),
                            SymKind::Class => Some("classe".to_string()),
                            _ => s.ty.clone().or_else(|| s.inferred.clone()),
                        }
                    }
                    None => None,
                }
            }
            Expr::Unary { op, expr, .. } => {
                if matches!(op, UnOp::Not) { return Some("booleano".to_string()); }
                match self.infer(expr, scope) {
                    Some(t) if normalize_type_name(&t) == "número" => Some(t),
                    _ => None,
                }
            }
            Expr::Binary { op, left, right, .. } => {
                match op {
                    BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq | BinOp::In => {
                        return Some("booleano".to_string());
                    }
                    BinOp::And | BinOp::Or => return None,
                    _ => {}
                }
                let l = self.infer(left, scope);
                let r = self.infer(right, scope);
                let (Some(l), Some(r)) = (l, r) else { return None };
                let ln = normalize_type_name(l.split('[').next().unwrap_or(&l));
                let rn = normalize_type_name(r.split('[').next().unwrap_or(&r));
                if ln == "número" && rn == "número" { return Some("número".to_string()); }
                if matches!(op, BinOp::Add) && ln == "string" && rn == "string" { return Some("texto".to_string()); }
                if matches!(op, BinOp::Mul)
                    && ((ln == "string" && rn == "número") || (ln == "número" && rn == "string")) {
                    return Some("texto".to_string());
                }
                None
            }
            Expr::Call { callee, .. } => self.infer_call(callee, scope),
            Expr::Member { target, name, .. } => {
                if let Expr::Var(vname, _) = &**target {
                    if vname == "esse" {
                        if let Some(ms) = self.method_scope(scope) {
                            if let Some(cn) = self.scopes[ms].class_name.clone() {
                                if let Some(ci) = self.classes.get(&cn).cloned() {
                                    if let Some(m) = ci.find_method(&self.classes, name) {
                                        return Some("função".to_string());
                                        #[allow(unreachable_code)] { let _ = m; }
                                    }
                                }
                            }
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn callee_symbol(&self, callee: &Expr, scope: usize) -> Option<Sym> {
        match callee {
            Expr::Var(name, _) => self.lookup(name, scope).map(|(_, s)| s),
            Expr::Member { target, name, .. } => {
                match &**target {
                    Expr::Var(vname, _) => {
                        if let Some((_, base)) = self.lookup(vname, scope) {
                            if base.kind == SymKind::Module {
                                if let Some(modname) = &base.module {
                                    if let Some(idx) = self.modules.get(modname) {
                                        if let Some(ms) = idx.symbols.get(name) {
                                            return Some(sym_from_model(ms));
                                        }
                                    }
                                }
                            }
                        }
                        self.instance_class_of(vname, scope)
                            .and_then(|cn| self.classes.get(&cn).and_then(|ci| ci.find_method(&self.classes, name).cloned()))
                    }
                    Expr::Super(_) => {
                        let ms = self.method_scope(scope)?;
                        let cn = self.scopes[ms].class_name.clone()?;
                        let parent = self.classes.get(&cn)?.parent.clone()?;
                        self.classes.get(&parent)?.find_method(&self.classes, name).cloned()
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn instance_class_of(&self, varname: &str, scope: usize) -> Option<String> {
        if varname == "esse" {
            let ms = self.method_scope(scope)?;
            return self.scopes[ms].class_name.clone();
        }
        let (_, s) = self.lookup(varname, scope)?;
        let t = s.ty.clone().or_else(|| s.inferred.clone())?;
        // `Pessoa?` / `Pessoa ou nulo`: o primeiro ramo que é classe vale.
        for cand in split_union(&expand_optional(&t)) {
            let base = cand.split('[').next().unwrap_or(&cand).trim().trim_end_matches('?');
            if base.is_empty() || is_primitive(base) || is_special(base) { continue; }
            if self.classes.contains_key(base) { return Some(base.to_string()); }
            if let Some(c) = self.class_of_type(base, scope) { return Some(c); }
        }
        None
    }

    fn infer_call(&mut self, callee: &Expr, scope: usize) -> Option<String> {
        if let Some(sym) = self.callee_symbol(callee, scope) {
            match sym.kind {
                SymKind::Class => return Some(sym.name.clone()),
                SymKind::Function | SymKind::Import => return sym.return_type.clone(),
                _ => {}
            }
        }
        if let Expr::Var(name, _) = callee {
            if self.lookup(name, scope).is_none() {
                return match name.as_str() {
                    "texto" | "str" | "tipo" => Some("texto".to_string()),
                    "tamanho" | "len" | "inteiro" | "numero" | "real" | "piso" | "teto"
                    | "arredondar" | "absoluto" | "raiz_quadrada" | "raiz" => Some("número".to_string()),
                    _ => None,
                };
            }
        }
        None
    }

    // ---------- visita ----------

    fn visit_stmts(&mut self, stmts: &[Stmt], scope: usize) {
        self.visit_list(stmts, scope);
    }

    fn visit_list(&mut self, stmts: &[Stmt], scope: usize) {
        let mut terminated = false;
        for st in stmts {
            if terminated {
                let pos0 = stmt_pos(st);
                let first_col = self.lines.get(pos0.line.saturating_sub(1))
                    .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count() + 1)
                    .unwrap_or(pos0.col);
                let pos = Pos::new(pos0.line, first_col);
                let (_, ec) = self.word_range(&pos, "x");
                let fixes = self.remove_statement_fixes(st);
                self.report("NEB201", &pos, ec,
                    "código inalcançável (vem depois de retornar/parar/continuar/levantar)".to_string(), fixes);
                terminated = false;
            }
            self.visit_stmt(st, scope);
            if terminates_stmt(st) { terminated = true; }
        }
    }

    fn remove_statement_fixes(&self, st: &Stmt) -> Vec<TextEdit> {
        let pos = stmt_pos(st);
        let ln0 = pos.line;
        if ln0 == 0 || ln0 > self.lines.len() { return Vec::new(); }
        let line = &self.lines[ln0 - 1];
        if line.trim().is_empty() { return Vec::new(); }
        // só linhas simples (não abre bloco)
        let trimmed = line.trim_end();
        if trimmed.ends_with("então") || trimmed.ends_with("faça") || trimmed.ends_with("entao") || trimmed.ends_with("faca") {
            return Vec::new();
        }
        vec![TextEdit {
            line: ln0, col: 1, end_line: ln0, end_col: line.chars().count() + 1,
            new_text: String::new(),
        }]
    }

    fn visit_stmt(&mut self, st: &Stmt, scope: usize) {
        match st {
            Stmt::Expr(e) => self.visit_expr(e, scope),
            Stmt::Decl { name, ty, value, pos, constant } => {
                self.visit_expr(value, scope);
                let value_type = self.infer(value, scope);
                if let Some(ann) = ty {
                    let tpos = self.name_pos(pos, ann.split('[').next().unwrap_or(ann).trim());
                    self.check_type_name(ann, &tpos, scope);
                }
                let ms = self.method_scope(scope);
                if let Some(ms_id) = ms {
                    let method_has_esse = self.scopes[ms_id].func.as_ref()
                        .map(|f| f.params.first().map(|p| p.0 == "esse").unwrap_or(false))
                        .unwrap_or(false);
                    if method_has_esse && self.scopes[ms_id].class_name.is_some() {
                        if let Some(cn) = self.scopes[ms_id].class_name.clone() {
                            if let Some(ci) = self.classes.get_mut(&cn) { ci.attrs.insert(name.clone()); }
                        }
                        let npos = self.name_pos(pos, name);
                        let (_, ec) = self.word_range(&npos, name);
                        let mut fixes = Vec::new();
                        if let Some(line_text) = self.lines.get(pos.line - 1) {
                            let nome_col0 = npos.col - 1;
                            if nome_col0 < line_text.len() && line_text[nome_col0..].starts_with(name) {
                                let before = &line_text[..nome_col0];
                                if before.trim_end().ends_with("declarar") || before.trim_end().ends_with("constante") {
                                    let col_declarar = before.rfind("declarar").unwrap_or(0) + 1;
                                    fixes.push(TextEdit {
                                        line: pos.line, col: col_declarar,
                                        end_line: pos.line, end_col: ec,
                                        new_text: format!("esse.{}", name),
                                    });
                                }
                            }
                        }
                        self.report("NEB210", &npos, ec,
                            format!("dentro de métodos, 'declarar {}' cria o atributo 'esse.{}', não uma variável local", name, name),
                            fixes);
                        return;
                    }
                }
                // constante?
                if let Some((_, ex)) = self.lookup(name, scope) {
                    if ex.constant && !ex.hoisted {
                        let npos = self.name_pos(pos, name);
                        let (_, ec) = self.word_range(&npos, name);
                        self.report("NEB102", &npos, ec,
                            format!("'{}' é uma constante e não pode ser alterada", name), Vec::new());
                        return;
                    }
                }
                let declared = ty.clone().or_else(|| self.lookup(name, scope).and_then(|(_, s)| s.ty.clone()));
                if let (Some(ann), Some(vt)) = (&declared, &value_type) {
                    if !self.compatible(&Some(vt.clone()), &Some(ann.clone()), scope) {
                        let vpos = expr_pos_of(value);
                        let (_, ec) = self.word_range(&vpos, "x");
                        self.report("NEB302", &vpos, ec,
                            format!("'{}' é do tipo '{}', mas o valor é '{}'", name, ann, vt), Vec::new());
                    }
                }
                let kind = if *constant { SymKind::Variable } else { SymKind::Variable };
                let inferred = if ty.is_none() { value_type.clone() } else { None };
                let sym = Sym {
                    name: name.clone(), kind, ty: ty.clone(), inferred,
                    line: pos.line, col: pos.col, constant: *constant,
                    params: Vec::new(), return_type: None, is_method: false,
                    class_name: None, used: false, imported: false,
                    import_line: None, module: None, hoisted: false,
                };
                self.declare(scope, sym, pos, false);
            }
            Stmt::Assign { name, value, pos } => {
                self.visit_expr(value, scope);
                self.visit_assign_name(name, pos, scope, true, None, None);
            }
            Stmt::MemberAssign { target, name, value, .. } => {
                // `esse.x = v` declara o atributo x (o runtime cria o campo
                // na atribuição): registra na classe e não lê o membro —
                // senão NEB404 falso de "x nunca declarado".
                let mut handled = false;
                if let Expr::Var(vname, _) = target {
                    if vname == "esse" {
                        if let Some(ms) = self.method_scope(scope) {
                            if let Some(cn) = self.scopes[ms].class_name.clone() {
                                if let Some(ci) = self.classes.get_mut(&cn) {
                                    ci.attrs.insert(name.clone());
                                }
                                handled = true;
                            }
                        }
                    }
                }
                if !handled {
                    self.visit_expr(target, scope);
                }
                self.visit_expr(value, scope);
            }
            Stmt::IndexAssign { target, index, value, .. } => {
                self.visit_expr(target, scope);
                self.visit_expr(index, scope);
                self.visit_expr(value, scope);
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                self.visit_expr(cond, scope);
                self.visit_list(then_body, scope);
                self.visit_list(else_body, scope);
            }
            Stmt::While { cond, body, .. } => {
                self.visit_expr(cond, scope);
                self.scopes[scope].loop_depth += 1;
                self.visit_list(body, scope);
                self.scopes[scope].loop_depth -= 1;
            }
            Stmt::FuncDef { .. } => self.visit_funcdef(st, scope),
            Stmt::Return(value, pos) => {
                if let Some(v) = value { self.visit_expr(v, scope); }
                let fscope = match self.enclosing_function(scope) {
                    None => {
                        self.report("NEB501", pos, pos.col + 8,
                            "'retornar' só pode ser usado dentro de uma função".to_string(), Vec::new());
                        return;
                    }
                    Some(f) => f,
                };
                let func = self.scopes[fscope].func.clone();
                if let (Some(f), Some(rt)) = (func, self.scopes[fscope].func.as_ref().and_then(|f| f.return_type.clone())) {
                    let actual = match value {
                        Some(v) => self.infer(v, scope),
                        None => Some("nulo".to_string()),
                    };
                    if actual.is_some() && !self.compatible(&actual, &Some(rt.clone()), scope) {
                        let tpos = value.as_ref().map(|v| expr_pos_of(v)).unwrap_or(*pos);
                        let (_, ec) = self.word_range(&tpos, "x");
                        self.report("NEB305", &tpos, ec,
                            format!("'{}' declara retorno '{}', mas retorna '{}'", f.name, rt, actual.unwrap()), Vec::new());
                    }
                }
            }
            Stmt::Block(stmts) => self.visit_list(stmts, scope),
            Stmt::ClassDef { .. } => self.visit_classdef(st, scope),
            Stmt::EnumDecl { name, pos, .. } => {
                let sym = Sym {
                    name: name.clone(), kind: SymKind::Class, ty: None, inferred: None,
                    line: pos.line, col: pos.col, constant: false,
                    params: Vec::new(), return_type: None, is_method: false,
                    class_name: Some(name.clone()), used: false, imported: false,
                    import_line: None, module: None, hoisted: false,
                };
                self.declare(scope, sym, pos, true);
                self.classes.insert(name.clone(), ClassInfoL {
                    name: name.clone(), parent: None, parent_tok: None, parent_known: true,
                    methods: HashMap::new(), attrs: HashSet::new(),
                });
            }
            Stmt::ForEach { var, iter, body, pos, .. } => {
                self.visit_expr(iter, scope);
                self.hoist_assignments(body, scope);
                let sym = Sym {
                    name: var.clone(), kind: SymKind::LoopVar, ty: None, inferred: None,
                    line: pos.line, col: pos.col, constant: false,
                    params: Vec::new(), return_type: None, is_method: false,
                    class_name: None, used: true, imported: false,
                    import_line: None, module: None, hoisted: false,
                };
                self.scopes[scope].symbols.insert(var.clone(), sym);
                self.scopes[scope].loop_depth += 1;
                self.visit_list(body, scope);
                self.scopes[scope].loop_depth -= 1;
            }
            Stmt::ForRange { var, start, end, step, body, pos, .. } => {
                self.visit_expr(start, scope);
                self.visit_expr(end, scope);
                if let Some(s) = step { self.visit_expr(s, scope); }
                self.hoist_assignments(body, scope);
                // `caminhando i até 10` declara i implicitamente (inteiro),
                // igual ao LoopVar do `para cada` — sem isto, NEB101 falso.
                let sym = Sym {
                    name: var.clone(), kind: SymKind::LoopVar, ty: None, inferred: Some("inteiro".to_string()),
                    line: pos.line, col: pos.col, constant: false,
                    params: Vec::new(), return_type: None, is_method: false,
                    class_name: None, used: true, imported: false,
                    import_line: None, module: None, hoisted: false,
                };
                self.scopes[scope].symbols.insert(var.clone(), sym);
                self.scopes[scope].loop_depth += 1;
                self.visit_list(body, scope);
                self.scopes[scope].loop_depth -= 1;
            }
            Stmt::Import { names, module, alias, pos } => {
                self.visit_import(names, module, alias.as_deref(), pos, scope);
            }
            Stmt::Conferir { cond, msg, name, .. } => {
                self.visit_expr(cond, scope);
                if let Some(m) = msg { self.visit_expr(m, scope); }
                if let Some(n) = name { self.visit_expr(n, scope); }
            }
            Stmt::Raise { name, details, .. } => {
                self.visit_expr(name, scope);
                self.visit_expr(details, scope);
            }
            Stmt::TryCatch { try_body, err_name, catch_body, pos, .. } => {
                self.visit_list(try_body, scope);
                if let Some(en) = err_name {
                    let sym = Sym {
                        name: en.clone(), kind: SymKind::CatchVar, ty: None, inferred: None,
                        line: pos.line, col: pos.col, constant: false,
                        params: Vec::new(), return_type: None, is_method: false,
                        class_name: None, used: true, imported: false,
                        import_line: None, module: None, hoisted: false,
                    };
                    self.scopes[scope].symbols.insert(en.clone(), sym);
                }
                self.visit_list(catch_body, scope);
            }
            Stmt::Switch { expr, cases, default, .. } => {
                self.visit_expr(expr, scope);
                for (cv, body) in cases {
                    self.visit_expr(cv, scope);
                    self.visit_list(body, scope);
                }
                if let Some(body) = default { self.visit_list(body, scope); }
            }
            Stmt::Break(pos) => {
                if self.scopes[scope].loop_depth == 0 {
                    self.report("NEB502", pos, pos.col + 6,
                        "'parar' só pode ser usado dentro de um laço".to_string(), Vec::new());
                }
            }
            Stmt::Continue(pos) => {
                if self.scopes[scope].loop_depth == 0 {
                    self.report("NEB502", pos, pos.col + 9,
                        "'continuar' só pode ser usado dentro de um laço".to_string(), Vec::new());
                }
            }
            Stmt::Error { .. } => {}
        }
    }

    fn visit_assign_name(&mut self, name: &str, pos: &Pos, scope: usize, change_value: bool, _ann: Option<String>, _value_name: Option<String>) {
        let existing = self.lookup(name, scope);
        let ms = self.method_scope(scope);
        if let Some(ms_id) = ms {
            if self.scopes[ms_id].class_name.is_some() {
                if let Some(cn) = self.scopes[ms_id].class_name.clone() {
                    if let Some(ci) = self.classes.get_mut(&cn) { ci.attrs.insert(name.to_string()); }
                }
                return;
            }
        }
        if let Some((_, ex)) = &existing {
            if ex.constant && !ex.hoisted {
                let (_, ec) = self.word_range(&pos, name);
                self.report("NEB102", pos, ec,
                    format!("'{}' é uma constante e não pode ser alterada", name), Vec::new());
                return;
            }
        }
        if self.scopes[scope].symbols.contains_key(name) {
            self.mark_used(name);
            return;
        }
        // Runtime (os três motores): atribuição a nome existente em escopo
        // externo ATUALIZA essa variável — não cria local sombreada.
        if let Some((escopo_ex, _)) = &existing {
            if *escopo_ex != scope {
                self.mark_used(name);
                return;
            }
        }
        if change_value {
            if let Some((_, ex)) = &existing {
                if self.scopes[scope].kind == "function"
                    && matches!(ex.kind, SymKind::Variable | SymKind::LoopVar | SymKind::CatchVar | SymKind::Parameter) {
                    let (_, ec) = self.word_range(&pos, name);
                    let fixes = vec![TextEdit {
                        line: pos.line, col: pos.col, end_line: pos.line, end_col: pos.col,
                        new_text: "declarar ".to_string(),
                    }];
                    self.report("NEB209", pos, ec,
                        format!("esta atribuição cria uma variável local '{}'; a variável de fora não será alterada", name), fixes);
                }
            } else if !BUILTINS.contains(&name) {
                let (_, ec) = self.word_range(&pos, name);
                let fixes = vec![TextEdit {
                    line: pos.line, col: pos.col, end_line: pos.line, end_col: pos.col,
                    new_text: "declarar ".to_string(),
                }];
                self.report("NEB207", pos, ec,
                    format!("'{}' foi criada por atribuição; considere usar 'declarar {}'", name, name), fixes);
            }
        }
        let sym = Sym {
            name: name.to_string(), kind: SymKind::Variable, ty: None, inferred: None,
            line: pos.line, col: pos.col, constant: false,
            params: Vec::new(), return_type: None, is_method: false,
            class_name: None, used: false, imported: false,
            import_line: None, module: None, hoisted: false,
        };
        self.declare(scope, sym, pos, false);
    }

    fn hoist_assignments(&mut self, stmts: &[Stmt], scope: usize) {
        let mut names: Vec<(String, Pos)> = Vec::new();
        collect_assign_names(stmts, &mut names);
        for (n, p) in names {
            if self.lookup(&n, scope).is_none() {
                let sym = Sym {
                    name: n.clone(), kind: SymKind::Variable, ty: None, inferred: None,
                    line: p.line, col: p.col, constant: false,
                    params: Vec::new(), return_type: None, is_method: false,
                    class_name: None, used: false, imported: false,
                    import_line: None, module: None, hoisted: true,
                };
                self.scopes[scope].symbols.insert(n, sym);
            }
        }
    }

    fn visit_funcdef(&mut self, st: &Stmt, scope: usize) {
        let (name, params, param_types, defaults, return_type, body, pos) = match st {
            Stmt::FuncDef { name, params, param_types, defaults, return_type, body, pos, .. } =>
                (name.clone(), params.clone(), param_types.clone(), defaults.clone(), return_type.clone(), body.clone(), pos),
            _ => return,
        };
        let in_class = self.scopes[scope].kind == "class";
        let params3: Vec<(String, bool, Option<String>)> = params.iter().enumerate().map(|(i, p)| {
            (p.clone(), defaults.get(i).map(|d| d.is_some()).unwrap_or(false), param_types.get(i).cloned().unwrap_or(None))
        }).collect();
        let sym = Sym {
            name: name.clone(),
            kind: if in_class { SymKind::Function } else { SymKind::Function },
            ty: None, inferred: None,
            line: pos.line, col: pos.col, constant: false,
            params: params3, return_type: return_type.clone(), is_method: in_class,
            class_name: self.scopes[scope].class_name.clone(), used: false, imported: false,
            import_line: None, module: None, hoisted: false,
        };
        // padrões avaliados no escopo de definição
        for d in defaults.iter().flatten() { self.visit_expr(d, scope); }

        if in_class {
            // `esse` é implícito em método (o runtime sempre o injeta via
            // bind): declará-lo como 1º parâmetro é opcional — NEB402
            // aposentado (achava erro num programa que roda).
            if let Some(cn) = self.scopes[scope].class_name.clone() {
                if self.classes.get(&cn).map(|ci| ci.methods.get(&name).map(|s| !s.hoisted).unwrap_or(false)).unwrap_or(false) {
                    let existing_line = self.classes[&cn].methods[&name].line;
                    let npos = self.name_pos(&pos, &name);
                    let (_, ec) = self.word_range(&npos, &name);
                    self.report("NEB205", &npos, ec,
                        format!("o método '{}' já foi definido na linha {}", name, existing_line), Vec::new());
                }
                if let Some(ci) = self.classes.get_mut(&cn) { ci.methods.insert(name.clone(), sym.clone()); }
            }
            self.scopes[scope].symbols.insert(name.clone(), sym.clone());
        } else {
            self.declare(scope, sym.clone(), pos, true);
        }

        let defining_scope = if in_class { self.scopes[scope].parent.unwrap_or(scope) } else { scope };
        self.analyze_function(&params, &param_types, &defaults, &return_type, &body, pos, sym, defining_scope, in_class);
    }

    fn analyze_function(&mut self, params: &[String], param_types: &[Option<String>], _defaults: &[Option<Expr>], return_type: &Option<String>, body: &[Stmt], pos: &Pos, sym: Sym, defining_scope: usize, is_method: bool) {
        let fscope = self.new_scope("function", Some(defining_scope));
        self.scopes[fscope].is_method = is_method;
        self.scopes[fscope].class_name = sym.class_name.clone();
        self.scopes[fscope].func = Some(sym.clone());
        for (i, p) in params.iter().enumerate() {
            let ty = param_types.get(i).cloned().unwrap_or(None);
            if let Some(t) = &ty { self.check_type_name(t, pos, defining_scope); }
            let mut psym = Sym {
                name: p.clone(), kind: SymKind::Parameter, ty: ty.clone(), inferred: None,
                line: pos.line, col: pos.col, constant: false,
                params: Vec::new(), return_type: None, is_method: false,
                class_name: None, used: false, imported: false,
                import_line: None, module: None, hoisted: false,
            };
            if is_method && i == 0 && p == "esse" {
                if let Some(cn) = &sym.class_name { psym.inferred = Some(cn.clone()); }
                psym.used = true;
            }
            self.scopes[fscope].symbols.insert(p.clone(), psym);
        }
        // Método sem `esse` explícito: o runtime injeta `esse` via bind,
        // então ele está declarado implicitamente (sem NEB101 falso).
        if is_method && params.first().map(|p| p.as_str()) != Some("esse") {
            let psym = Sym {
                name: "esse".to_string(), kind: SymKind::Parameter, ty: None,
                inferred: sym.class_name.clone(),
                line: pos.line, col: pos.col, constant: false,
                params: Vec::new(), return_type: None, is_method: false,
                class_name: None, used: true, imported: false,
                import_line: None, module: None, hoisted: false,
            };
            self.scopes[fscope].symbols.insert("esse".to_string(), psym);
        }
        if let Some(rt) = return_type { self.check_type_name(rt, pos, defining_scope); }
        self.visit_list(body, fscope);
        if let Some(rt) = return_type {
            if !list_terminates(body) && !self.compatible(&Some("nulo".to_string()), &Some(rt.clone()), defining_scope) {
                let (_, ec) = self.word_range(&pos, &sym.name);
                self.report("NEB306", pos, ec,
                    format!("'{}' declara retorno '{}', mas pode terminar sem 'retornar'", sym.name, rt), Vec::new());
            }
        }
        self.report_unused(fscope);
    }

    fn visit_classdef(&mut self, st: &Stmt, scope: usize) {
        let (name, parent, methods, pos) = match st {
            Stmt::ClassDef { name, parent, methods, pos } => (name.clone(), parent.clone(), methods.clone(), *pos),
            _ => return,
        };
        let mut ci = ClassInfoL {
            name: name.clone(), parent: None, parent_tok: parent.as_ref().map(|_| pos),
            parent_known: parent.is_none(), methods: HashMap::new(), attrs: HashSet::new(),
        };
        if let Some(pname) = &parent {
            match self.lookup(pname, scope) {
                None => {
                    if !BUILTINS.contains(&pname.as_str()) {
                        let ppos = self.name_pos(&pos, pname);
                        let cands = self.visible_classes(scope);
                        let fixes = self.suggestion_fixes(&ppos, pname, &cands);
                        let (_, ec) = self.word_range(&ppos, pname);
                        self.report("NEB403", &ppos, ec,
                            format!("a superclasse '{}' não existe", pname), fixes);
                    }
                }
                Some((_, ps)) => {
                    self.mark_used(pname);
                    if ps.kind == SymKind::Class {
                        ci.parent = Some(pname.clone());
                        ci.parent_known = true;
                    } else if matches!(ps.kind, SymKind::Import | SymKind::Module | SymKind::Unknown) {
                        // desconhecida: aceita sem erro (análise limitada)
                    } else {
                        let ppos = self.name_pos(&pos, pname);
                        let (_, ec) = self.word_range(&ppos, pname);
                        self.report("NEB403", &ppos, ec,
                            format!("'{}' não é uma classe", pname), Vec::new());
                    }
                }
            }
        }
        self.classes.insert(name.clone(), ci);
        // Pré-registra campos e assinaturas de métodos: o corpo da classe
        // pode chamar métodos definidos mais abaixo (ex.: construtor
        // chamando _auxiliar) sem NEB404 falso.
        for m in &methods {
            match m {
                Stmt::Decl { name: dn, .. } => {
                    if let Some(ci2) = self.classes.get_mut(&name) { ci2.attrs.insert(dn.clone()); }
                }
                Stmt::FuncDef { name: mn, params, param_types, defaults, return_type, pos: mp, .. } => {
                    let params3: Vec<(String, bool, Option<String>)> = params.iter().enumerate().map(|(i, p)| {
                        (p.clone(), defaults.get(i).map(|d| d.is_some()).unwrap_or(false), param_types.get(i).cloned().unwrap_or(None))
                    }).collect();
                    let msym = Sym {
                        name: mn.clone(), kind: SymKind::Function, ty: None, inferred: None,
                        line: mp.line, col: mp.col, constant: false,
                        params: params3, return_type: return_type.clone(), is_method: true,
                        class_name: Some(name.clone()), used: false, imported: false,
                        import_line: None, module: None, hoisted: true,
                    };
                    if let Some(ci2) = self.classes.get_mut(&name) { ci2.methods.insert(mn.clone(), msym); }
                }
                _ => {}
            }
        }
        let sym = Sym {
            name: name.clone(), kind: SymKind::Class, ty: None, inferred: None,
            line: pos.line, col: pos.col, constant: false,
            params: Vec::new(), return_type: None, is_method: false,
            class_name: Some(name.clone()), used: false, imported: false,
            import_line: None, module: None, hoisted: false,
        };
        self.declare(scope, sym, &pos, true);
        let cscope = self.new_scope("class", Some(scope));
        self.scopes[cscope].class_name = Some(name.clone());
        for m in &methods { self.visit_stmt(m, cscope); }
        // campos declarados no corpo da classe
        let mut extra_attrs: HashSet<String> = HashSet::new();
        for m in &methods {
            if let Stmt::Decl { name: dn, .. } = m { extra_attrs.insert(dn.clone()); }
        }
        if let Some(ci2) = self.classes.get_mut(&name) {
            ci2.attrs.extend(extra_attrs);
        }
    }

    fn visit_import(&mut self, names: &[String], module: &str, alias: Option<&str>, pos: &Pos, scope: usize) {
        let info = self.modules.get(module).cloned_index();
        let mpos = self.name_pos(pos, module);
        if info.is_none() {
            let (_, ec) = self.word_range(&mpos, module);
            self.report("NEB105", &mpos, ec, format!("módulo '{}' não encontrado", module), Vec::new());
        }
        let partial = self.modules.get(module).map(|m| m_is_partial(m)).unwrap_or(false);
        if self.modules.contains_key(module) && partial {
            let (_, ec) = self.word_range(&mpos, module);
            self.report("NEB107", &mpos, ec,
                format!("o módulo '{}' tem erro de sintaxe; a análise dele é limitada", module), Vec::new());
        }
        if let Some(a) = alias {
            let sym = Sym {
                name: a.to_string(), kind: SymKind::Module, ty: None, inferred: None,
                line: pos.line, col: pos.col, constant: false,
                params: Vec::new(), return_type: None, is_method: false,
                class_name: None, used: info.is_none(), imported: true,
                import_line: Some(pos.line), module: Some(module.to_string()), hoisted: false,
            };
            self.declare(scope, sym, pos, false);
            return;
        }
        if names.is_empty() {
            // importar modulo (namespace aberto): símbolo do módulo
            let sym = Sym {
                name: module.to_string(), kind: SymKind::Module, ty: None, inferred: None,
                line: pos.line, col: pos.col, constant: false,
                params: Vec::new(), return_type: None, is_method: false,
                class_name: None, used: info.is_none(), imported: true,
                import_line: Some(pos.line), module: Some(module.to_string()), hoisted: false,
            };
            self.declare(scope, sym, pos, false);
            return;
        }
        for n in names {
            if let Some(idx) = self.modules.get(module) {
                if !partial {
                    if let Some(exp) = idx.symbols.get(n) {
                        let mut sym = sym_from_model(exp);
                        sym.line = pos.line; sym.col = pos.col;
                        sym.imported = true;
                        sym.import_line = Some(pos.line);
                        self.declare(scope, sym, pos, false);
                        continue;
                    }
                    let npos = self.name_pos(pos, n);
                    let (_, ec) = self.word_range(&npos, n);
                    let cands: HashSet<String> = idx.symbols.keys().cloned().collect();
                    let fixes = self.suggestion_fixes(&npos, n, &cands);
                    self.report("NEB104", &npos, ec,
                        format!("'{}' não existe (ou é privado) no módulo '{}'", n, module), fixes);
                    let sym = Sym {
                        name: n.clone(), kind: SymKind::Import, ty: None, inferred: None,
                        line: pos.line, col: pos.col, constant: false,
                        params: Vec::new(), return_type: None, is_method: false,
                        class_name: None, used: true, imported: true,
                        import_line: Some(pos.line), module: Some(module.to_string()), hoisted: false,
                    };
                    self.declare(scope, sym, pos, false);
                    continue;
                }
            }
            let sym = Sym {
                name: n.clone(), kind: SymKind::Import, ty: None, inferred: None,
                line: pos.line, col: pos.col, constant: false,
                params: Vec::new(), return_type: None, is_method: false,
                class_name: None, used: info.is_none(), imported: true,
                import_line: Some(pos.line), module: Some(module.to_string()), hoisted: false,
            };
            self.declare(scope, sym, pos, false);
        }
    }

    fn visit_expr(&mut self, e: &Expr, scope: usize) {
        match e {
            Expr::Var(name, pos) => {
                match self.lookup(name, scope) {
                    Some((_, _)) => { self.mark_used(name); }
                    None => {
                        if BUILTINS.contains(&name.as_str()) { return; }
                        if let Some(ms) = self.method_scope(scope) {
                            if let Some(cn) = self.scopes[ms].class_name.clone() {
                                if let Some(ci) = self.classes.get(&cn).cloned() {
                                    if ci.has_attr(&self.classes, name)
                                        || ci.find_method(&self.classes, name).is_some()
                                        || !ci.fully_known(&self.classes) {
                                        return;
                                    }
                                }
                            }
                        }
                        let mut message = format!("'{}' não foi declarado", name);
                        let names = self.visible_names(scope);
                        if let Some(c) = close_matches(name, &names, 1, 0.7).first() {
                            message += &format!(". Você quis dizer '{}'?", c);
                        }
                        let fixes = self.suggestion_fixes(pos, name, &names);
                        let (_, ec) = self.word_range(&pos, name);
                        self.report("NEB101", pos, ec, message, fixes);
                    }
                }
            }
            Expr::Super(pos) => {
                match self.method_scope(scope) {
                    None => {
                        let (_, ec) = self.word_range(&pos, "super");
                        self.report("NEB401", pos, ec,
                            "'super' só pode ser usado dentro de métodos de classe".to_string(), Vec::new());
                    }
                    Some(ms) => {
                        if let Some(cn) = self.scopes[ms].class_name.clone() {
                            let has_parent = self.classes.get(&cn).map(|c| c.parent_tok.is_some()).unwrap_or(false);
                            if !has_parent {
                                let (_, ec) = self.word_range(&pos, "super");
                                self.report("NEB401", pos, ec,
                                    format!("a classe '{}' não possui superclasse (falta 'extende')", cn), Vec::new());
                            }
                        }
                    }
                }
            }
            Expr::Assign { name, value, pos } => {
                self.visit_expr(value, scope);
                self.visit_assign_name(name, pos, scope, true, None, None);
            }
            Expr::Unary { expr, .. } => self.visit_expr(expr, scope),
            Expr::Binary { left, right, .. } => { self.visit_expr(left, scope); self.visit_expr(right, scope); }
            Expr::Call { callee, args, pos } => {
                self.visit_expr(callee, scope);
                for a in args { self.visit_expr(a, scope); }
                self.check_call(callee, args, pos, scope);
            }
            Expr::List(items, _) => for it in items { self.visit_expr(it, scope); },
            Expr::Dict(pairs, _) => for (k, v) in pairs { self.visit_expr(k, scope); self.visit_expr(v, scope); }
            Expr::Index { target, index, .. } => { self.visit_expr(target, scope); self.visit_expr(index, scope); }
            Expr::Member { target, name, pos } => {
                self.visit_expr(target, scope);
                self.check_member(target, name, pos, scope);
            }
            Expr::Lambda { params, param_types, defaults, body, pos, .. } => {
                for d in defaults.iter().flatten() { self.visit_expr(d, scope); }
                let lscope = self.new_scope("function", Some(scope));
                for (i, p) in params.iter().enumerate() {
                    let ty = param_types.get(i).cloned().unwrap_or(None);
                    self.scopes[lscope].symbols.insert(p.clone(), Sym {
                        name: p.clone(), kind: SymKind::Parameter, ty, inferred: None,
                        line: pos.line, col: pos.col, constant: false,
                        params: Vec::new(), return_type: None, is_method: false,
                        class_name: None, used: false, imported: false,
                        import_line: None, module: None, hoisted: false,
                    });
                }
                match &**body {
                    Stmt::Block(stmts) => self.visit_list(stmts, lscope),
                    other => self.visit_stmt(other, lscope),
                }
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                self.visit_expr(cond, scope);
                self.visit_expr(then_b, scope);
                self.visit_expr(else_b, scope);
            }
            _ => {}
        }
    }

    fn check_member(&mut self, target: &Expr, name: &str, pos: &Pos, scope: usize) {
        if let Expr::Var(vname, _) = target {
            if let Some((_, base)) = self.lookup(vname, scope) {
                if base.kind == SymKind::Module {
                    self.mark_used(vname);
                    if let Some(modname) = &base.module {
                        if let Some(idx) = self.modules.get(modname) {
                            if !m_is_partial(idx) && !idx.symbols.contains_key(name) {
                                let cands: HashSet<String> = idx.symbols.keys().cloned().collect();
                                let fixes = self.suggestion_fixes(pos, name, &cands);
                                let (_, ec) = self.word_range(&pos, name);
                                self.report("NEB106", pos, ec,
                                    format!("o módulo '{}' não tem '{}' (ou ele é privado)", vname, name), fixes);
                            }
                        }
                    }
                    return;
                }
            }
            if vname == "esse" {
                if let Some(ms) = self.method_scope(scope) {
                    if let Some(cn) = self.scopes[ms].class_name.clone() {
                        if let Some(ci) = self.classes.get(&cn).cloned() {
                            if ci.fully_known(&self.classes)
                                && !ci.has_attr(&self.classes, name)
                                && ci.find_method(&self.classes, name).is_none() {
                                let mut members: HashSet<String> = HashSet::new();
                                for c in ci.chain(&self.classes) {
                                    members.extend(c.attrs.iter().cloned());
                                    members.extend(c.methods.keys().cloned());
                                }
                                let fixes = self.suggestion_fixes(pos, name, &members);
                                let (_, ec) = self.word_range(&pos, name);
                                self.report("NEB404", pos, ec,
                                    format!("'{}' não define o atributo ou método '{}'", cn, name), fixes);
                            }
                        }
                    }
                }
            }
        }
    }

    fn check_call(&mut self, callee: &Expr, args: &[Expr], pos: &Pos, scope: usize) {
        // super(...)
        if let Expr::Super(_) = callee {
            if let Some(ms) = self.method_scope(scope) {
                if let Some(cn) = self.scopes[ms].class_name.clone() {
                    let parent_name = self.classes.get(&cn).and_then(|c| c.parent.clone());
                    if let Some(pn) = parent_name {
                        let ctor = self.classes.get(&pn)
                            .and_then(|ci| ci.find_method(&self.classes, "principal").cloned())
                            .or_else(|| self.classes.get(&pn)
                                .and_then(|ci| ci.find_method(&self.classes, "construtor").cloned()));
                        let params: Vec<(String, bool, Option<String>)> = ctor.as_ref()
                            .map(|c| sem_esse_inicial(&c.params)).unwrap_or_default();
                        self.check_args("principal", &params, args, pos, scope, ctor.is_some());
                    }
                }
            }
            return;
        }
        // super.m(...) e instancia.m(...)
        if let Expr::Member { target, name, pos: mpos } = callee {
            if matches!(&**target, Expr::Super(_)) {
                if let Some(ms) = self.method_scope(scope) {
                    if let Some(cn) = self.scopes[ms].class_name.clone() {
                        if let Some(pn) = self.classes.get(&cn).and_then(|c| c.parent.clone()) {
                            if let Some(ci) = self.classes.get(&pn).cloned() {
                                if ci.fully_known(&self.classes)
                                    && ci.find_method(&self.classes, name).is_none()
                                    && !ci.has_attr(&self.classes, name) {
                                    let mut members: HashSet<String> = HashSet::new();
                                    for c in ci.chain(&self.classes) { members.extend(c.methods.keys().cloned()); }
                                    let fixes = self.suggestion_fixes(mpos, name, &members);
                                    let (_, ec) = self.word_range(mpos, name);
                                    self.report("NEB404", mpos, ec,
                                        format!("a superclasse '{}' não tem o método '{}'", pn, name), fixes);
                                }
                            }
                        }
                    }
                }
                return;
            }
            if let Expr::Var(vname, _) = &**target {
                if vname != "esse" {
                    if let Some(cn) = self.instance_class_of(vname, scope) {
                        if let Some(ci) = self.classes.get(&cn).cloned() {
                            if ci.fully_known(&self.classes)
                                && ci.find_method(&self.classes, name).is_none()
                                && !ci.has_attr(&self.classes, name) {
                                let mut members: HashSet<String> = HashSet::new();
                                for c in ci.chain(&self.classes) { members.extend(c.methods.keys().cloned()); }
                                let fixes = self.suggestion_fixes(mpos, name, &members);
                                let (_, ec) = self.word_range(mpos, name);
                                self.report("NEB404", mpos, ec,
                                    format!("'{}' não tem o método '{}'", cn, name), fixes);
                            }
                        }
                    }
                }
            }
        }
        let sym = self.callee_symbol(callee, scope);
        let Some(sym) = sym else { return };
        let bound = matches!(callee, Expr::Member { .. });
        let cname = match callee {
            Expr::Var(n, _) => n.clone(),
            Expr::Member { name, .. } => name.clone(),
            _ => sym.name.clone(),
        };
        if sym.kind == SymKind::Function {
            // Método chamado via alvo (instância/classe/esse): o receptor
            // só sai da lista se o 1º parâmetro for o `esse` EXPLÍCITO.
            // Método sem `esse` na declaração já registra só os parâmetros
            // reais (esse é injetado pelo bind, não vem do chamador) —
            // descartar o 1º nesses casos gerava NEB303 falso (ex.: todo
            // o parser.neb do nebforge, que usa esse.estilo sem declarar).
            let params: Vec<(String, bool, Option<String>)> = if bound && sym.is_method {
                sem_esse_inicial(&sym.params)
            } else {
                sym.params.clone()
            };
            let cpos = expr_pos_of(callee);
            self.check_args(&cname, &params, args, &cpos, scope, true);
        } else if sym.kind == SymKind::Class {
            if let Some(cn) = self.classes.get(&sym.name).cloned() {
                if cn.fully_known(&self.classes) {
                    let ctor = cn.find_method(&self.classes, "construtor")
                        .or_else(|| cn.find_method(&self.classes, "principal"));
                    match ctor {
                        Some(c) => {
                            let params: Vec<(String, bool, Option<String>)> = sem_esse_inicial(&c.params);
                            let cpos2 = expr_pos_of(callee);
                            self.check_args(&cname, &params, args, &cpos2, scope, true);
                        }
                        None => {
                            let cpos3 = expr_pos_of(callee);
                            self.check_args(&cname, &[], args, &cpos3, scope, true)
                        }
                    }
                }
            }
        }
    }

    fn check_args(&mut self, name: &str, params: &[(String, bool, Option<String>)], args: &[Expr], pos: &Pos, scope: usize, known: bool) {
        if !known { return; }
        let given = args.len();
        // Variadic (`...nome`): sem teto; obrigatórios são os de antes dele;
        // tipos: os primeiros contra seus parâmetros, o resto contra o elemento.
        if let Some(k) = params.iter().position(|p| p.2.as_deref().map_or(false, |t| t.starts_with("..."))) {
            let required = params[..k].iter().filter(|p| !p.1).count();
            if given < required {
                let (_, ec) = self.word_range(&pos, name);
                self.report("NEB303", pos, ec,
                    format!("'{}' espera {} ou mais argumento(s), mas recebeu {}", name, required, given), Vec::new());
                return;
            }
            let elem_ty: Option<String> = params[k].2.as_deref().and_then(|t| t.strip_prefix("...")).map(|s| s.to_string());
            for (idx, arg) in args.iter().enumerate() {
                let (pname, pty) = if idx < k {
                    (params[idx].0.clone(), params[idx].2.clone())
                } else {
                    (params[k].0.clone(), elem_ty.clone())
                };
                if let Some(pty) = &pty {
                    let actual = self.infer(arg, scope);
                    if actual.is_some() && !self.compatible(&actual, &Some(pty.clone()), scope) {
                        let apos = expr_pos_of(arg);
                        let (_, ec) = self.word_range(&apos, "x");
                        self.report("NEB304", &apos, ec,
                            format!("o argumento '{}' de '{}' espera '{}', mas recebeu '{}'", pname, name, pty, actual.clone().unwrap()), Vec::new());
                    }
                }
            }
            return;
        }
        let required = params.iter().filter(|p| !p.1).count();
        if given < required || given > params.len() {
            let expected = if required == params.len() { format!("{}", required) } else { format!("{} a {}", required, params.len()) };
            let (_, ec) = self.word_range(&pos, name);
            self.report("NEB303", pos, ec,
                format!("'{}' espera {} argumento(s), mas recebeu {}", name, expected, given), Vec::new());
            return;
        }
        for (param, arg) in params.iter().zip(args.iter()) {
            if param.2.is_none() { continue; }
            let actual = self.infer(arg, scope);
            if actual.is_some() && !self.compatible(&actual, &param.2, scope) {
                let apos = expr_pos_of(arg);
                let (_, ec) = self.word_range(&apos, "x");
                self.report("NEB304", &apos, ec,
                    format!("o argumento '{}' de '{}' espera '{}', mas recebeu '{}'", param.0, name, param.2.clone().unwrap(), actual.clone().unwrap()), Vec::new());
            }
        }
    }
}

fn m_is_partial(idx: &ModuleIndex) -> bool {
    // ModuleIndex não carrega flag partial: módulos com parse errors
    // produzem índice vazio aqui; tratamos como parcial se vazio.
    idx.symbols.is_empty()
}

trait ClonedIndex { fn cloned_index(&self) -> Option<ModuleIndex>; }
impl ClonedIndex for Option<&ModuleIndex> {
    fn cloned_index(&self) -> Option<ModuleIndex> {
        self.map(|m| ModuleIndex { path: m.path.clone(), symbols: m.symbols.clone() })
    }
}

/// Parâmetros de método/construtor para checagem de chamada: remove o
/// `esse` apenas quando declarado explicitamente como 1º parâmetro.
/// Método sem `esse` na fonte registra só os parâmetros reais (o runtime
/// injeta `esse` via bind) — descartar o 1º ali gerava NEB303 falso em
/// chamadas `esse.metodo(args)` (ex.: todo o nebforge/parser.neb).
fn sem_esse_inicial(params: &[(String, bool, Option<String>)]) -> Vec<(String, bool, Option<String>)> {
    if params.first().map(|p| p.0 == "esse").unwrap_or(false) {
        params[1..].to_vec()
    } else {
        params.to_vec()
    }
}

fn sym_from_model(s: &crate::model::Symbol) -> Sym {
    Sym {
        name: s.name.clone(),
        kind: match s.kind {
            crate::model::SymbolKind::Function => SymKind::Function,
            crate::model::SymbolKind::Method => SymKind::Function,
            crate::model::SymbolKind::Class => SymKind::Class,
            crate::model::SymbolKind::ModuleScope => SymKind::Module,
            crate::model::SymbolKind::Import => SymKind::Import,
            _ => SymKind::Variable,
        },
        ty: s.ty.clone(), inferred: s.annotation.clone(),
        line: s.line, col: s.col, constant: s.kind == crate::model::SymbolKind::Constant,
        params: s.params.iter().enumerate().map(|(i, p)| {
            (p.clone(), s.has_defaults.get(i).copied().unwrap_or(false), s.param_types.get(i).cloned().unwrap_or(None))
        }).collect(),
        return_type: s.return_type.clone(),
        is_method: s.kind == crate::model::SymbolKind::Method,
        class_name: s.owner_class.clone(),
        used: true, imported: true,
        import_line: None, module: None, hoisted: false,
    }
}

fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in s.chars() {
        match ch {
            '[' | '(' => { depth += 1; cur.push(ch); }
            ']' | ')' => { depth -= 1; cur.push(ch); }
            ',' if depth == 0 => { out.push(cur.clone()); cur.clear(); }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn type_args(ann: &str) -> Vec<Option<String>> {
    let Some(start) = ann.find('[') else { return Vec::new() };
    let Some(end) = ann.rfind(']') else { return Vec::new() };
    if end <= start + 1 { return Vec::new(); }
    split_top(&ann[start + 1..end]).iter().map(|s| {
        let t = s.trim();
        if t.is_empty() { None } else { Some(t.to_string()) }
    }).collect()
}

pub fn stmt_pos(st: &Stmt) -> Pos {
    match st {
        Stmt::Expr(e) => expr_pos_of(e),
        Stmt::Decl { pos, .. } | Stmt::Assign { pos, .. } | Stmt::MemberAssign { pos, .. }
        | Stmt::IndexAssign { pos, .. } | Stmt::If { pos, .. } | Stmt::While { pos, .. }
        | Stmt::FuncDef { pos, .. } | Stmt::ClassDef { pos, .. } | Stmt::ForEach { pos, .. }
        | Stmt::ForRange { pos, .. } | Stmt::Import { pos, .. } | Stmt::Conferir { pos, .. }
        | Stmt::EnumDecl { pos, .. } | Stmt::Raise { pos, .. } | Stmt::TryCatch { pos, .. }
        | Stmt::Switch { pos, .. } | Stmt::Error { pos, .. } => *pos,
        Stmt::Return(_, p) | Stmt::Break(p) | Stmt::Continue(p) => *p,
        Stmt::Block(stmts) => stmts.first().map(stmt_pos).unwrap_or(Pos::new(1, 1)),
    }
}

pub fn expr_pos_of(e: &Expr) -> Pos {
    match e {
        Expr::Int(_, p) | Expr::Float(_, p) | Expr::Str(_, p) | Expr::Bool(_, p)
        | Expr::Nulo(p) | Expr::Var(_, p) | Expr::Super(p) => *p,
        Expr::Unary { pos, .. } | Expr::Binary { pos, .. } | Expr::Assign { pos, .. }
        | Expr::Call { pos, .. } | Expr::Index { pos, .. } | Expr::Member { pos, .. }
        | Expr::Lambda { pos, .. } | Expr::IfExpr { pos, .. } | Expr::Error { pos, .. } => *pos,
        Expr::List(_, p) | Expr::Dict(_, p) => *p,
    }
}

fn terminates_stmt(st: &Stmt) -> bool {
    match st {
        Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Raise { .. } => true,
        Stmt::If { then_body, else_body, .. } => {
            !else_body.is_empty() && list_terminates(then_body) && list_terminates(else_body)
        }
        Stmt::Block(stmts) => list_terminates(stmts),
        _ => false,
    }
}

fn list_terminates(stmts: &[Stmt]) -> bool {
    stmts.iter().any(terminates_stmt)
}

fn collect_assign_names(stmts: &[Stmt], out: &mut Vec<(String, Pos)>) {
    for st in stmts {
        match st {
            Stmt::Assign { name, pos, .. } => out.push((name.clone(), *pos)),
            Stmt::If { then_body, else_body, .. } => {
                collect_assign_names(then_body, out);
                collect_assign_names(else_body, out);
            }
            Stmt::While { body, .. } | Stmt::ForEach { body, .. } | Stmt::ForRange { body, .. } => {
                collect_assign_names(body, out)
            }
            Stmt::Block(s) => collect_assign_names(s, out),
            Stmt::TryCatch { try_body, catch_body, .. } => {
                collect_assign_names(try_body, out);
                collect_assign_names(catch_body, out);
            }
            Stmt::Switch { cases, default, .. } => {
                for (_, b) in cases { collect_assign_names(b, out); }
                if let Some(b) = default { collect_assign_names(b, out); }
            }
            _ => {}
        }
    }
}

/// Ponto de entrada: roda o linter sobre stmts já parseados.
/// `parse_errors` (NEB001) devem ser incluídos pelo chamador.
pub fn lint_program(
    file: &str,
    source: &str,
    stmts: &[Stmt],
    config: &LintConfig,
    modules: HashMap<String, ModuleIndex>,
    overlay: &Overlay,
) -> Vec<Diagnostic> {
    let _ = overlay;
    let mut linter = Linter::new(file, source, config, modules);
    linter.lint_stmts(stmts);
    linter.diagnostics
}
