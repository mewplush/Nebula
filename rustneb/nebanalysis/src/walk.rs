use std::collections::HashMap;
use nebrt::ast::{Expr, Stmt};
use nebrt::error::Pos;
use crate::model::{ClassInfo, OutlineEntry, RefSite, Scope, ScopeKind, Symbol, SymbolKind};

/// Texto-fonte de um valor-padrão de parâmetro (literais, nomes, membros).
fn expr_default_text(e: &Expr) -> String {
    match e {
        Expr::Int(n, _) => n.to_string(),
        Expr::Float(n, _) => format!("{}", n),
        Expr::Str(s, _) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Expr::Bool(b, _) => if *b { "verdadeiro".to_string() } else { "falso".to_string() },
        Expr::Nulo(_) => "nulo".to_string(),
        Expr::Var(n, _) => n.clone(),
        Expr::Member { target, name, .. } => format!("{}.{}", expr_default_text(target), name),
        Expr::List(items, _) => format!("[{}]", items.iter().map(|i| expr_default_text(i)).collect::<Vec<_>>().join(", ")),
        Expr::Dict(pairs, _) => format!("{{{}}}", pairs.iter().map(|(k, v)| format!("{}: {}", expr_default_text(k), expr_default_text(v))).collect::<Vec<_>>().join(", ")),
        Expr::Unary { op, expr, .. } => match op {
            nebrt::ast::UnOp::Neg => format!("-{}", expr_default_text(expr)),
            _ => "…".to_string(),
        },
        _ => "…".to_string(),
    }
}

pub struct Builder {
    pub file: String,
    pub source: String,
    pub source_lines: Vec<String>,
    pub scopes: Vec<Scope>,
    pub outline: Vec<OutlineEntry>,
    pub definitions: Vec<Symbol>,
    pub references: HashMap<String, Vec<RefSite>>,
    /// Classes por nome (para métodos/campos).
    pub classes: HashMap<String, ClassInfo>,
    cur_class: Option<String>,
}

impl Builder {
    pub fn new(file: &str, source: &str) -> Self {
        Builder {
            file: file.to_string(),
            source: source.to_string(),
            source_lines: source.lines().map(|l| l.to_string()).collect(),
            scopes: Vec::new(),
            outline: Vec::new(),
            definitions: Vec::new(),
            references: HashMap::new(),
            classes: HashMap::new(),
            cur_class: None,
        }
    }

    pub fn build(&mut self, stmts: &[Stmt]) -> Vec<Scope> {
        let end_line = self.source.lines().count().max(1);
        self.scopes.push(Scope {
            id: 0, kind: ScopeKind::Module,
            start_line: 1, end_line, start_col: 1, end_col: usize::MAX,
            name: self.file.clone(), parent: None, symbols: Vec::new(),
        });
        self.stmts(stmts, 0, 0);
        // métodos/campos já coletados em classes; anexar ao símbolo da classe
        for sym in self.definitions.iter_mut() {
            if sym.kind == SymbolKind::Class {
                if let Some(ci) = self.classes.get(&sym.name) { sym.class_info = Some(ci.clone()); }
            }
        }
        std::mem::take(&mut self.scopes)
    }

