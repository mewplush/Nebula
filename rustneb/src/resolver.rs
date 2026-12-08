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

#[derive(Default)]
pub struct Resolution {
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
    "falar", "tipo", "tamanho", "len", "inteiro", "texto", "str", "mostrar", "entrada", "faixa",
    "ler_arquivo", "escrever_arquivo", "arquivo_existe", "listar_diretorio",
    "argumentos", "variavel_ambiente", "ambiente", "diretorio_atual", "sair",
    "dividir", "picotar", "juntar", "limpar", "substituir", "começa_com", "comeca_com",
    "termina_com", "encontrar", "subtexto", "codigo_char", "ord", "caractere", "chr",
    "maiusculo", "minusculo", "formatar",
    "numero", "real", "piso", "teto", "arredondar", "absoluto", "raiz_quadrada", "raiz",
    "bit_e", "bit_ou", "bit_ou_exclusivo", "deslocar_esquerda", "deslocar_direita",
    "ordenar", "fatiar", "estourar", "pop", "inserir", "remover", "inverter", "contem",
    "chaves", "valores", "apagar",
];

#[derive(Clone, Copy)]
enum ScopeVar {
    Global,
    Local { owner: usize, slot: usize },
}

struct Scope {
    vars: HashMap<String, ScopeVar>,
    defined: HashSet<String>,
    is_global_base: bool,
}

impl Scope {
    fn new() -> Self { Self { vars: HashMap::new(), defined: HashSet::new(), is_global_base: false } }
    fn global_base() -> Self { Self { vars: HashMap::new(), defined: HashSet::new(), is_global_base: true } }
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
    };
    // Pré-declara os globais do nível superior (permite referências futuras/recursão).
    for st in stmts {
        match st {
            Stmt::Decl { name, .. } | Stmt::FuncDef { name, .. } | Stmt::ClassDef { name, .. } => {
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
}

impl Resolver {
    fn err_dup(&self, name: &str, pos: Pos) -> NebError {
        NebError::syntax(format!("Nome '{}' já foi declarado neste escopo", name), &self.file, Some(pos))
    }
    fn err_undef(&self, name: &str, pos: Pos) -> NebError {
        NebError::name_err(format!("Nome '{}' não está definido", name), &self.file, Some(pos))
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
        for scope in self.scopes.iter().rev() {
            if let Some(sv) = scope.vars.get(name) { found = Some(*sv); break; }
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

    fn with_new_scope<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, NebError>) -> Result<T, NebError> {
        self.scopes.push(Scope::new());
        let r = f(self);
        self.scopes.pop();
        r
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Result<(), NebError> {
        for st in stmts { self.stmt(st)?; }
        Ok(())
    }

    /// Resolve os valores padrão como pseudo-funções capturando o escopo atual.
    fn resolve_defaults(&mut self, defaults: &[Option<Expr>], owner_pos: Pos) -> Result<(), NebError> {
        for (i, d) in defaults.iter().enumerate() {
            if let Some(e) = d {
                self.ctxs.push(Ctx::new());
                let r = self.expr(e);
                let ctx = self.ctxs.pop().unwrap();
                r?;
                self.out.param_defaults.insert((owner_pos, i), ctx.into_info());
            }
        }
        Ok(())
    }

    fn resolve_function(&mut self, params: &[String], defaults: &[Option<Expr>], body: &[Stmt], pos: Pos, is_method: bool) -> Result<(), NebError> {
        self.resolve_defaults(defaults, pos)?;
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
            sc.vars.insert(p.clone(), ScopeVar::Local { owner, slot });
        }
        let _ = esse_slot;
        let r = self.stmts(body);
        let ctx = self.ctxs.pop().unwrap();
        self.scopes.pop();
        r?;
        self.out.funcs.insert(pos, ctx.into_info());
        Ok(())
    }

    fn resolve_lambda(&mut self, params: &[String], defaults: &[Option<Expr>], body: &Stmt, pos: Pos) -> Result<(), NebError> {
        self.resolve_defaults(defaults, pos)?;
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
            sc.vars.insert(p.clone(), ScopeVar::Local { owner, slot });
        }
        let r = match body {
            Stmt::Block(stmts) => self.stmts(stmts),
            Stmt::Return(Some(e), _) => self.expr(e),
            Stmt::Return(None, _) => Ok(()),
            other => self.stmt(other),
        };
        let ctx = self.ctxs.pop().unwrap();
        self.scopes.pop();
        r?;
        self.out.funcs.insert(pos, ctx.into_info());
        Ok(())
    }

    fn stmt(&mut self, stmt: &Stmt) -> Result<(), NebError> {
        match stmt {
            Stmt::Expr(e) => self.expr(e),
            Stmt::Decl { name, value, pos, .. } => {
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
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
            Stmt::FuncDef { name, params, defaults, body, pos, .. } => {
                let res = self.declare(name, *pos)?;
                self.out.decls.insert(*pos, res);
                self.resolve_function(params, defaults, body, *pos, false)
            }
            Stmt::Return(Some(e), _) => self.expr(e),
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
                    if let Stmt::FuncDef { name: mn, params, defaults, body, pos: mp, .. } = m {
                        if !method_names.insert(mn.clone()) {
                            return Err(self.err_dup(mn, *mp));
                        }
                        self.resolve_function(params, defaults, body, *mp, true)?;
                    }
                }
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
        }
    }

    fn expr(&mut self, expr: &Expr) -> Result<(), NebError> {
        match expr {
            Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Bool(..)
            | Expr::Nulo(_) | Expr::Super(_) => Ok(()),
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
            Expr::Lambda { params, defaults, body, pos, .. } => {
                self.resolve_lambda(params, defaults, body, *pos)
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                self.expr(cond)?;
                self.expr(then_b)?;
                self.expr(else_b)
            }
        }
    }
}
