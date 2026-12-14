//! Resolver (Stage 2): atribui slots a locais, calcula capturas por função
//! (conversão de closures) e detecta nomes indefinidos e declarações
//! duplicadas em tempo de compilação, com posições preservadas.
//!
//! O resultado é um mapa de anotações por posição, consumido pelo lowering
//! para a IR (`ir.rs`). O interpretador de referência não usa estas anotações
//! para executar, mas `run`/`check` executam o resolver antes.

use std::collections::{HashMap, HashSet};
use crate::ast::*;
use crate::error::{NebError, Pos};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CaptureSrc {
    Local(usize),
    Capture(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VarRes {
    Local(usize),
    Capture(usize),
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DeclRes {
    Local(usize),
    Global,
}

#[derive(Debug, Clone, Default)]
pub struct FuncInfo {
    pub slots: usize,
    pub captures: Vec<String>,
    pub capture_srcs: Vec<CaptureSrc>,
}

#[derive(Debug, Clone)]
pub struct Warning {
    pub details: String,
    pub pos: Pos,
}

#[derive(Default)]
pub struct Resolution {
    pub warnings: Vec<Warning>,
    pub vars: HashMap<Pos, VarRes>,
    pub assigns: HashMap<Pos, VarRes>,
    pub decls: HashMap<Pos, DeclRes>,
    pub loop_vars: HashMap<Pos, usize>,
    pub catch_vars: HashMap<Pos, usize>,
    pub parent_res: HashMap<Pos, VarRes>,
    pub import_targets: HashMap<Pos, Vec<(String, DeclRes)>>,
    pub funcs: HashMap<Pos, FuncInfo>,
    pub param_defaults: HashMap<(Pos, usize), FuncInfo>,
    pub class_defaults: HashMap<Pos, FuncInfo>,
    pub main_slots: usize,
}

pub(crate) const BUILTIN_NAMES: &[&str] = &[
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

#[derive(Clone, Copy)]
enum ScopeVar {
    Global,
    Local { owner: usize, slot: usize },
}

#[derive(Clone)]
struct Scope {
    vars: HashMap<String, ScopeVar>,
    defined: HashSet<String>,
    decl_pos: HashMap<String, Pos>,
    used: HashSet<String>,
    is_global_base: bool,
}

impl Scope {
    fn new() -> Self { Self { vars: HashMap::new(), defined: HashSet::new(), decl_pos: HashMap::new(), used: HashSet::new(), is_global_base: false } }
    fn global_base() -> Self { Self { vars: HashMap::new(), defined: HashSet::new(), decl_pos: HashMap::new(), used: HashSet::new(), is_global_base: true } }
}

struct Ctx {
    slots: usize,
    captures: Vec<String>,
    srcs: Vec<CaptureSrc>,
}

impl Ctx {
    fn new() -> Self { Self { slots: 0, captures: Vec::new(), srcs: Vec::new() } }
    fn ensure_capture(&mut self, name: &str, src: CaptureSrc) -> usize {
        if let Some(i) = self.captures.iter().position(|c| c == name) { return i; }
        self.captures.push(name.to_string());
        self.srcs.push(src);
        self.captures.len() - 1
    }
    fn into_info(self) -> FuncInfo {
        FuncInfo { slots: self.slots, captures: self.captures, capture_srcs: self.srcs }
    }
}

pub fn resolve(stmts: &[Stmt], file: &str) -> Result<Resolution, NebError> {
    let mut r = Resolver {
        file: file.to_string(),
        scopes: vec![Scope::global_base()],
        ctxs: vec![Ctx::new()], // ctx 0 = pseudo-função do módulo (<main>)
        out: Resolution::default(),
        open_globals: false,
        ret_types: Vec::new(),
    };
    // Pré-declara os globais do nível superior (permite referências futuras/recursão).
    for st in stmts {
        match st {
            Stmt::Decl { name, .. } | Stmt::FuncDef { name, .. } | Stmt::ClassDef { name, .. } | Stmt::EnumDecl { name, .. } => {
                r.scopes[0].vars.insert(name.clone(), ScopeVar::Global);
            }
            Stmt::Import { names, alias, .. } => {
                for n in names { r.scopes[0].vars.insert(n.clone(), ScopeVar::Global); }
                if let Some(a) = alias { r.scopes[0].vars.insert(a.clone(), ScopeVar::Global); }
                if names.is_empty() && alias.is_none() { r.open_globals = true; }
            }
            _ => {}
        }
    }
    for st in stmts { r.stmt(st)?; }
    r.out.main_slots = r.ctxs[0].slots;
    Ok(r.out)
}

struct Resolver {
    file: String,
    scopes: Vec<Scope>,
    ctxs: Vec<Ctx>,
    out: Resolution,
    open_globals: bool,
    ret_types: Vec<Option<String>>,
}

impl Resolver {
    fn err_dup(&self, name: &str, pos: Pos) -> NebError {
        NebError::syntax(format!("Nome '{}' já foi declarado neste escopo", name), &self.file, Some(pos))
    }
    fn err_undef(&self, name: &str, pos: Pos) -> NebError {
        let mut best: Option<(usize, String)> = None;
        let mut consider = |cand: &str, best: &mut Option<(usize, String)>| {
            if cand == name { return; }
            let d = levenshtein(name, cand);
            if d <= 2 && best.as_ref().map(|(bd, _)| d < *bd).unwrap_or(true) {
                *best = Some((d, cand.to_string()));
            }
        };
        for scope in &self.scopes {
            for cand in scope.vars.keys() {
                consider(cand, &mut best);
            }
        }
        for cand in BUILTIN_NAMES {
            consider(cand, &mut best);
        }
        match best {
            Some((_, cand)) => NebError::name_err(format!("Nome '{}' não está definido. Você quis dizer '{}'?", name, cand), &self.file, Some(pos)),
            None => NebError::name_err(format!("Nome '{}' não está definido: declare a variável antes de usar (ex.: declarar {} = ...)", name, name), &self.file, Some(pos)),
        }
    }
    fn cur_ctx(&self) -> usize { self.ctxs.len() - 1 }

    fn alloc_slot(&mut self) -> usize {
        let ctx = self.ctxs.last_mut().unwrap();
        let s = ctx.slots;
        ctx.slots += 1;
        s
    }

    fn declare(&mut self, name: &str, pos: Pos) -> Result<DeclRes, NebError> {
        if self.scopes.last().unwrap().defined.contains(name) {
            return Err(self.err_dup(name, pos));
        }
        self.scopes.last_mut().unwrap().defined.insert(name.to_string());
        self.scopes.last_mut().unwrap().decl_pos.insert(name.to_string(), pos);
        if self.scopes.last().unwrap().is_global_base {
            self.scopes.last_mut().unwrap().vars.insert(name.to_string(), ScopeVar::Global);
            Ok(DeclRes::Global)
        } else {
            let owner = self.cur_ctx();
            let slot = self.alloc_slot();
            self.scopes.last_mut().unwrap().vars
                .insert(name.to_string(), ScopeVar::Local { owner, slot });
            Ok(DeclRes::Local(slot))
        }
    }

    fn resolve_var(&mut self, name: &str, pos: Pos) -> Result<VarRes, NebError> {
        let mut found: Option<ScopeVar> = None;
        let mut found_at: Option<usize> = None;
        for (idx, scope) in self.scopes.iter().enumerate().rev() {
            if let Some(sv) = scope.vars.get(name) { found = Some(*sv); found_at = Some(idx); break; }
        }
        if let Some(si) = found_at {
            self.scopes[si].used.insert(name.to_string());
        }
        match found {
            Some(ScopeVar::Global) => Ok(VarRes::Global),
            Some(ScopeVar::Local { owner, slot }) => {
                let cur = self.cur_ctx();
                if owner == cur { return Ok(VarRes::Local(slot)); }
                // Cadeia de captura: cada função intermediária captura a variável.
                let mut src = CaptureSrc::Local(slot);
                let mut idx = 0usize;
                for j in (owner + 1)..=cur {
                    idx = self.ctxs[j].ensure_capture(name, src);
                    src = CaptureSrc::Capture(idx);
                }
                Ok(VarRes::Capture(idx))
            }
            None => {
                if self.open_globals || BUILTIN_NAMES.contains(&name) {
                    Ok(VarRes::Global)
                } else {
                    Err(self.err_undef(name, pos))
                }
            }
        }
    }

    fn warn_unused_scope(&mut self, scope: &Scope) {
        if scope.is_global_base { return; }
        let mut names: Vec<&String> = scope.defined.iter().collect();
        names.sort();
        for name in names {
            if name == "esse" || name.starts_with('_') || scope.used.contains(name) { continue; }
            if let Some(pos) = scope.decl_pos.get(name) {
                self.out.warnings.push(Warning {
                    details: format!("nome '{}' declarado mas nunca usado", name),
                    pos: *pos,
                });
            }
        }
    }

    fn with_new_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, NebError>) -> Result<T, NebError> {
        self.scopes.push(Scope::new());
        let r = f(self);
        if r.is_ok() {
            let scope = self.scopes.last().unwrap().clone();
            self.warn_unused_scope(&scope);
        }
        self.scopes.pop();
        r
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Result<(), NebError> {
        let mut terminated: Option<&'static str> = None;
        let mut warned = false;
        for st in stmts {
            if let Some(kw) = terminated {
                if !warned {
                    self.out.warnings.push(Warning {
                        details: format!("código inalcançável após '{}'", kw),
                        pos: stmt_pos_of(st),
                    });
                    warned = true;
                }
            }
            self.stmt(st)?;
            terminated = match st {
                Stmt::Return(..) => Some("retornar"),
                Stmt::Break(_) => Some("quebrar"),
                Stmt::Continue(_) => Some("continuar"),
                Stmt::Raise { .. } => Some("levantar"),
                _ => terminated,
            };
        }
        Ok(())
    }

    /// Resolve os valores padrão como pseudo-funções capturando o escopo atual.
    fn resolve_defaults(&mut self, defaults: &[Option<Expr>], param_types: &[Option<String>], owner_pos: Pos) -> Result<(), NebError> {
        for (i, d) in defaults.iter().enumerate() {
            if let Some(e) = d {
                if let Some(ty) = param_types.get(i).and_then(|t| t.as_ref()) {
                    if let Some(lt) = lit_type(e) {
                        if !compatible_type(ty, lt) {
                            self.out.warnings.push(Warning {
                                details: format!("anotação '{}' incompatível com o valor padrão do tipo '{}'", ty, lt),
                                pos: owner_pos,
                            });
                        }
                    }
                }
                self.ctxs.push(Ctx::new());
                let r = self.expr(e);
                let ctx = self.ctxs.pop().unwrap();
                r?;
                self.out.param_defaults.insert((owner_pos, i), ctx.into_info());
            }
        }
        Ok(())
    }

    fn resolve_function(&mut self, params: &[String], defaults: &[Option<Expr>], param_types: &[Option<String>], return_type: &Option<String>, body: &[Stmt], pos: Pos, is_method: bool) -> Result<(), NebError> {
        self.resolve_defaults(defaults, param_types, pos)?;
        self.ctxs.push(Ctx::new());
        self.scopes.push(Scope::new());
        let owner = self.cur_ctx();
        let mut esse_slot: Option<usize> = None;
        if is_method {
            let s = self.alloc_slot();
            esse_slot = Some(s);
            let sc = self.scopes.last_mut().unwrap();
            sc.defined.insert("esse".to_string());
            sc.vars.insert("esse".to_string(), ScopeVar::Local { owner, slot: s });
        }
        for (i, p) in params.iter().enumerate() {
            if is_method && i == 0 && p == "esse" {
                continue; // já declarado no slot de `esse`
            }
            if self.scopes.last().unwrap().defined.contains(p) {
                let e = self.err_dup(p, pos);
                self.scopes.pop(); self.ctxs.pop();
                return Err(e);
            }
            let slot = self.alloc_slot();
            let sc = self.scopes.last_mut().unwrap();
            sc.defined.insert(p.clone());
            sc.decl_pos.insert(p.clone(), pos);
            sc.vars.insert(p.clone(), ScopeVar::Local { owner, slot });
        }
        let _ = esse_slot;
        self.ret_types.push(return_type.clone());
        let r = self.stmts(body);
        self.ret_types.pop();
        let ctx = self.ctxs.pop().unwrap();
        if r.is_ok() {
            let scope = self.scopes.last().unwrap().clone();
            self.warn_unused_scope(&scope);
        }
        self.scopes.pop();
        r?;
        self.out.funcs.insert(pos, ctx.into_info());
        Ok(())
    }

    fn resolve_lambda(&mut self, params: &[String], defaults: &[Option<Expr>], param_types: &[Option<String>], body: &Stmt, pos: Pos) -> Result<(), NebError> {
        self.resolve_defaults(defaults, param_types, pos)?;
        self.ctxs.push(Ctx::new());
        self.scopes.push(Scope::new());
        let owner = self.cur_ctx();
        for p in params {
            if self.scopes.last().unwrap().defined.contains(p) {
                let e = self.err_dup(p, pos);
                self.scopes.pop(); self.ctxs.pop();
                return Err(e);
            }
            let slot = self.alloc_slot();
            let sc = self.scopes.last_mut().unwrap();
            sc.defined.insert(p.clone());
            sc.decl_pos.insert(p.clone(), pos);
            sc.vars.insert(p.clone(), ScopeVar::Local { owner, slot });
        }
        let r = match body {
            Stmt::Block(stmts) => self.stmts(stmts),
            Stmt::Return(Some(e), _) => self.expr(e),
            Stmt::Return(None, _) => Ok(()),
            other => self.stmt(other),
        };
        let ctx = self.ctxs.pop().unwrap();
        if r.is_ok() {
            let scope = self.scopes.last().unwrap().clone();
            self.warn_unused_scope(&scope);
        }
        self.scopes.pop();
        r?;
        self.out.funcs.insert(pos, ctx.into_info());
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), NebError> {
        match stmt {
            Stmt::Expr(e) => self.expr(e),
            Stmt::Decl { name, ty, value, pos, .. } => {
                // Alvo anotado de desempacotamento sobre nome já declarado:
                // o Decl sintético (`prc: Process` = temp[0]) comporta-se
                // como atribuição, não redeclaração.
                let from_unpack = matches!(value, Expr::Index { target, .. }
                    if matches!(&**target, Expr::Var(n, _) if n.starts_with("_tupla_desempacotar_")));
                if from_unpack && self.scopes.last().map(|s| s.defined.contains(name)).unwrap_or(false) {
                    let r = self.resolve_var(name, *pos)?;
                    self.out.assigns.insert(*pos, r);
                    return self.expr(value);
                }
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
                if let Some(ann) = ty {
                    if let Some(lt) = lit_type(value) {
                        if !compatible_type(ann, lt) {
                            self.out.warnings.push(Warning {
                                details: format!("anotação '{}' incompatível com o valor do tipo '{}'", ann, lt),
                                pos: *pos,
                            });
                        }
                    }
                }
                self.expr(value)
            }
            Stmt::Assign { name, value, pos } => {
                let r = self.resolve_var(name, *pos)?;
                self.out.assigns.insert(*pos, r);
                self.expr(value)
            }
            Stmt::MemberAssign { target, value, .. } => { self.expr(target)?; self.expr(value) }
            Stmt::IndexAssign { target, index, value, .. } => {
                self.expr(target)?; self.expr(index)?; self.expr(value)
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                self.expr(cond)?;
                self.with_new_scope(|s| s.stmts(then_body))?;
                self.with_new_scope(|s| s.stmts(else_body))
            }
            Stmt::While { cond, body, .. } => {
                self.expr(cond)?;
                self.with_new_scope(|s| s.stmts(body))
            }
            Stmt::FuncDef { name, params, defaults, param_types, return_type, body, pos, .. } => {
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
                self.resolve_function(params, defaults, param_types, return_type, body, *pos, false)
            }
            Stmt::Return(Some(e), rpos) => {
                if let Some(Some(ann)) = self.ret_types.last() {
                    if let Some(lt) = lit_type(e) {
                        if !compatible_type(ann, lt) {
                            self.out.warnings.push(Warning {
                                details: format!("retorno anotado como '{}', mas retorna valor do tipo '{}'", ann, lt),
                                pos: *rpos,
                            });
                        }
                    }
                }
                self.expr(e)
            }
            Stmt::Return(None, _) => Ok(()),
            Stmt::Block(stmts) => self.with_new_scope(|s| s.stmts(stmts)),
            Stmt::ClassDef { name, parent, methods, pos } => {
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
                if let Some(pname) = parent {
                    let r = self.resolve_var(pname, *pos)?;
                    self.out.parent_res.insert(*pos, r);
                }
                // campos + valores padrão (pseudo-função com `esse`)
                let mut field_names: HashSet<String> = HashSet::new();
                let mut default_fields: Vec<(String, Expr)> = Vec::new();
                for m in methods {
                    if let Stmt::Decl { name: dn, value, pos: dp, .. } = m {
                        if !field_names.insert(dn.clone()) {
                            return Err(self.err_dup(dn, *dp));
                        }
                        default_fields.push((dn.clone(), value.clone()));
                    }
                }
                if !default_fields.is_empty() {
                    self.ctxs.push(Ctx::new());
                    self.scopes.push(Scope::new());
                    let owner = self.cur_ctx();
                    let s = self.alloc_slot();
                    {
                        let sc = self.scopes.last_mut().unwrap();
                        sc.defined.insert("esse".to_string());
                        sc.vars.insert("esse".to_string(), ScopeVar::Local { owner, slot: s });
                    }
                    let mut r = Ok(());
                    for (_, e) in &default_fields {
                        r = self.expr(e);
                        if r.is_err() { break; }
                    }
                    let ctx = self.ctxs.pop().unwrap();
                    self.scopes.pop();
                    r?;
                    self.out.class_defaults.insert(*pos, ctx.into_info());
                }
                let mut method_names: HashSet<String> = HashSet::new();
                for m in methods {
                    if let Stmt::FuncDef { name: mn, params, defaults, param_types, return_type, body, pos: mp, .. } = m {
                        if !method_names.insert(mn.clone()) {
                            return Err(self.err_dup(mn, *mp));
                        }
                        self.resolve_function(params, defaults, param_types, return_type, body, *mp, true)?;
                    }
                }
                Ok(())
            }
            Stmt::EnumDecl { name, pos, .. } => {
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
                Ok(())
            }
            Stmt::ForEach { var, iter, body, pos, .. } => {
                self.expr(iter)?;
                self.with_new_scope(|s| {
                    let owner = s.cur_ctx();
                    let slot = s.alloc_slot();
                    s.out.loop_vars.insert(*pos, slot);
                    let sc = s.scopes.last_mut().unwrap();
                    sc.defined.insert(var.clone());
                    sc.vars.insert(var.clone(), ScopeVar::Local { owner, slot });
                    s.stmts(body)
                })
            }
            Stmt::ForRange { var, start, end, step, body, pos, .. } => {
                self.expr(start)?;
                self.expr(end)?;
                if let Some(st) = step { self.expr(st)?; }
                self.with_new_scope(|s| {
                    let owner = s.cur_ctx();
                    let slot = s.alloc_slot();
                    s.out.loop_vars.insert(*pos, slot);
                    let sc = s.scopes.last_mut().unwrap();
                    sc.defined.insert(var.clone());
                    sc.vars.insert(var.clone(), ScopeVar::Local { owner, slot });
                    s.stmts(body)
                })
            }
            Stmt::Import { names, alias, pos, .. } => {
                if let Some(a) = alias {
                    let res = self.declare(a, *pos)?;
                    self.out.import_targets.insert(*pos, vec![(a.clone(), res)]);
                } else if names.is_empty() {
                    self.open_globals = true;
                } else {
                    let mut targets = Vec::new();
                    for n in names {
                        let res = self.declare(n, *pos)?;
                        targets.push((n.clone(), res));
                    }
                    self.out.import_targets.insert(*pos, targets);
                }
                Ok(())
            }
            Stmt::Conferir { cond, msg, name, .. } => {
                self.expr(cond)?;
                if let Some(e) = msg { self.expr(e)?; }
                if let Some(e) = name { self.expr(e)?; }
                Ok(())
            }
            Stmt::Raise { name, details, .. } => { self.expr(name)?; self.expr(details) }
            Stmt::TryCatch { try_body, err_name, catch_body, pos, .. } => {
                self.with_new_scope(|s| s.stmts(try_body))?;
                self.with_new_scope(|s| {
                    if let Some(en) = err_name {
                        let owner = s.cur_ctx();
                        let slot = s.alloc_slot();
                        s.out.catch_vars.insert(*pos, slot);
                        let sc = s.scopes.last_mut().unwrap();
                        sc.defined.insert(en.clone());
                        sc.vars.insert(en.clone(), ScopeVar::Local { owner, slot });
                    }
                    s.stmts(catch_body)
                })
            }
            Stmt::Switch { expr, cases, default, .. } => {
                self.expr(expr)?;
                for (cv, body) in cases {
                    self.expr(cv)?;
                    self.with_new_scope(|s| s.stmts(body))?;
                }
                if let Some(body) = default {
                    self.with_new_scope(|s| s.stmts(body))?;
                }
                Ok(())
            }
            Stmt::Break(_) | Stmt::Continue(_) => Ok(()),
            Stmt::Error { .. } => Ok(()),
        }
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), NebError> {
        match expr {
            Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Bool(..)
            | Expr::Nulo(_) | Expr::Super(_) | Expr::Error { .. } => Ok(()),
            Expr::Var(name, pos) => {
                let r = self.resolve_var(name, *pos)?;
                self.out.vars.insert(*pos, r);
                Ok(())
            }
            Expr::Unary { expr, .. } => self.expr(expr),
            Expr::Binary { left, right, .. } => { self.expr(left)?; self.expr(right) }
            Expr::Assign { name, value, pos } => {
                let r = self.resolve_var(name, *pos)?;
                self.out.assigns.insert(*pos, r);
                self.expr(value)
            }
            Expr::Call { callee, args, .. } => {
                self.expr(callee)?;
                for a in args { self.expr(a)?; }
                Ok(())
            }
            Expr::List(items, _) => {
                for it in items { self.expr(it)?; }
                Ok(())
            }
            Expr::Dict(pairs, _) => {
                for (k, v) in pairs { self.expr(k)?; self.expr(v)?; }
                Ok(())
            }
            Expr::Index { target, index, .. } => { self.expr(target)?; self.expr(index) }
            Expr::Member { target, .. } => self.expr(target),
            Expr::Lambda { params, defaults, param_types, body, pos, .. } => {
                self.resolve_lambda(params, defaults, param_types, body, *pos)
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                self.expr(cond)?;
                self.expr(then_b)?;
                self.expr(else_b)
            }
        }
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

fn lit_type(e: &Expr) -> Option<&'static str> {
    match e {
        Expr::Int(..) => Some("inteiro"),
        Expr::Float(..) => Some("real"),
        Expr::Str(..) => Some("texto"),
        Expr::Bool(..) => Some("booleano"),
        Expr::Nulo(_) => Some("nulo"),
        Expr::List(..) => Some("lista"),
        Expr::Dict(..) => Some("dicionário"),
        Expr::Lambda { .. } => Some("função"),
        _ => None,
    }
}

fn compatible_type(ann: &str, lit: &str) -> bool {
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

fn stmt_pos_of(st: &Stmt) -> Pos {
    fn expr_pos(e: &Expr) -> Pos {
        match e {
            Expr::Int(_, p) | Expr::Float(_, p) | Expr::Str(_, p) | Expr::Bool(_, p)
            | Expr::Nulo(p) | Expr::Var(_, p) | Expr::Super(p) => *p,
            Expr::Unary { pos, .. } | Expr::Binary { pos, .. } | Expr::Assign { pos, .. }
            | Expr::Call { pos, .. } | Expr::Index { pos, .. } | Expr::Member { pos, .. }
            | Expr::Lambda { pos, .. } | Expr::IfExpr { pos, .. } => *pos,
            Expr::List(_, p) | Expr::Dict(_, p) => *p,
            Expr::Error { pos, .. } => *pos,
        }
    }
    match st {
        Stmt::Expr(e) => expr_pos(e),
        Stmt::Decl { pos, .. } | Stmt::Assign { pos, .. } | Stmt::MemberAssign { pos, .. }
        | Stmt::IndexAssign { pos, .. } | Stmt::If { pos, .. } | Stmt::While { pos, .. }
        | Stmt::FuncDef { pos, .. } | Stmt::ClassDef { pos, .. } | Stmt::ForEach { pos, .. }
        | Stmt::ForRange { pos, .. } | Stmt::Import { pos, .. } | Stmt::Conferir { pos, .. } | Stmt::EnumDecl { pos, .. }
        | Stmt::Raise { pos, .. } | Stmt::TryCatch { pos, .. } | Stmt::Switch { pos, .. } | Stmt::Error { pos, .. } => *pos,
        Stmt::Return(_, p) | Stmt::Break(p) | Stmt::Continue(p) => *p,
        Stmt::Block(stmts) => stmts.first().map(stmt_pos_of).unwrap_or_else(|| Pos::new(0, 0)),
    }
}