    fn find_name_col(&self, line: usize, name: &str, from_col: usize) -> usize {
        if line == 0 || line > self.source_lines.len() { return from_col; }
        let text = &self.source_lines[line - 1];
        let chars: Vec<char> = text.chars().collect();
        let w: Vec<char> = name.chars().collect();
        if w.is_empty() || chars.len() < w.len() { return from_col; }
        let start0 = from_col.saturating_sub(1);
        let mut i = start0;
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

    fn name_pos_of(&self, pos: Pos, name: &str) -> Pos {
        Pos::new(pos.line, self.find_name_col(pos.line, name, pos.col))
    }

    fn new_scope(&mut self, kind: ScopeKind, name: &str, start: Pos, parent: usize) -> usize {
        let id = self.scopes.len();
        self.scopes.push(Scope {
            id, kind,
            start_line: start.line, end_line: usize::MAX,
            start_col: start.col, end_col: usize::MAX,
            name: name.to_string(), parent: Some(parent), symbols: Vec::new(),
        });
        id
    }

    fn close_scope(&mut self, id: usize, end_line: usize, end_col: usize) {
        if let Some(sc) = self.scopes.get_mut(id) {
            if sc.end_line == usize::MAX { sc.end_line = end_line; }
            if sc.end_col == usize::MAX { sc.end_col = end_col; }
        }
    }

    fn add_symbol(&mut self, scope_id: usize, sym: Symbol) {
        if let Some(sc) = self.scopes.get_mut(scope_id) { sc.symbols.push(sym.clone()); }
        self.definitions.push(sym);
    }

    fn add_ref(&mut self, name: &str, pos: Pos) {
        self.references.entry(name.to_string()).or_default().push(RefSite { line: pos.line, col: pos.col, name: name.to_string() });
    }

    /// Procura um símbolo na cadeia de escopos (interno → módulo).
    fn lookup_chain(&self, name: &str, scope_id: usize) -> Option<Symbol> {
        let mut cur = Some(scope_id);
        while let Some(id) = cur {
            let sc = self.scopes.get(id)?;
            if let Some(s) = sc.symbols.iter().find(|s| s.name == name) {
                return Some(s.clone());
            }
            cur = sc.parent;
        }
        None
    }

    /// Tipo inferido de uma inicialização: literal, chamada de classe
    /// (local ou importada — `x = Pessoa(...)` / `x = banco.Pessoa(...)`)
    /// ou retorno anotado de função conhecida.
    fn infer_value_type(&self, value: &Expr, scope_id: usize) -> Option<String> {
        if let Some(t) = crate::types::type_name_of_literal(value) {
            return Some(t);
        }
        if let Expr::Call { callee, .. } = value {
            match &**callee {
                Expr::Var(cname, _) => {
                    if self.classes.contains_key(cname) {
                        return Some(cname.clone());
                    }
                    if let Some(s) = self.lookup_chain(cname, scope_id) {
                        match s.kind {
                            SymbolKind::Import | SymbolKind::Class => return Some(cname.clone()),
                            SymbolKind::Function | SymbolKind::Method => return s.return_type.clone(),
                            _ => {}
                        }
                    }
                }
                Expr::Member { target, name, .. } => {
                    if let Expr::Var(mname, _) = &**target {
                        if let Some(s) = self.lookup_chain(mname, scope_id) {
                            if s.ty.as_deref().map(|t| t.starts_with("modulo ")).unwrap_or(false) {
                                return Some(name.clone());
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Expr::Var(n, _) = value {
            return self.lookup_chain(n, scope_id).and_then(|s| s.ty.clone().or(s.annotation));
        }
        if let Expr::Index { target, index, .. } = value {
            // `temp[k]` do desempacotamento e `lista[T][i]`: tipo do elemento
            let tt = match &**target {
                Expr::Var(n, _) => self.lookup_chain(n, scope_id).and_then(|s| s.ty.clone().or(s.annotation)),
                other => self.infer_value_type(other, scope_id),
            }?;
            let k = match &**index { Expr::Int(n, _) => Some(*n), _ => None };
            return elemento_de_indice(&tt, k);
        }
        None
    }

    /// Docstring por comentário: bloco contíguo de linhas `#` logo acima
    /// da linha da definição (1-based). Sem mudança de linguagem — o
    /// parser ignora comentários; quem lê é esta análise.
    fn doc_acima(&self, linha_def: usize) -> Option<String> {
        let mut partes: Vec<String> = Vec::new();
        let mut idx = linha_def as i64 - 2;
        while idx >= 0 {
            let raw = self.source_lines.get(idx as usize)?;
            let t = raw.trim_start();
            if !t.starts_with('#') { break; }
            partes.push(t[1..].trim_start().to_string());
            idx -= 1;
        }
        if partes.is_empty() { return None; }
        partes.reverse();
        let texto = partes.join("\n").trim().to_string();
        if texto.is_empty() { None } else { Some(texto) }
    }

    fn outline(&mut self, name: &str, kind: SymbolKind, pos: Pos, depth: usize) {
        self.outline.push(OutlineEntry { name: name.to_string(), kind, line: pos.line, col: pos.col, depth });
    }

    fn stmts(&mut self, stmts: &[Stmt], scope_id: usize, depth: usize) {
        for st in stmts { self.stmt(st, scope_id, depth); }
    }

    fn stmt(&mut self, st: &Stmt, scope_id: usize, depth: usize) {
        match st {
            Stmt::Decl { name, ty, value, pos, constant } => {
                self.expr(value, scope_id);
                let kind = if *constant { SymbolKind::Constant } else { SymbolKind::Variable };
                let inferred = self.infer_value_type(value, scope_id);
                let npos = self.name_pos_of(*pos, name);
                self.add_symbol(scope_id, Symbol {
                    name: name.clone(), kind: kind.clone(),
                    ty: ty.clone().or(inferred),
                    annotation: ty.clone(),
                    params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: self.doc_acima(npos.line), param_defaults: Vec::new(),
                    return_type: None, owner_class: self.cur_class.clone(), class_info: None,
                    line: npos.line, col: npos.col, scope_id,
                });
                // Só `declarar` DIRETO no corpo da classe é atributo.
                // Dentro de método, `declarar` é local — coletar ali vazava
                // variáveis locais (s, i, j, tmp...) como campos da classe.
                if self.scopes[scope_id].kind == ScopeKind::Class {
                    if let Some(cn) = self.cur_class.clone() {
                        let t_attr = ty.clone().or_else(|| self.infer_value_type(value, scope_id));
                        if let Some(ci) = self.classes.get_mut(&cn) {
                            if !ci.attributes.contains(name) { ci.attributes.push(name.clone()); }
                            if let Some(t) = t_attr { ci.attr_types.insert(name.clone(), t); }
                        }
                    }
                }
                self.outline(name, kind, npos, depth);
            }
            Stmt::FuncDef { name, params, param_types, return_type, defaults, body, pos, .. } => {
                let is_method = self.cur_class.is_some();
                let kind = if is_method { SymbolKind::Method } else { SymbolKind::Function };
                let npos = self.name_pos_of(*pos, name);
                // Inferência simples de retorno (p/ hover/completion de
                // cadeias): corpo de um `retornar` com chamada de classe
                // (`=> Instante(...)`) infere a classe retornada.
                let inferred_return = return_type.clone().or_else(|| {
                    if body.len() == 1 {
                        if let Stmt::Return(Some(e), _) = &body[0] {
                            if let Expr::Call { callee, .. } = e {
                                if let Expr::Var(cn, _) = &**callee {
                                    if self.classes.contains_key(cn) {
                                        return Some(cn.clone());
                                    }
                                    if let Some(s) = self.lookup_chain(cn, scope_id) {
                                        if matches!(s.kind, SymbolKind::Import | SymbolKind::Class) {
                                            return Some(cn.clone());
                                        }
                                    }
                                }
                            }
                        }
                    }
                    None
                });
                let sym = Symbol {
                    name: name.clone(), kind: kind.clone(), ty: None, annotation: None,
                    params: params.clone(),
                    has_defaults: defaults.iter().map(|d| d.is_some()).collect(),
                    param_types: param_types.clone(),
                    param_defaults: defaults.iter().map(|d| d.as_ref().map(|e| expr_default_text(e))).collect(),
                    doc: self.doc_acima(npos.line),
                    return_type: inferred_return,
                    owner_class: self.cur_class.clone(), class_info: None,
                    line: npos.line, col: npos.col, scope_id,
                };
                self.add_symbol(scope_id, sym.clone());
                self.outline(name, kind, npos, depth);
                if is_method {
                    if let Some(cn) = self.cur_class.clone() {
                        if let Some(ci) = self.classes.get_mut(&cn) { ci.methods.insert(name.clone(), sym); }
                    }
                }
                let fscope = self.new_scope(ScopeKind::Function, name, *pos, scope_id);
                let param_cols: Vec<usize> = params.iter().map(|p| self.find_name_col(pos.line, p, pos.col)).collect();
                for (i, p) in params.iter().enumerate() {
                    let pty = param_types.get(i).cloned().unwrap_or(None);
                    // Variadic (`...files: Caminho`): o tipo efetivo do
                    // parâmetro é lista[elemento] (para `files.` completar
                    // membros de lista); a anotação guarda o "..." original.
                    let ty_efetivo = pty.as_ref()
                        .and_then(|t| t.strip_prefix("..."))
                        .map(|elem| if elem == "qualquer" { "lista".to_string() } else { format!("lista[{}]", elem) })
                        .or_else(|| pty.clone());
                    self.scopes[fscope].symbols.push(Symbol {
                        name: p.clone(), kind: SymbolKind::Parameter, ty: ty_efetivo, annotation: pty,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                        return_type: None, owner_class: None, class_info: None,
                        line: pos.line, col: param_cols[i], scope_id: fscope,
                    });
                }
                // `esse` implícito: método sem o parâmetro explícito ainda
                // assim o tem no runtime (bind injeta `esse`).
                if is_method && params.first().map(|s| s.as_str()) != Some("esse") {
                    if let Some(cn) = self.cur_class.clone() {
                        self.scopes[fscope].symbols.push(Symbol {
                            name: "esse".to_string(), kind: SymbolKind::Parameter, ty: Some(cn), annotation: None,
                            params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                            return_type: None, owner_class: None, class_info: None,
                            line: pos.line, col: pos.col, scope_id: fscope,
                        });
                    }
                }
                self.stmts(body, fscope, depth + 1);
                let end_line = body.last().map(|s| stmt_end_line(s)).unwrap_or(pos.line);
                self.close_scope(fscope, end_line, usize::MAX);
            }
            Stmt::ClassDef { name, parent, methods, pos } => {
                let mut ci = ClassInfo { name: name.clone(), parent: parent.clone(), methods: HashMap::new(), attributes: Vec::new(), attr_types: HashMap::new() };
                self.classes.insert(name.clone(), ci.clone());
                let npos = self.name_pos_of(*pos, name);
                self.add_symbol(scope_id, Symbol {
                    name: name.clone(), kind: SymbolKind::Class, ty: None, annotation: None,
                    params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: self.doc_acima(npos.line), param_defaults: Vec::new(),
                    return_type: None, owner_class: None, class_info: Some(ci),
                    line: npos.line, col: npos.col, scope_id,
                });
                self.outline(name, SymbolKind::Class, npos, depth);
                let saved = self.cur_class.take();
                self.cur_class = Some(name.clone());
                let cscope = self.new_scope(ScopeKind::Class, name, *pos, scope_id);
                for m in methods { self.stmt(m, cscope, depth + 1); }
                let end_line = methods.last().map(|s| stmt_end_line(s)).unwrap_or(pos.line);
                self.close_scope(cscope, end_line, usize::MAX);
                self.cur_class = saved;
            }
            Stmt::EnumDecl { name, variants: _, pos } => {
                let npos = self.name_pos_of(*pos, name);
                self.add_symbol(scope_id, Symbol {
                    name: name.clone(), kind: SymbolKind::Enum, ty: None, annotation: None,
                    params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: self.doc_acima(npos.line), param_defaults: Vec::new(),
                    return_type: None, owner_class: None, class_info: None,
                    line: npos.line, col: npos.col, scope_id,
                });
                self.outline(name, SymbolKind::Enum, npos, depth);
            }
            Stmt::Import { names, module, alias, pos } => {
                // `importar modulo` (bare): o próprio módulo é o símbolo
                // namespace — sem ele, `modulo.` não resolvia no completion.
                if names.is_empty() && alias.is_none() {
                    self.add_symbol(scope_id, Symbol {
                        name: module.clone(), kind: SymbolKind::Import, ty: Some(format!("modulo {}", module)), annotation: None,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                        return_type: None, owner_class: None, class_info: None,
                        line: pos.line, col: pos.col, scope_id,
                    });
                }
                if let Some(a) = alias {
                    self.add_symbol(scope_id, Symbol {
                        name: a.clone(), kind: SymbolKind::Import, ty: Some(format!("modulo {}", module)), annotation: None,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                        return_type: None, owner_class: None, class_info: None,
                        line: pos.line, col: pos.col, scope_id,
                    });
                }
                for n in names {
                    self.add_symbol(scope_id, Symbol {
                        name: n.clone(), kind: SymbolKind::Import, ty: None, annotation: None,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                        return_type: None, owner_class: None, class_info: None,
                        line: pos.line, col: pos.col, scope_id,
                    });
                }
            }
            Stmt::Expr(e) => self.expr(e, scope_id),
            Stmt::Assign { name, value, pos } => {
                self.expr(value, scope_id);
                self.add_ref(name, *pos);
                // Atribuição sem `declarar` também cria a variável no escopo
                // atual (mesma regra do runtime); sem símbolo, hover e
                // completion não enxergam `ana = Pessoa(...)`.
                if self.lookup_chain(name, scope_id).is_none() {
                    let ty = self.infer_value_type(value, scope_id);
                    let npos = self.name_pos_of(*pos, name);
                    self.add_symbol(scope_id, Symbol {
                        name: name.clone(), kind: SymbolKind::Variable,
                        ty, annotation: None,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: self.doc_acima(npos.line), param_defaults: Vec::new(),
                        return_type: None, owner_class: self.cur_class.clone(), class_info: None,
                        line: npos.line, col: npos.col, scope_id,
                    });
                }
            }
            Stmt::MemberAssign { target, name, value, .. } => {
                self.expr(target, scope_id);
                self.expr(value, scope_id);
                if let Expr::Var(vname, _) = target {
                    if vname == "esse" {
                        if let Some(cn) = self.cur_class.clone() {
                            // Tipo do campo pela atribuição (ex.: construtor
                            // `esse.__loads = Pilha()`) — é o que faz
                            // `esse.__loads.` completar os membros de Pilha.
                            let t_attr = self.infer_value_type(value, scope_id);
                            if let Some(ci) = self.classes.get_mut(&cn) {
                                if !ci.attributes.contains(name) { ci.attributes.push(name.clone()); }
                                // Não rebaixar tipo preciso (anotado, com
                                // elemento) para genérico inferido da atribuição
                                // (`esse.__rd: lista[Caminho]?` + `= []`).
                                if let Some(t) = t_attr {
                                    let atual_preciso = ci.attr_types.get(name).map_or(false, |a| a.contains('['));
                                    if !atual_preciso || t.contains('[') {
                                        ci.attr_types.insert(name.clone(), t);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Stmt::IndexAssign { target, index, value, .. } => { self.expr(target, scope_id); self.expr(index, scope_id); self.expr(value, scope_id); }
            Stmt::If { cond, then_body, else_body, .. } => {
                self.expr(cond, scope_id);
                self.stmts(then_body, scope_id, depth);
                self.stmts(else_body, scope_id, depth);
            }
            Stmt::While { cond, body, .. } => { self.expr(cond, scope_id); self.stmts(body, scope_id, depth); }
            Stmt::Return(Some(e), _) => self.expr(e, scope_id),
            Stmt::Return(None, _) => {}
            Stmt::Block(stmts) => self.stmts(stmts, scope_id, depth),
            Stmt::ForEach { var, iter, body, pos, .. } => {
                self.expr(iter, scope_id);
                // Variável do laço é declarada implicitamente: símbolo para
                // hover/completion dentro do corpo. Tipo do ELEMENTO quando
                // dá para saber (`lista[Process]` -> Process, texto -> texto):
                // sem isto, `prc.` no corpo não resolvia membro nenhum.
                let iter_ty: Option<String> = match iter {
                    Expr::Var(name, _) => self.lookup_chain(name, scope_id)
                        .and_then(|s| s.ty.clone().or(s.annotation)),
                    // `para cada x em esse.campo`: tipo do campo pela classe atual
                    Expr::Member { target, name: campo, .. } if matches!(&**target, Expr::Var(v, _) if v == "esse") => {
                        self.cur_class.as_ref()
                            .and_then(|cn| self.classes.get(cn))
                            .and_then(|ci| ci.attr_types.get(campo).cloned())
                    }
                    _ => self.infer_value_type(iter, scope_id),
                };
                let elem_ty = iter_ty.as_deref().and_then(|t| {
                    let t = t.trim().strip_suffix('?').unwrap_or(t.trim());
                    if let Some(rest) = t.strip_prefix("lista[") {
                        rest.strip_suffix(']').map(|inner| inner.trim().to_string())
                    } else if t == "texto" {
                        Some("texto".to_string())
                    } else if t == "dicionário" {
                        None // iteração entrega chaves; tipo da chave é desconhecido
                    } else {
                        None
                    }
                });
                let npos = self.name_pos_of(*pos, var);
                self.add_symbol(scope_id, Symbol {
                    name: var.clone(), kind: SymbolKind::Variable,
                    ty: elem_ty, annotation: None,
                    params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                    return_type: None, owner_class: self.cur_class.clone(), class_info: None,
                    line: npos.line, col: npos.col, scope_id,
                });
                self.stmts(body, scope_id, depth);
            }
            Stmt::ForRange { var, start, end, step, body, pos, .. } => {
                self.expr(start, scope_id); self.expr(end, scope_id);
                if let Some(s) = step { self.expr(s, scope_id); }
                let npos = self.name_pos_of(*pos, var);
                self.add_symbol(scope_id, Symbol {
                    name: var.clone(), kind: SymbolKind::Variable,
                    ty: Some("inteiro".to_string()), annotation: None,
                    params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                    return_type: None, owner_class: self.cur_class.clone(), class_info: None,
                    line: npos.line, col: npos.col, scope_id,
                });
                self.stmts(body, scope_id, depth);
            }
            Stmt::Conferir { cond, msg, name, .. } => {
                self.expr(cond, scope_id);
                if let Some(m) = msg { self.expr(m, scope_id); }
                if let Some(n) = name { self.expr(n, scope_id); }
            }
            Stmt::Raise { name, details, .. } => { self.expr(name, scope_id); self.expr(details, scope_id); }
            Stmt::TryCatch { try_body, catch_body, .. } => {
                self.stmts(try_body, scope_id, depth);
                self.stmts(catch_body, scope_id, depth);
            }
            Stmt::Switch { expr, cases, default, .. } => {
                self.expr(expr, scope_id);
                for (cv, body) in cases { self.expr(cv, scope_id); self.stmts(body, scope_id, depth); }
                if let Some(body) = default { self.stmts(body, scope_id, depth); }
            }
            Stmt::Break(_) | Stmt::Continue(_) | Stmt::Error { .. } => {}
        }
    }

    fn expr(&mut self, e: &Expr, scope_id: usize) {
        match e {
            Expr::Var(name, pos) => self.add_ref(name, *pos),
            Expr::Assign { name, value, pos } => { self.expr(value, scope_id); self.add_ref(name, *pos); }
            Expr::Unary { expr, .. } => self.expr(expr, scope_id),
            Expr::Binary { left, right, .. } => { self.expr(left, scope_id); self.expr(right, scope_id); }
            Expr::Call { callee, args, .. } => {
                self.expr(callee, scope_id);
                for a in args { self.expr(a, scope_id); }
            }
            Expr::List(items, _) => for it in items { self.expr(it, scope_id); },
            Expr::Dict(pairs, _) => for (k, v) in pairs { self.expr(k, scope_id); self.expr(v, scope_id); },
            Expr::Index { target, index, .. } => { self.expr(target, scope_id); self.expr(index, scope_id); }
            Expr::Member { target, .. } => self.expr(target, scope_id),
            Expr::Lambda { params, param_types, body, pos, .. } => {
                let lscope = self.new_scope(ScopeKind::Function, "<lambda>", *pos, scope_id);
                for (i, p) in params.iter().enumerate() {
                    let pty = param_types.get(i).cloned().unwrap_or(None);
                    self.scopes[lscope].symbols.push(Symbol {
                        name: p.clone(), kind: SymbolKind::Parameter, ty: pty.clone(), annotation: pty,
                        params: Vec::new(), has_defaults: Vec::new(), param_types: Vec::new(), doc: None, param_defaults: Vec::new(),
                        return_type: None, owner_class: None, class_info: None,
                        line: pos.line, col: pos.col, scope_id: lscope,
                    });
                }
                match &**body {
                    Stmt::Block(stmts) => self.stmts(stmts, lscope, 1),
                    other => self.stmt(other, lscope, 1),
                }
                self.close_scope(lscope, pos.line, usize::MAX);
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                self.expr(cond, scope_id); self.expr(then_b, scope_id); self.expr(else_b, scope_id);
            }
            _ => {}
        }
    }
}

/// Tipo do elemento `k` de `lista[T]`/`tupla[A, B]`/`texto` (aceita `?`
/// final): lista ignora o índice; tupla usa a posição; texto é texto.
fn elemento_de_indice(tipo: &str, k: Option<i64>) -> Option<String> {
    let t = tipo.trim();
    let t = t.strip_suffix('?').unwrap_or(t);
    if t == "texto" { return Some("texto".to_string()); }
    let eh_lista = t.starts_with("lista[");
    let inner = if eh_lista {
        t.strip_prefix("lista[")?
    } else if t.starts_with("tupla[") {
        t.strip_prefix("tupla[")?
    } else {
        return None;
    };
    let inner = inner.strip_suffix(']')?;
    let mut partes: Vec<String> = Vec::new();
    let mut depth = 0i32;
    let mut atual = String::new();
    for ch in inner.chars() {
        match ch {
            '[' => { depth += 1; atual.push(ch); }
            ']' => { depth -= 1; atual.push(ch); }
            ',' if depth == 0 => { partes.push(atual.trim().to_string()); atual = String::new(); }
            _ => atual.push(ch),
        }
    }
    if !atual.trim().is_empty() { partes.push(atual.trim().to_string()); }
    if eh_lista {
        partes.first().cloned()
    } else {
        let i = k?;
        if i < 0 { None } else { partes.get(i as usize).cloned() }
    }
}

fn stmt_end_line(st: &Stmt) -> usize {
    // Última linha OCUPADA pelo comando: compostos usam o fim recursivo do
    // corpo (antes era pos.line = início, e o escopo da função "terminava"
    // na linha do `para cada`/`se`, expulsando o cursor do corpo).
    fn corpo_end(stmts: &[Stmt], fallback: usize) -> usize {
        stmts.last().map(stmt_end_line).unwrap_or(fallback).max(fallback)
    }
    match st {
        Stmt::Expr(e) => expr_line(e),
        Stmt::Decl { pos, .. } | Stmt::Assign { pos, .. } | Stmt::MemberAssign { pos, .. }
        | Stmt::IndexAssign { pos, .. }
        | Stmt::Import { pos, .. } | Stmt::Conferir { pos, .. }
        | Stmt::EnumDecl { pos, .. } | Stmt::Raise { pos, .. }
        | Stmt::Error { pos, .. } => pos.line,
        Stmt::If { then_body, else_body, pos, .. } => {
            corpo_end(then_body, pos.line).max(corpo_end(else_body, pos.line))
        }
        Stmt::While { body, pos, .. } | Stmt::ForEach { body, pos, .. } | Stmt::ForRange { body, pos, .. } => {
            corpo_end(body, pos.line)
        }
        Stmt::FuncDef { body, pos, .. } => corpo_end(body, pos.line),
        Stmt::ClassDef { methods, pos, .. } => corpo_end(methods, pos.line),
        Stmt::TryCatch { try_body, catch_body, pos, .. } => {
            corpo_end(try_body, pos.line).max(corpo_end(catch_body, pos.line))
        }
        Stmt::Switch { cases, default, pos, .. } => {
            let mut end = pos.line;
            for (_, body) in cases { end = end.max(corpo_end(body, pos.line)); }
            if let Some(body) = default { end = end.max(corpo_end(body, pos.line)); }
            end
        }
        Stmt::Return(_, p) | Stmt::Break(p) | Stmt::Continue(p) => p.line,
        Stmt::Block(stmts) => stmts.last().map(stmt_end_line).unwrap_or(0),
    }
}

fn expr_line(e: &Expr) -> usize {
    match e {
        Expr::Int(_, p) | Expr::Float(_, p) | Expr::Str(_, p) | Expr::Bool(_, p)
        | Expr::Nulo(p) | Expr::Var(_, p) | Expr::Super(p) => p.line,
        Expr::Unary { pos, .. } | Expr::Binary { pos, .. } | Expr::Assign { pos, .. }
        | Expr::Call { pos, .. } | Expr::Index { pos, .. } | Expr::Member { pos, .. }
        | Expr::Lambda { pos, .. } | Expr::IfExpr { pos, .. } | Expr::Error { pos, .. } => pos.line,
        Expr::List(_, p) | Expr::Dict(_, p) => p.line,
    }
}
