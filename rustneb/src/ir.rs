//! IR (Stage 2): funções em blocos básicos com instruções simples e
//! terminadores explícitos. O lowering parte da AST resolvida (`resolver.rs`)
//! e o interpretador de IR abaixo roda só para teste — a saída deve ser
//! idêntica à do interpretador de referência em toda a suíte.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use crate::ast::*;
use crate::error::{NebError, Pos};
use crate::interpreter::locate_module;
use nebrt::builtins::install_builtins_into;
use nebrt::ops::{binop_values, error_to_value, is_pure, member_get_value};
use crate::resolver::{resolve, CaptureSrc, DeclRes, Resolution, VarRes};
use crate::value::*;

const MAX_DEPTH: usize = 2000;

// ---------- Estruturas da IR ----------

#[derive(Clone)]
pub struct IRModule {
    pub file: Rc<str>,
    pub functions: Vec<IRFunction>,
}

#[derive(Clone)]
pub struct IRFunction {
    pub name: String,
    /// Arquivo de origem (preenchido na decodificação do bytecode; vazio na IR em memória).
    pub file: Rc<str>,
    pub param_count: usize,
    /// Anotação `inteiro` por parâmetro efetivo (verificada em tempo de execução).
    pub param_is_int: Vec<bool>,
    /// Índice (efetivo) do parâmetro variadic (`...nome`, último): recebe
    /// a lista com os argumentos restantes.
    pub variadic_at: Option<usize>,
    /// Slots capturados por fechamentos desta função (Stage 6: DeclLocal pode
    /// reutilizar a célula dos demais em vez de realocar por iteração).
    pub shared_slots: Vec<u32>,
    pub has_esse: bool,
    pub num_slots: usize,
    pub num_regs: usize,
    pub captures: Vec<String>,
    pub blocks: Vec<IRBlock>,
}

impl Default for IRFunction {
    fn default() -> Self {
        Self { name: String::new(), file: Rc::from(""), param_count: 0, param_is_int: Vec::new(), variadic_at: None, shared_slots: Vec::new(), has_esse: false, num_slots: 0, num_regs: 0, captures: Vec::new(), blocks: Vec::new() }
    }
}

#[derive(Clone)]
pub struct IRBlock {
    pub instrs: Vec<Instr>,
    pub term: Term,
}

#[derive(Clone, PartialEq)]
pub enum Term {
    Jump(usize),
    Branch { cond: usize, then_b: usize, else_b: usize },
    Return(usize),
    Unreachable,
}

#[derive(Clone)]
pub enum Instr {
    ConstInt { dst: usize, val: i64 },
    ConstFloat { dst: usize, val: f64 },
    ConstStr { dst: usize, val: String },
    ConstBool { dst: usize, val: bool },
    ConstNull { dst: usize },
    Copy { dst: usize, src: usize },
    LoadLocal { dst: usize, slot: usize },
    StoreLocal { slot: usize, src: usize },
    DeclLocal { slot: usize, src: usize },
    LoadCapture { dst: usize, idx: usize },
    StoreCapture { idx: usize, src: usize },
    LoadGlobal { dst: usize, name: String, pos: Pos },
    StoreGlobal { name: String, src: usize, pos: Pos },
    DeclGlobal { name: String, src: usize, constant: bool },
    LoadSuper { dst: usize, pos: Pos, src: EsseSrc },
    Binary { dst: usize, op: BinOp, l: usize, r: usize, pos: Pos },
    Unary { dst: usize, op: UnOp, src: usize, pos: Pos },
    IndexGet { dst: usize, target: usize, index: usize, pos: Pos },
    MemberGet { dst: usize, target: usize, name: String, pos: Pos },
    MemberSet { target: usize, name: String, src: usize, pos: Pos },
    IndexSet { target: usize, index: usize, src: usize, pos: Pos },
    MakeList { dst: usize, items: Vec<usize> },
    MakeDict { dst: usize, pairs: Vec<(usize, usize)>, pos: Pos },
    MakeFunc { dst: usize, func: usize, capture_srcs: Vec<CaptureSrc>, defaults: Vec<Option<(usize, Vec<CaptureSrc>)>>, name: String },
    Call { dst: usize, callee: usize, args: Vec<usize>, pos: Pos },
    MapCall { dst: usize, target: usize, name: String, func_arg: usize, filter: bool, pos: Pos },
    MakeClass { dst: usize, name: String, parent_name: Option<String>, parent_reg: Option<usize>, methods: Vec<MakeMethod>, defaults: Option<(usize, Vec<CaptureSrc>)>, pos: Pos },
    Import { names: Vec<String>, module: String, alias: Option<String>, targets: Vec<(String, DeclRes)>, pos: Pos },
    PushHandler { catch_block: usize, err_reg: usize },
    PopHandler,
    PopHandlers { count: usize },
    RaiseErr { name_reg: usize, details_reg: usize, pos: Pos },
    FlowErr { details: String, pos: Option<Pos> },
    IterInit { items_slot: usize, idx_slot: usize, src: usize },
    IterAdvance { dst: usize, item_slot: usize, items_slot: usize, idx_slot: usize },
}

#[derive(Clone)]
pub struct MakeMethod {
    pub name: String,
    pub func: usize,
    pub capture_srcs: Vec<CaptureSrc>,
    pub defaults: Vec<Option<(usize, Vec<CaptureSrc>)>>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EsseSrc {
    Local0,
    Capture(usize),
    None,
}

// ---------- Compilação (lex/parse já feitos pelo chamador quando há AST) ----------

pub fn compile_source(file: &str, source: &str) -> Result<IRModule, NebError> {
    let toks = crate::lexer::Lexer::new(file, source).tokenize()?;
    let ast = crate::parser::Parser::new_with_file(toks, file).parse()?;
    compile_ast(&ast, file)
}

pub fn compile_ast(stmts: &[Stmt], file: &str) -> Result<IRModule, NebError> {
    let res = resolve(stmts, file)?;
    let mut lw = Lowerer { res: &res, funcs: Vec::new(), class_names: Default::default() };
    collect_class_names(stmts, &mut lw.class_names);
    // função 0 = <main> (reservada primeiro)
    lw.funcs.push(IRFunction::default());
    let mut ctx = FnCtx::new(res.main_slots, false, Vec::new());
    lw.stmts(&mut ctx, stmts);
    let ret = lw.finish_func(&mut ctx);
    lw.funcs[0] = IRFunction {
        name: "<main>".to_string(), file: Rc::from(""), param_count: 0, param_is_int: Vec::new(), variadic_at: None, shared_slots: computed_shared(&ctx.blocks), has_esse: false,
        num_slots: ret.0, num_regs: ret.1, captures: Vec::new(), blocks: ctx.blocks,
    };
    Ok(IRModule { file: Rc::from(file), functions: lw.funcs })
}

// ---------- Lowering ----------

struct LoopCtx {
    break_block: usize,
    continue_block: usize,
    handler_depth: usize,
}

struct FnCtx {
    blocks: Vec<IRBlock>,
    cur: usize,
    next_reg: usize,
    num_slots: usize,
    loops: Vec<LoopCtx>,
    handler_depth: usize,
    captures: Vec<String>,
    has_esse: bool,
}

impl FnCtx {
    fn new(num_slots: usize, has_esse: bool, captures: Vec<String>) -> Self {
        Self {
            blocks: vec![IRBlock { instrs: Vec::new(), term: Term::Unreachable }],
            cur: 0, next_reg: 0, num_slots, loops: Vec::new(), handler_depth: 0,
            captures, has_esse,
        }
    }
    fn fresh(&mut self) -> usize { let r = self.next_reg; self.next_reg += 1; r }
    fn new_block(&mut self) -> usize {
        self.blocks.push(IRBlock { instrs: Vec::new(), term: Term::Unreachable });
        self.blocks.len() - 1
    }
    fn emit(&mut self, i: Instr) { self.blocks[self.cur].instrs.push(i); }
    fn alloc_slot(&mut self) -> usize { let s = self.num_slots; self.num_slots += 1; s }
    fn open_block(&mut self) {
        if self.blocks[self.cur].term != Term::Unreachable {
            let b = self.new_block();
            self.cur = b;
        }
    }
    fn jump(&mut self, target: usize) {
        if self.blocks[self.cur].term == Term::Unreachable {
            self.blocks[self.cur].term = Term::Jump(target);
        }
    }
    fn switch(&mut self, b: usize) { self.cur = b; }
}

struct Lowerer<'a> {
    res: &'a Resolution,
    funcs: Vec<IRFunction>,
    /// Nomes de classes e imports do módulo: alvo de `.mapear(...)` com
    /// nome de classe/módulo é chamada estática, não o MapCall de lista.
    class_names: std::collections::HashSet<String>,
}

fn collect_class_names(stmts: &[Stmt], out: &mut std::collections::HashSet<String>) {
    fn expr(e: &Expr, out: &mut std::collections::HashSet<String>) {
        match e {
            Expr::Lambda { body, .. } => stmt(body, out),
            Expr::Call { callee, args, .. } => { expr(callee, out); for a in args { expr(a, out); } }
            Expr::Member { target, .. } => expr(target, out),
            Expr::Index { target, index, .. } => { expr(target, out); expr(index, out); }
            Expr::Binary { left, right, .. } => { expr(left, out); expr(right, out); }
            Expr::Unary { expr: inner, .. } => expr(inner, out),
            Expr::List(items, _) => for it in items { expr(it, out); }
            Expr::Dict(pairs, _) => for (k, v) in pairs { expr(k, out); expr(v, out); }
            Expr::IfExpr { cond, then_b, else_b, .. } => { expr(cond, out); expr(then_b, out); expr(else_b, out); }
            Expr::Assign { value, .. } => expr(value, out),
            _ => {}
        }
    }
    fn stmt(st: &Stmt, out: &mut std::collections::HashSet<String>) {
        match st {
            Stmt::ClassDef { name, methods, .. } => {
                out.insert(name.clone());
                for m in methods { stmt(m, out); }
            }
            Stmt::Import { names, alias, .. } => {
                for n in names { out.insert(n.clone()); }
                if let Some(a) = alias { out.insert(a.clone()); }
            }
            Stmt::FuncDef { body, .. } => for s in body { stmt(s, out); },
            Stmt::Decl { value, .. } => expr(value, out),
            Stmt::If { cond, then_body, else_body, .. } => { expr(cond, out); for s in then_body { stmt(s, out); } for s in else_body { stmt(s, out); } }
            Stmt::While { cond, body, .. } => { expr(cond, out); for s in body { stmt(s, out); } }
            Stmt::Expr(e) => expr(e, out),
            Stmt::Assign { value, .. } => expr(value, out),
            Stmt::Block(body) => for s in body { stmt(s, out); },
            Stmt::ForEach { iter, body, .. } => { expr(iter, out); for s in body { stmt(s, out); } }
            Stmt::ForRange { start, end, step, body, .. } => {
                expr(start, out); expr(end, out);
                if let Some(s) = step { expr(s, out); }
                for s in body { stmt(s, out); }
            }
            Stmt::TryCatch { try_body, catch_body, .. } => { for s in try_body { stmt(s, out); } for s in catch_body { stmt(s, out); } }
            Stmt::Return(Some(e), _) => expr(e, out),
            _ => {}
        }
    }
    for s in stmts { stmt(s, out); }
}

enum CallableBody<'a> {
    Stmts(&'a [Stmt]),
    LambdaStmt(&'a Stmt),
}

impl<'a> Lowerer<'a> {
    fn finish_func(&mut self, ctx: &mut FnCtx) -> (usize, usize) {
        if ctx.blocks[ctx.cur].term == Term::Unreachable {
            let r = ctx.fresh();
            ctx.emit(Instr::ConstNull { dst: r });
            ctx.blocks[ctx.cur].term = Term::Return(r);
        }
        (ctx.num_slots, ctx.next_reg)
    }

    fn make_func_instr(&mut self, ctx: &mut FnCtx, func: usize, srcs: Vec<CaptureSrc>, defaults: Vec<Option<(usize, Vec<CaptureSrc>)>>, name: &str) -> usize {
        let dst = ctx.fresh();
        ctx.emit(Instr::MakeFunc { dst, func, capture_srcs: srcs, defaults, name: name.to_string() });
        dst
    }

    /// Baixa uma função/lambda/método. Devolve (id, padrões por parâmetro efetivo).
    fn lower_callable(&mut self, name: &str, params: &[String], defaults: &[Option<Expr>], param_types: &[Option<String>], pos: Pos, info: &crate::resolver::FuncInfo, is_method: bool, body: CallableBody) -> (usize, Vec<Option<(usize, Vec<CaptureSrc>)>>) {
        let skip_esse = is_method && params.first().map(|s| s.as_str()) == Some("esse");
        let effective: Vec<usize> = (0..params.len()).filter(|&i| !(skip_esse && i == 0)).collect();
        let param_is_int: Vec<bool> = effective.iter().map(|&i| param_types.get(i).and_then(|t| t.as_deref()) == Some("inteiro")).collect();
        let variadic_at: Option<usize> = effective.iter().position(|&i| param_types.get(i).and_then(|t| t.as_deref()).map_or(false, |t| t.starts_with("...")));
        // padrões primeiro (funções separadas), alinhados aos parâmetros efetivos
        let mut defs_aligned: Vec<Option<(usize, Vec<CaptureSrc>)>> = Vec::new();
        for &orig_i in &effective {
            match defaults.get(orig_i).and_then(|d| d.as_ref()) {
                Some(e) => {
                    let dinfo = self.res.param_defaults.get(&(pos, orig_i)).cloned().unwrap_or_default();
                    let fid = self.lower_default_func(e, &dinfo);
                    defs_aligned.push(Some((fid, dinfo.capture_srcs.clone())));
                }
                None => defs_aligned.push(None),
            }
        }
        let id = self.funcs.len();
        self.funcs.push(IRFunction::default());
        let mut ctx = FnCtx::new(info.slots, is_method, info.captures.clone());
        match body {
            CallableBody::Stmts(stmts) => self.stmts(&mut ctx, stmts),
            CallableBody::LambdaStmt(stmt) => match stmt {
                Stmt::Block(stmts) => self.stmts(&mut ctx, stmts),
                other => self.stmt(&mut ctx, other),
            },
        }
        let (num_slots, num_regs) = self.finish_func(&mut ctx);
        self.funcs[id] = IRFunction {
            name: name.to_string(), file: Rc::from(""),
            param_count: effective.len(),
            param_is_int,
            variadic_at,
            shared_slots: computed_shared(&ctx.blocks),
            has_esse: is_method,
            num_slots, num_regs,
            captures: info.captures.clone(),
            blocks: ctx.blocks,
        };
        (id, defs_aligned)
    }

    fn lower_default_func(&mut self, e: &Expr, info: &crate::resolver::FuncInfo) -> usize {
        let id = self.funcs.len();
        self.funcs.push(IRFunction::default());
        let mut ctx = FnCtx::new(info.slots, false, info.captures.clone());
        let r = self.expr(&mut ctx, e);
        if ctx.blocks[ctx.cur].term == Term::Unreachable {
            ctx.blocks[ctx.cur].term = Term::Return(r);
        }
        let (num_slots, num_regs) = (ctx.num_slots, ctx.next_reg);
        self.funcs[id] = IRFunction {
            name: "<padrao>".to_string(), file: Rc::from(""), param_count: 0, param_is_int: Vec::new(), variadic_at: None, shared_slots: computed_shared(&ctx.blocks), has_esse: false,
            num_slots, num_regs, captures: info.captures.clone(), blocks: ctx.blocks,
        };
        id
    }

    fn load_res(&mut self, ctx: &mut FnCtx, res: VarRes, name: &str, pos: Pos) -> usize {
        let dst = ctx.fresh();
        match res {
            VarRes::Local(slot) => ctx.emit(Instr::LoadLocal { dst, slot }),
            VarRes::Capture(idx) => ctx.emit(Instr::LoadCapture { dst, idx }),
            VarRes::Global => ctx.emit(Instr::LoadGlobal { dst, name: name.to_string(), pos }),
        }
        dst
    }

    fn store_res(&mut self, ctx: &mut FnCtx, res: VarRes, name: &str, src: usize, pos: Pos) {
        match res {
            VarRes::Local(slot) => ctx.emit(Instr::StoreLocal { slot, src }),
            VarRes::Capture(idx) => ctx.emit(Instr::StoreCapture { idx, src }),
            VarRes::Global => ctx.emit(Instr::StoreGlobal { name: name.to_string(), src, pos }),
        }
    }

    fn store_decl(&mut self, ctx: &mut FnCtx, res: DeclRes, name: &str, src: usize, constant: bool) {
        match res {
            DeclRes::Local(slot) => ctx.emit(Instr::DeclLocal { slot, src }),
            DeclRes::Global => ctx.emit(Instr::DeclGlobal { name: name.to_string(), src, constant }),
        }
    }

    fn stmts(&mut self, ctx: &mut FnCtx, stmts: &[Stmt]) {
        for st in stmts { self.stmt(ctx, st); }
    }

    fn stmt(&mut self, ctx: &mut FnCtx, stmt: &Stmt) {
        ctx.open_block();
        match stmt {
            Stmt::Error { .. } => { let d = ctx.fresh(); ctx.emit(Instr::ConstNull { dst: d }); }
            Stmt::Expr(e) => { self.expr(ctx, e); }
            Stmt::Decl { name, value, pos, constant, .. } => {
                let r = self.expr(ctx, value);
                // Decl sintético de desempacotamento sobre nome existente é
                // resolvido como atribuição (sem entrada em decls).
                if let Some(res) = self.res.decls.get(pos).copied() {
                    self.store_decl(ctx, res, name, r, *constant);
                } else if let Some(res) = self.res.assigns.get(pos).copied() {
                    self.store_res(ctx, res, name, r, *pos);
                } else {
                    self.store_decl(ctx, DeclRes::Global, name, r, *constant);
                }
            }
            Stmt::Assign { name, value, pos } => {
                let r = self.expr(ctx, value);
                let res = self.res.assigns.get(pos).copied().unwrap_or(VarRes::Global);
                self.store_res(ctx, res, name, r, *pos);
            }
            Stmt::MemberAssign { target, name, value, pos } => {
                let tr = self.expr(ctx, target);
                let vr = self.expr(ctx, value);
                ctx.emit(Instr::MemberSet { target: tr, name: name.clone(), src: vr, pos: *pos });
            }
            Stmt::IndexAssign { target, index, value, pos } => {
                let tr = self.expr(ctx, target);
                let ir = self.expr(ctx, index);
                let vr = self.expr(ctx, value);
                ctx.emit(Instr::IndexSet { target: tr, index: ir, src: vr, pos: *pos });
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                let cr = self.expr(ctx, cond);
                let then_b = ctx.new_block();
                let else_b = ctx.new_block();
                let end_b = ctx.new_block();
                ctx.blocks[ctx.cur].term = Term::Branch { cond: cr, then_b, else_b };
                ctx.switch(then_b);
                self.stmts(ctx, then_body);
                ctx.jump(end_b);
                ctx.switch(else_b);
                self.stmts(ctx, else_body);
                ctx.jump(end_b);
                ctx.switch(end_b);
            }
            Stmt::While { cond, body, .. } => {
                let header = ctx.new_block();
                let body_b = ctx.new_block();
                let exit_b = ctx.new_block();
                ctx.jump(header);
                ctx.switch(header);
                let cr = self.expr(ctx, cond);
                ctx.blocks[ctx.cur].term = Term::Branch { cond: cr, then_b: body_b, else_b: exit_b };
                ctx.switch(body_b);
                ctx.loops.push(LoopCtx { break_block: exit_b, continue_block: header, handler_depth: ctx.handler_depth });
                self.stmts(ctx, body);
                ctx.loops.pop();
                ctx.jump(header);
                ctx.switch(exit_b);
            }
            Stmt::FuncDef { name, params, defaults, param_types, body, pos, .. } => {
                let info = self.res.funcs.get(pos).cloned().unwrap_or_default();
                let (fid, defs) = self.lower_callable(name, params, defaults, param_types, *pos, &info, false, CallableBody::Stmts(body));
                let r = self.make_func_instr(ctx, fid, info.capture_srcs.clone(), defs, name);
                let res = self.res.decls.get(pos).copied().unwrap_or(DeclRes::Global);
                self.store_decl(ctx, res, name, r, false);
            }
            Stmt::Return(expr, _) => {
                let r = match expr {
                    Some(e) => self.expr(ctx, e),
                    None => { let r = ctx.fresh(); ctx.emit(Instr::ConstNull { dst: r }); r }
                };
                ctx.blocks[ctx.cur].term = Term::Return(r);
            }
            Stmt::Block(stmts) => self.stmts(ctx, stmts),
            Stmt::EnumDecl { name, variants, pos } => {
                let cls_reg = ctx.fresh();
                ctx.emit(Instr::MakeClass {
                    dst: cls_reg, name: name.clone(),
                    parent_name: None, parent_reg: None,
                    methods: Vec::new(), defaults: None, pos: *pos,
                });
                let inst_reg = ctx.fresh();
                ctx.emit(Instr::Call { dst: inst_reg, callee: cls_reg, args: Vec::new(), pos: *pos });
                for vname in variants {
                    let vreg = ctx.fresh();
                    ctx.emit(Instr::Call { dst: vreg, callee: cls_reg, args: Vec::new(), pos: *pos });
                    let nsreg = ctx.fresh();
                    ctx.emit(Instr::ConstStr { dst: nsreg, val: vname.clone() });
                    ctx.emit(Instr::MemberSet { target: vreg, name: "nome".to_string(), src: nsreg, pos: *pos });
                    ctx.emit(Instr::MemberSet { target: inst_reg, name: vname.clone(), src: vreg, pos: *pos });
                }
                let res = self.res.decls.get(pos).copied().unwrap_or(DeclRes::Global);
                self.store_decl(ctx, res, name, inst_reg, false);
            }
            Stmt::ClassDef { name, parent, methods, pos } => {
                let parent_reg = match parent {
                    Some(pname) => {
                        let res = self.res.parent_res.get(pos).copied().unwrap_or(VarRes::Global);
                        Some(self.load_res(ctx, res, pname, *pos))
                    }
                    None => None,
                };
                let mut make_methods: Vec<MakeMethod> = Vec::new();
                let mut defaults: Option<(usize, Vec<CaptureSrc>)> = None;
                for m in methods {
                    if let Stmt::FuncDef { name: mn, params, defaults: mdefs, param_types: mtypes, body, pos: mp, .. } = m {
                        let info = self.res.funcs.get(mp).cloned().unwrap_or_default();
                        let (fid, defs) = self.lower_callable(mn, params, mdefs, mtypes, *mp, &info, true, CallableBody::Stmts(body));
                        make_methods.push(MakeMethod { name: mn.clone(), func: fid, capture_srcs: info.capture_srcs.clone(), defaults: defs });
                    }
                }
                if let Some(dinfo) = self.res.class_defaults.get(pos) {
                    let fields: Vec<(String, Expr, Pos)> = methods.iter().filter_map(|m| match m {
                        Stmt::Decl { name: dn, value, pos: dp, .. } => Some((dn.clone(), value.clone(), *dp)),
                        _ => None,
                    }).collect();
                    let fid = self.lower_class_defaults(&fields, dinfo);
                    defaults = Some((fid, dinfo.capture_srcs.clone()));
                }
                let dst = ctx.fresh();
                ctx.emit(Instr::MakeClass {
                    dst, name: name.clone(),
                    parent_name: parent.clone(), parent_reg,
                    methods: make_methods, defaults, pos: *pos,
                });
                let res = self.res.decls.get(pos).copied().unwrap_or(DeclRes::Global);
                self.store_decl(ctx, res, name, dst, false);
            }
            Stmt::ForEach { var: _, iter, body, pos, .. } => {
                let item_slot = self.res.loop_vars.get(pos).copied().unwrap_or(0);
                let ir = self.expr(ctx, iter);
                let items_slot = ctx.alloc_slot();
                let idx_slot = ctx.alloc_slot();
                ctx.emit(Instr::IterInit { items_slot, idx_slot, src: ir });
                let header = ctx.new_block();
                let body_b = ctx.new_block();
                let exit_b = ctx.new_block();
                ctx.jump(header);
                ctx.switch(header);
                let dst = ctx.fresh();
                ctx.emit(Instr::IterAdvance { dst, item_slot, items_slot, idx_slot });
                ctx.blocks[ctx.cur].term = Term::Branch { cond: dst, then_b: body_b, else_b: exit_b };
                ctx.switch(body_b);
                ctx.loops.push(LoopCtx { break_block: exit_b, continue_block: header, handler_depth: ctx.handler_depth });
                self.stmts(ctx, body);
                ctx.loops.pop();
                ctx.jump(header);
                ctx.switch(exit_b);
            }
            Stmt::ForRange { start, end, step, body, pos, .. } => {
                let var_slot = self.res.loop_vars.get(pos).copied().unwrap_or(0);
                let sr = self.expr(ctx, start);
                let er = self.expr(ctx, end);
                let str_ = match step {
                    Some(e) => self.expr(ctx, e),
                    None => { let r = ctx.fresh(); ctx.emit(Instr::ConstInt { dst: r, val: 1 }); r }
                };
                let cur_slot = ctx.alloc_slot();
                let end_slot = ctx.alloc_slot();
                let step_slot = ctx.alloc_slot();
                ctx.emit(Instr::StoreLocal { slot: cur_slot, src: sr });
                ctx.emit(Instr::StoreLocal { slot: end_slot, src: er });
                ctx.emit(Instr::StoreLocal { slot: step_slot, src: str_ });
                // passo 0 é erro (mesma mensagem da referência)
                let zero_b = ctx.new_block();
                let h_entry = ctx.new_block();
                let h_pos = ctx.new_block();
                let h_neg = ctx.new_block();
                let body_b = ctx.new_block();
                let incr_b = ctx.new_block();
                let exit_b = ctx.new_block();
                {
                    let a = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: a, slot: step_slot });
                    let b = ctx.fresh(); ctx.emit(Instr::ConstInt { dst: b, val: 0 });
                    let c = ctx.fresh(); ctx.emit(Instr::Binary { dst: c, op: BinOp::Eq, l: a, r: b, pos: *pos });
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: c, then_b: zero_b, else_b: h_entry };
                }
                ctx.switch(zero_b);
                ctx.emit(Instr::FlowErr { details: "passo não pode ser 0".to_string(), pos: Some(*pos) });
                ctx.jump(exit_b);
                ctx.switch(h_entry);
                {
                    let a = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: a, slot: step_slot });
                    let b = ctx.fresh(); ctx.emit(Instr::ConstInt { dst: b, val: 0 });
                    let c = ctx.fresh(); ctx.emit(Instr::Binary { dst: c, op: BinOp::GtEq, l: a, r: b, pos: *pos });
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: c, then_b: h_pos, else_b: h_neg };
                }
                for (blk, op) in [(h_pos, BinOp::LtEq), (h_neg, BinOp::GtEq)] {
                    ctx.switch(blk);
                    let a = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: a, slot: cur_slot });
                    let b = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: b, slot: end_slot });
                    let c = ctx.fresh(); ctx.emit(Instr::Binary { dst: c, op, l: a, r: b, pos: *pos });
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: c, then_b: body_b, else_b: exit_b };
                }
                ctx.switch(body_b);
                let cur_r = ctx.fresh();
                ctx.emit(Instr::LoadLocal { dst: cur_r, slot: cur_slot });
                ctx.emit(Instr::DeclLocal { slot: var_slot, src: cur_r });
                ctx.loops.push(LoopCtx { break_block: exit_b, continue_block: incr_b, handler_depth: ctx.handler_depth });
                self.stmts(ctx, body);
                ctx.loops.pop();
                ctx.jump(incr_b);
                ctx.switch(incr_b);
                {
                    let a = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: a, slot: cur_slot });
                    let b = ctx.fresh(); ctx.emit(Instr::LoadLocal { dst: b, slot: step_slot });
                    let c = ctx.fresh(); ctx.emit(Instr::Binary { dst: c, op: BinOp::Add, l: a, r: b, pos: *pos });
                    ctx.emit(Instr::StoreLocal { slot: cur_slot, src: c });
                }
                ctx.jump(h_entry);
                ctx.switch(exit_b);
            }
            Stmt::Import { names, module, alias, pos, .. } => {
                let targets = self.res.import_targets.get(pos).cloned().unwrap_or_default();
                ctx.emit(Instr::Import { names: names.clone(), module: module.clone(), alias: alias.clone(), targets, pos: *pos });
            }
            Stmt::Conferir { cond, msg, name, pos, .. } => {
                let cr = self.expr(ctx, cond);
                let ok_b = ctx.new_block();
                let fail_b = ctx.new_block();
                let end_b = ctx.new_block();
                ctx.blocks[ctx.cur].term = Term::Branch { cond: cr, then_b: ok_b, else_b: fail_b };
                ctx.switch(ok_b);
                ctx.jump(end_b);
                ctx.switch(fail_b);
                let nr = match name {
                    Some(e) => self.expr(ctx, e),
                    None => { let r = ctx.fresh(); ctx.emit(Instr::ConstStr { dst: r, val: "Erro em Tempo de Execução".to_string() }); r }
                };
                let mr = match msg {
                    Some(e) => self.expr(ctx, e),
                    None => { let r = ctx.fresh(); ctx.emit(Instr::ConstStr { dst: r, val: "Conferência falhou".to_string() }); r }
                };
                ctx.emit(Instr::RaiseErr { name_reg: nr, details_reg: mr, pos: *pos });
                ctx.jump(end_b);
                ctx.switch(end_b);
            }
            Stmt::Raise { name, details, pos } => {
                let nr = self.expr(ctx, name);
                let dr = self.expr(ctx, details);
                ctx.emit(Instr::RaiseErr { name_reg: nr, details_reg: dr, pos: *pos });
            }
            Stmt::TryCatch { try_body, catch_body, pos, .. } => {
                let end_b = ctx.new_block();
                let catch_b = ctx.new_block();
                let err_reg = ctx.fresh();
                ctx.emit(Instr::PushHandler { catch_block: catch_b, err_reg });
                ctx.handler_depth += 1;
                let depth_at_try = ctx.handler_depth - 1;
                self.stmts(ctx, try_body);
                if ctx.handler_depth > depth_at_try {
                    ctx.open_block();
                    ctx.emit(Instr::PopHandler);
                    ctx.handler_depth -= 1;
                }
                ctx.jump(end_b);
                ctx.switch(catch_b);
                if let Some(slot) = self.res.catch_vars.get(pos).copied() {
                    ctx.emit(Instr::DeclLocal { slot, src: err_reg });
                }
                self.stmts(ctx, catch_body);
                ctx.jump(end_b);
                ctx.switch(end_b);
            }
            Stmt::Switch { expr, cases, default, .. } => {
                let vr = self.expr(ctx, expr);
                let end_b = ctx.new_block();
                for (cv, body) in cases {
                    let case_b = ctx.new_block();
                    let next_b = ctx.new_block();
                    let cver = self.expr(ctx, cv);
                    let dst = ctx.fresh();
                    let cpos = expr_pos(cv);
                    ctx.emit(Instr::Binary { dst, op: BinOp::Eq, l: vr, r: cver, pos: cpos });
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: dst, then_b: case_b, else_b: next_b };
                    ctx.switch(case_b);
                    self.stmts(ctx, body);
                    ctx.jump(end_b);
                    ctx.switch(next_b);
                }
                match default {
                    Some(body) => self.stmts(ctx, body),
                    None => {}
                }
                ctx.jump(end_b);
                ctx.switch(end_b);
            }
            Stmt::Break(pos) => {
                match ctx.loops.last() {
                    None => {
                        let _ = pos;
                        ctx.emit(Instr::FlowErr { details: "'quebrar' fora de laço".to_string(), pos: Some(*pos) });
                    }
                    Some(l) => {
                        let (t, hd) = (l.break_block, l.handler_depth);
                        let pops = ctx.handler_depth - hd;
                        if pops > 0 { ctx.emit(Instr::PopHandlers { count: pops }); ctx.handler_depth -= pops; }
                        ctx.blocks[ctx.cur].term = Term::Jump(t);
                    }
                }
            }
            Stmt::Continue(pos) => {
                match ctx.loops.last() {
                    None => {
                        ctx.emit(Instr::FlowErr { details: "'continuar' fora de laço".to_string(), pos: Some(*pos) });
                    }
                    Some(l) => {
                        let (t, hd) = (l.continue_block, l.handler_depth);
                        let pops = ctx.handler_depth - hd;
                        if pops > 0 { ctx.emit(Instr::PopHandlers { count: pops }); ctx.handler_depth -= pops; }
                        ctx.blocks[ctx.cur].term = Term::Jump(t);
                    }
                }
            }
        }
    }

    fn lower_class_defaults(&mut self, fields: &[(String, Expr, Pos)], info: &crate::resolver::FuncInfo) -> usize {
        let id = self.funcs.len();
        self.funcs.push(IRFunction::default());
        let mut ctx = FnCtx::new(info.slots, true, info.captures.clone());
        for (field, e, fpos) in fields {
            let vr = self.expr(&mut ctx, e);
            let tr = ctx.fresh();
            ctx.emit(Instr::LoadLocal { dst: tr, slot: 0 });
            ctx.emit(Instr::MemberSet { target: tr, name: field.clone(), src: vr, pos: *fpos });
        }
        let (num_slots, num_regs) = self.finish_func(&mut ctx);
        self.funcs[id] = IRFunction {
            name: "<campos>".to_string(), file: Rc::from(""), param_count: 0, param_is_int: Vec::new(), variadic_at: None, shared_slots: computed_shared(&ctx.blocks), has_esse: true,
            num_slots, num_regs, captures: info.captures.clone(), blocks: ctx.blocks,
        };
        id
    }

    fn expr(&mut self, ctx: &mut FnCtx, expr: &Expr) -> usize {
        match expr {
            Expr::Int(n, _) => { let d = ctx.fresh(); ctx.emit(Instr::ConstInt { dst: d, val: *n }); d }
            Expr::Float(n, _) => { let d = ctx.fresh(); ctx.emit(Instr::ConstFloat { dst: d, val: *n }); d }
            Expr::Str(s, _) => { let d = ctx.fresh(); ctx.emit(Instr::ConstStr { dst: d, val: s.clone() }); d }
            Expr::Bool(b, _) => { let d = ctx.fresh(); ctx.emit(Instr::ConstBool { dst: d, val: *b }); d }
            Expr::Nulo(_) | Expr::Error { .. } => { let d = ctx.fresh(); ctx.emit(Instr::ConstNull { dst: d }); d }
            Expr::Var(name, pos) => {
                let res = self.res.vars.get(pos).copied().unwrap_or(VarRes::Global);
                self.load_res(ctx, res, name, *pos)
            }
            Expr::Super(pos) => {
                let src = if ctx.has_esse {
                    EsseSrc::Local0
                } else if let Some(idx) = ctx.captures.iter().position(|c| c == "esse") {
                    EsseSrc::Capture(idx)
                } else {
                    EsseSrc::None
                };
                let d = ctx.fresh();
                ctx.emit(Instr::LoadSuper { dst: d, pos: *pos, src });
                d
            }
            Expr::Unary { op, expr, pos } => {
                let r = self.expr(ctx, expr);
                let d = ctx.fresh();
                ctx.emit(Instr::Unary { dst: d, op: *op, src: r, pos: *pos });
                d
            }
            Expr::Binary { op, left, right, pos } => {
                if matches!(op, BinOp::And) {
                    let l = self.expr(ctx, left);
                    let result = ctx.fresh();
                    let rhs_b = ctx.new_block();
                    let falsy_b = ctx.new_block();
                    let end_b = ctx.new_block();
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: l, then_b: rhs_b, else_b: falsy_b };
                    ctx.switch(falsy_b);
                    ctx.emit(Instr::Copy { dst: result, src: l });
                    ctx.jump(end_b);
                    ctx.switch(rhs_b);
                    let r = self.expr(ctx, right);
                    ctx.emit(Instr::Copy { dst: result, src: r });
                    ctx.jump(end_b);
                    ctx.switch(end_b);
                    return result;
                }
                if matches!(op, BinOp::Or) {
                    let l = self.expr(ctx, left);
                    let result = ctx.fresh();
                    let truthy_b = ctx.new_block();
                    let rhs_b = ctx.new_block();
                    let end_b = ctx.new_block();
                    ctx.blocks[ctx.cur].term = Term::Branch { cond: l, then_b: truthy_b, else_b: rhs_b };
                    ctx.switch(truthy_b);
                    ctx.emit(Instr::Copy { dst: result, src: l });
                    ctx.jump(end_b);
                    ctx.switch(rhs_b);
                    let r = self.expr(ctx, right);
                    ctx.emit(Instr::Copy { dst: result, src: r });
                    ctx.jump(end_b);
                    ctx.switch(end_b);
                    return result;
                }
                let l = self.expr(ctx, left);
                let r = self.expr(ctx, right);
                let d = ctx.fresh();
                ctx.emit(Instr::Binary { dst: d, op: *op, l, r, pos: *pos });
                d
            }
            Expr::Assign { name, value, pos } => {
                let r = self.expr(ctx, value);
                let res = self.res.assigns.get(pos).copied().unwrap_or(VarRes::Global);
                self.store_res(ctx, res, name, r, *pos);
                let d = ctx.fresh();
                ctx.emit(Instr::Copy { dst: d, src: r });
                d
            }
            Expr::Call { callee, args, pos } => {
                if let Expr::Member { target, name, pos: mpos } = &**callee {
                    let is_map = matches!(name.as_str(), "map" | "mapear");
                    let is_filter = matches!(name.as_str(), "filtrar" | "filter");
                    // Alvo nome.de.classe/import é chamada estática, não map de lista.
                    let alvo_e_classe = matches!(&**target, Expr::Var(vn, _) if self.class_names.contains(vn));
                    if (is_map || is_filter) && !args.is_empty() && !alvo_e_classe {
                        let tr = self.expr(ctx, target);
                        let fr = self.expr(ctx, &args[0]);
                        let d = ctx.fresh();
                        ctx.emit(Instr::MapCall { dst: d, target: tr, name: name.clone(), func_arg: fr, filter: is_filter, pos: *pos });
                        return d;
                    }
                    let tr = self.expr(ctx, target);
                    let cr = ctx.fresh();
                    ctx.emit(Instr::MemberGet { dst: cr, target: tr, name: name.clone(), pos: *mpos });
                    let mut arg_regs = Vec::new();
                    for a in args { arg_regs.push(self.expr(ctx, a)); }
                    let d = ctx.fresh();
                    ctx.emit(Instr::Call { dst: d, callee: cr, args: arg_regs, pos: *pos });
                    return d;
                }
                let cr = self.expr(ctx, callee);
                let mut arg_regs = Vec::new();
                for a in args { arg_regs.push(self.expr(ctx, a)); }
                let d = ctx.fresh();
                ctx.emit(Instr::Call { dst: d, callee: cr, args: arg_regs, pos: *pos });
                d
            }
            Expr::List(items, _) => {
                let mut regs = Vec::new();
                for it in items { regs.push(self.expr(ctx, it)); }
                let d = ctx.fresh();
                ctx.emit(Instr::MakeList { dst: d, items: regs });
                d
            }
            Expr::Dict(pairs, pos) => {
                let mut rs = Vec::new();
                for (k, v) in pairs {
                    let kr = self.expr(ctx, k);
                    let vr = self.expr(ctx, v);
                    rs.push((kr, vr));
                }
                let d = ctx.fresh();
                ctx.emit(Instr::MakeDict { dst: d, pairs: rs, pos: *pos });
                d
            }
            Expr::Index { target, index, pos } => {
                let tr = self.expr(ctx, target);
                let ir = self.expr(ctx, index);
                let d = ctx.fresh();
                ctx.emit(Instr::IndexGet { dst: d, target: tr, index: ir, pos: *pos });
                d
            }
            Expr::Member { target, name, pos } => {
                let tr = self.expr(ctx, target);
                let d = ctx.fresh();
                ctx.emit(Instr::MemberGet { dst: d, target: tr, name: name.clone(), pos: *pos });
                d
            }
            Expr::Lambda { params, defaults, param_types, body, pos, .. } => {
                let info = self.res.funcs.get(pos).cloned().unwrap_or_default();
                let (fid, defs) = self.lower_callable("<lambda>", params, defaults, param_types, *pos, &info, false, CallableBody::LambdaStmt(body));
                self.make_func_instr(ctx, fid, info.capture_srcs.clone(), defs, "<lambda>")
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                let cr = self.expr(ctx, cond);
                let result = ctx.fresh();
                let tb = ctx.new_block();
                let eb = ctx.new_block();
                let end_b = ctx.new_block();
                ctx.blocks[ctx.cur].term = Term::Branch { cond: cr, then_b: tb, else_b: eb };
                ctx.switch(tb);
                let tr = self.expr(ctx, then_b);
                ctx.emit(Instr::Copy { dst: result, src: tr });
                ctx.jump(end_b);
                ctx.switch(eb);
                let er = self.expr(ctx, else_b);
                ctx.emit(Instr::Copy { dst: result, src: er });
                ctx.jump(end_b);
                ctx.switch(end_b);
                result
            }
        }
    }
}

/// Slots capturados por MakeFunc/MakeClass dentro das próprias instruções.
pub fn computed_shared(blocks: &[IRBlock]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut push_src = |s: &CaptureSrc, out: &mut Vec<u32>| {
        if let CaptureSrc::Local(slot) = s {
            if !out.contains(&(*slot as u32)) { out.push(*slot as u32); }
        }
    };
    for b in blocks {
        for i in &b.instrs {
            match i {
                Instr::MakeFunc { capture_srcs, defaults, .. } => {
                    for s in capture_srcs { push_src(s, &mut out); }
                    for d in defaults.iter().flatten() {
                        for s in &d.1 { push_src(s, &mut out); }
                    }
                }
                Instr::MakeClass { methods, defaults, .. } => {
                    for m in methods {
                        for s in &m.capture_srcs { push_src(s, &mut out); }
                        for d in m.defaults.iter().flatten() {
                            for s in &d.1 { push_src(s, &mut out); }
                        }
                    }
                    if let Some((_, srcs)) = defaults {
                        for s in srcs { push_src(s, &mut out); }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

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

// ---------- Interpretador da IR (somente para teste) ----------

type IResult = Result<Value, NebError>;

pub struct IRInterp {
    modules: Vec<Rc<IRModule>>,
    bundle: HashMap<String, String>,
    importing: Vec<String>,
    depth: usize,
    /// Modo bytecode (VM): nome do módulo -> id global da função principal.
    vm_modules: Option<HashMap<String, usize>>,
    /// Cache de membros (Stage 6): (instância, nome, classe) -> método ligado.
    member_cache: HashMap<(usize, usize, usize), Value>,
    regs_pool: Vec<Vec<Value>>,
}

struct Frame {
    regs: Vec<Value>,
    slots: Vec<Rc<RefCell<Value>>>,
    captures: Vec<Rc<RefCell<Value>>>,
    globals: Rc<RefCell<Globals>>,
    module: usize,
    file: Rc<str>,
    /// Nomes trazidos por `importar modulo` inteiro dentro desta função:
    /// vivem no ambiente local da chamada, não vazam para os globais
    /// (mesma semântica do interpretador de referência).
    overlay: HashMap<String, Value>,
    is_module_main: bool,
    shared_slots: Vec<u32>,
}

impl Frame {
    fn get(&self, r: usize) -> Value { self.regs.get(r).cloned().unwrap_or(Value::Null) }
    fn set(&mut self, r: usize, v: Value) {
        if r >= self.regs.len() { self.regs.resize(r + 1, Value::Null); }
        self.regs[r] = v;
    }
    fn slot_cell(&self, slot: usize) -> Rc<RefCell<Value>> {
        self.slots.get(slot).cloned().unwrap_or_else(|| Rc::new(RefCell::new(Value::Null)))
    }
}

pub fn builtins_globals() -> Rc<RefCell<Globals>> {
    let env = Env::new();
    install_builtins_into(&env);
    let inner = env.0.borrow();
    Rc::new(RefCell::new(Globals { vars: inner.vars.clone(), consts: inner.consts.clone() }))
}

thread_local! {
    static CURRENT_IR: Cell<*mut IRInterp> = const { Cell::new(std::ptr::null_mut()) };
}

/// Hook de `stringify` do nebrt para a IR (e, por consequência, para a VM
/// do nebforge, que roda sobre este hospedeiro): resolve `texto` entre os
/// métodos IR da classe e chama a closure ligada à instância.
fn texto_hook_ir(v: &Value) -> Option<Value> {
    let p = CURRENT_IR.with(|c| c.get());
    if p.is_null() { return None; }
    let interp = unsafe { &mut *p };
    let inst = match v { Value::Instance(i) => i.clone(), _ => return None };
    let class = inst.borrow().class.clone();
    let (mname, m) = interp.find_ir_method(&class, "texto")?;
    let clos = interp.method_closure(&mname, &m, Some(v.clone()));
    interp.call_value_ir(Value::IRClosure(clos), Vec::new(), Pos::new(0, 0), "").ok()
}

impl IRInterp {
    pub fn new(bundle: HashMap<String, String>) -> Self {
        Self { modules: Vec::new(), bundle, importing: Vec::new(), depth: 0, vm_modules: None, regs_pool: Vec::new(), member_cache: HashMap::new() }
    }

    pub fn run_compiled(&mut self, module: IRModule) -> Result<(), NebError> {
        let prev = CURRENT_IR.with(|c| { let p = c.get(); c.set(self as *mut IRInterp); p });
        nebrt::ops::set_texto_hook(Some(texto_hook_ir));
        let r = self.run_compiled_inner(module);
        CURRENT_IR.with(|c| c.set(prev));
        if prev.is_null() { nebrt::ops::set_texto_hook(None); }
        r
    }

    fn run_compiled_inner(&mut self, module: IRModule) -> Result<(), NebError> {
        self.modules.push(Rc::new(module));
        let globals = builtins_globals();
        let main = IRClosure {
            name: "<main>".to_string(), module: 0, func: 0,
            captures: Vec::new(), default_closures: Vec::new(), bound: None,
            globals: globals.clone(),
        };
        self.exec_func(&Rc::new(main), Vec::new(), Pos::new(0, 0))?;
        let principal = globals.borrow().vars.get("principal").cloned();
        if let Some(Value::IRClosure(c)) = principal {
            self.exec_func(&c, Vec::new(), Pos::new(0, 0))?;
        }
        Ok(())
    }

    /// Executa um programa decodificado do bytecode (Stage 3): pool único de
    /// funções, módulos resolvidos pela tabela `module_mains` (nome -> func principal).
    pub fn run_bytecode(&mut self, funcs: Vec<IRFunction>, main_file: String, module_mains: HashMap<String, usize>, entry_func: usize) -> Result<(), NebError> {
        let prev = CURRENT_IR.with(|c| { let p = c.get(); c.set(self as *mut IRInterp); p });
        nebrt::ops::set_texto_hook(Some(texto_hook_ir));
        let r = self.run_bytecode_inner(funcs, main_file, module_mains, entry_func);
        CURRENT_IR.with(|c| c.set(prev));
        if prev.is_null() { nebrt::ops::set_texto_hook(None); }
        r
    }

    fn run_bytecode_inner(&mut self, funcs: Vec<IRFunction>, main_file: String, module_mains: HashMap<String, usize>, entry_func: usize) -> Result<(), NebError> {
        self.modules.push(Rc::new(IRModule { file: Rc::from(main_file.as_str()), functions: funcs }));
        self.vm_modules = Some(module_mains);
        let globals = builtins_globals();
        let clos = IRClosure {
            name: "<main>".to_string(), module: 0, func: entry_func,
            captures: Vec::new(), default_closures: Vec::new(), bound: None,
            globals: globals.clone(),
        };
        self.exec_func(&Rc::new(clos), Vec::new(), Pos::new(0, 0))?;
        let principal = globals.borrow().vars.get("principal").cloned();
        if let Some(Value::IRClosure(c)) = principal {
            self.exec_func(&c, Vec::new(), Pos::new(0, 0))?;
        }
        Ok(())
    }

    fn exec_func(&mut self, closure: &IRClosure, args: Vec<Value>, pos: Pos) -> IResult {
        let module_rc = self.modules[closure.module].clone();
        let func = &module_rc.functions[closure.func];
        let file_rc: Rc<str> = if func.file.is_empty() { module_rc.file.clone() } else { func.file.clone() };
        let provided = args.len();
        if let Some(k) = func.variadic_at {
            // Variadic: exige só os parâmetros antes dele (sem padrão)
            let req_k = {
                let mut r = k;
                while r > 0 && matches!(closure.default_closures.get(r - 1), Some(Some(_))) { r -= 1; }
                r
            };
            if provided < req_k {
                return Err(NebError::runtime(format!("Função '{}' esperava {} ou mais argumento(s), recebeu {}", func.name, req_k, provided), &file_rc, Some(pos)));
            }
        } else {
            // obrigatórios = parâmetros efetivos até o último sem padrão
            let req = {
                let mut req = func.param_count;
                while req > 0 && matches!(closure.default_closures.get(req - 1), Some(Some(_))) { req -= 1; }
                req
            };
            if provided > func.param_count || provided < req {
                let esperado = if req == func.param_count { format!("{}", func.param_count) } else { format!("entre {} e {}", req, func.param_count) };
                return Err(NebError::runtime(format!("Função '{}' esperava {} argumento(s), recebeu {}", func.name, esperado, provided), &file_rc, Some(pos)));
            }
        }
        if self.depth >= MAX_DEPTH {
            return Err(NebError::runtime("Limite de recursão excedido", &file_rc, Some(pos)));
        }
        self.depth += 1;
        let r = self.exec_frame(func, closure, args, &file_rc, pos);
        self.depth -= 1;
        r
    }

    fn exec_frame(&mut self, func: &IRFunction, closure: &IRClosure, args: Vec<Value>, file: &Rc<str>, pos: Pos) -> IResult {
        let mut slots: Vec<Rc<RefCell<Value>>> = (0..func.num_slots).map(|_| Rc::new(RefCell::new(Value::Null))).collect();
        let offset = if func.has_esse { 1usize } else { 0usize };
        if func.has_esse {
            if let Some(b) = &closure.bound {
                if !slots.is_empty() { *slots[0].borrow_mut() = b.clone(); }
            }
        }
        let given = args.len();
        let mut it = args.into_iter();
        for i in 0..func.param_count {
            let slot = offset + i;
            if slot >= slots.len() { slots.resize(slot + 1, Rc::new(RefCell::new(Value::Null))); }
            let v = if func.variadic_at == Some(i) {
                // parâmetro variadic: lista com todos os argumentos restantes
                let rest: Vec<Value> = it.by_ref().collect();
                Value::List(Rc::new(RefCell::new(rest)))
            } else if i < given {
                it.next().unwrap()
            } else if let Some(Some(dc)) = closure.default_closures.get(i) {
                self.exec_func(dc, Vec::new(), pos)?
            } else {
                Value::Null
            };
            if func.param_is_int.get(i) == Some(&true) && !matches!(v, Value::Int(_)) {
                return Err(NebError::runtime(format!("argumento {} de '{}' esperado inteiro", i + 1, func.name), file, Some(pos)));
            }
            *slots[slot].borrow_mut() = v;
        }
        let mut regs = self.regs_pool.pop().unwrap_or_default();
        regs.clear();
        regs.resize(func.num_regs.max(1), Value::Null);
        let mut fr = Frame {
            regs,
            slots,
            captures: closure.captures.clone(),
            globals: closure.globals.clone(),
            module: closure.module,
            file: file.clone(),
            overlay: HashMap::new(),
            is_module_main: func.name == "<main>",
            shared_slots: func.shared_slots.clone(),
        };
        let result = self.exec_loop(&mut fr, func, file);
        self.regs_pool.push(fr.regs);
        result
    }

    fn exec_loop(&mut self, fr: &mut Frame, func: &IRFunction, file: &str) -> IResult {
        let mut handlers: Vec<(usize, usize)> = Vec::new();
        let mut cur_block = 0usize;
        let mut pc = 0usize;
        loop {
            if pc < func.blocks[cur_block].instrs.len() {
                let instr = &func.blocks[cur_block].instrs[pc];
                pc += 1;
                match self.step(fr, instr, &mut handlers, file) {
                    Ok(()) => continue,
                    Err(e) => {
                        if let Some((cb, err_reg)) = handlers.pop() {
                            let v = error_to_value(&e);
                            fr.set(err_reg, v);
                            cur_block = cb;
                            pc = 0;
                            continue;
                        }
                        return Err(e);
                    }
                }
            } else {
                match &func.blocks[cur_block].term {
                    Term::Jump(t) => { cur_block = *t; pc = 0; }
                    Term::Branch { cond, then_b, else_b } => {
                        cur_block = if fr.get(*cond).truthy() { *then_b } else { *else_b };
                        pc = 0;
                    }
                    Term::Return(r) => return Ok(fr.get(*r)),
                    Term::Unreachable => return Ok(Value::Null),
                }
            }
        }
    }

    fn capture_cells(&self, fr: &Frame, srcs: &[CaptureSrc]) -> Vec<Rc<RefCell<Value>>> {
        srcs.iter().map(|s| match s {
            CaptureSrc::Local(slot) => fr.slot_cell(*slot),
            CaptureSrc::Capture(idx) => fr.captures.get(*idx).cloned().unwrap_or_else(|| Rc::new(RefCell::new(Value::Null))),
        }).collect()
    }

    fn build_default_closures(&self, fr: &Frame, defs: &[Option<(usize, Vec<CaptureSrc>)>]) -> Vec<Option<Rc<IRClosure>>> {
        defs.iter().map(|d| d.as_ref().map(|(fid, srcs)| {
            Rc::new(IRClosure {
                name: "<padrao>".to_string(),
                module: fr.module, func: *fid,
                captures: self.capture_cells(fr, srcs),
                default_closures: Vec::new(), bound: None,
                globals: fr.globals.clone(),
            })
        })).collect()
    }

    fn find_ir_method(&self, class: &Rc<Class>, name: &str) -> Option<(String, IRMethodRef)> {
        if let Some(m) = class.ir_methods.get(name) { return Some((name.to_string(), m.clone())); }
        if let Some(p) = &class.parent { return self.find_ir_method(p, name); }
        None
    }

    fn method_closure(&self, name: &str, m: &IRMethodRef, bound: Option<Value>) -> Rc<IRClosure> {
        Rc::new(IRClosure {
            name: name.to_string(), module: m.module, func: m.func,
            captures: m.captures.clone(), default_closures: m.default_closures.clone(),
            bound, globals: m.globals.clone(),
        })
    }

    fn instantiate(&mut self, class: &Rc<Class>, args: Vec<Value>, pos: Pos, file: &str) -> IResult {
        let inst = Rc::new(RefCell::new(Instance { class: class.clone(), fields: HashMap::new() }));
        let inst_val = Value::Instance(inst.clone());
        // cadeias de padrões: da classe mais antiga para a mais nova
        let mut chain: Vec<Rc<Class>> = Vec::new();
        let mut cur = Some(class.clone());
        while let Some(c) = cur { cur = c.parent.clone(); chain.push(c); }
        for c in chain.iter().rev() {
            if let Some(m) = c.ir_methods.get("__defaults__") {
                let clos = self.method_closure("__defaults__", m, Some(inst_val.clone()));
                self.exec_func(&clos, Vec::new(), pos)?;
            }
        }
        if let Some((cname, m)) = self.find_ir_method(class, "construtor").or_else(|| self.find_ir_method(class, "principal")) {
            let clos = self.method_closure(&cname, &m, Some(inst_val.clone()));
            self.exec_func(&clos, args, pos)?;
        } else if !args.is_empty() {
            return Err(NebError::runtime(format!("A classe '{}' não aceita argumentos no construtor", class.name), file, Some(pos)));
        }
        Ok(inst_val)
    }

    pub fn call_value_ir(&mut self, cal: Value, args: Vec<Value>, pos: Pos, file: &str) -> IResult {
        match cal {
            Value::IRClosure(c) => self.exec_func(&c, args, pos),
            Value::Native(f) => f(args).map_err(|e| e.to_neb_error(file, Some(pos))),
            Value::Class(cls) => self.instantiate(&cls, args, pos, file),
            _ => Err(NebError::runtime("Tentativa de chamar um valor que não é função", file, Some(pos))),
        }
    }

    fn ir_member_get(&mut self, target: Value, name: &str, pos: Pos, file: &str) -> IResult {
        match &target {
            Value::SuperInst(inst, parent) => {
                let key = (Rc::as_ptr(&inst) as usize, name.as_ptr() as usize, Rc::as_ptr(parent) as usize);
                if let Some(v) = self.member_cache.get(&key) { return Ok(v.clone()); }
                if let Some((mname, m)) = self.find_ir_method(parent, name) {
                    let clos = self.method_closure(&mname, &m, Some(Value::Instance(inst.clone())));
                    let v = Value::IRClosure(clos);
                    self.member_cache.insert(key, v.clone());
                    return Ok(v);
                }
                member_get_value(target, name, pos, file)
            }
            Value::Instance(inst) => {
                if let Some(v) = inst.borrow().fields.get(name).cloned() { return Ok(v); }
                let class = inst.borrow().class.clone();
                let key = (Rc::as_ptr(&inst) as usize, name.as_ptr() as usize, Rc::as_ptr(&class) as usize);
                if let Some(v) = self.member_cache.get(&key) { return Ok(v.clone()); }
                if let Some((mname, m)) = self.find_ir_method(&class, name) {
                    let clos = self.method_closure(&mname, &m, Some(Value::Instance(inst.clone())));
                    let v = Value::IRClosure(clos);
                    self.member_cache.insert(key, v.clone());
                    return Ok(v);
                }
                member_get_value(target, name, pos, file)
            }
            _ => member_get_value(target, name, pos, file),
        }
    }

    fn exec_import_ir(&mut self, fr: &mut Frame, names: &[String], module: &str, alias: Option<&str>, targets: &[(String, DeclRes)], pos: Pos) -> Result<(), NebError> {
        if self.vm_modules.is_some() {
            return self.exec_import_vm(fr, names, module, alias, targets, pos);
        }
        let file = fr.file.clone();
        let (path_str, src) = if let Some(src) = self.bundle.get(module) {
            (format!("{}.neb", module), src.clone())
        } else {
            locate_module(&file, module)
                .ok_or_else(|| NebError::runtime(format!("Módulo '{}' não encontrado", module), &file, Some(pos)))?
        };
        if self.importing.contains(&path_str) {
            return Err(NebError::runtime(format!("Importação circular do módulo '{}'", module), &file, Some(pos)));
        }
        let toks = crate::lexer::Lexer::new(&path_str, &src).tokenize()?;
        let ast = crate::parser::Parser::new_with_file(toks, &path_str).parse()?;
        let ast: Vec<Stmt> = ast.into_iter().filter(|st| match st {
            Stmt::FuncDef { .. } | Stmt::ClassDef { .. } | Stmt::EnumDecl { .. } | Stmt::Import { .. } => true,
            Stmt::Decl { value, .. } => is_pure(value),
            _ => false,
        }).collect();
        let compiled = compile_ast(&ast, &path_str)?;
        self.modules.push(Rc::new(compiled));
        let midx = self.modules.len() - 1;
        let mod_globals = builtins_globals();
        let clos = IRClosure {
            name: "<main>".to_string(), module: midx, func: 0,
            captures: Vec::new(), default_closures: Vec::new(), bound: None,
            globals: mod_globals.clone(),
        };
        self.importing.push(path_str.clone());
        let prev_file = fr.file.clone();
        let _ = prev_file;
        let res = self.exec_func(&Rc::new(clos), Vec::new(), pos);
        self.importing.pop();
        res?;
        let exports = mod_globals.borrow().vars.clone();
        self.apply_exports(fr, exports, names, module, alias, targets, pos)
    }

    fn apply_exports(&mut self, fr: &mut Frame, exports: HashMap<String, Value>, names: &[String], module: &str, alias: Option<&str>, targets: &[(String, DeclRes)], pos: Pos) -> Result<(), NebError> {
        let file = fr.file.clone();
        let store = |fr: &mut Frame, res: DeclRes, value: Value| {
            match res {
                DeclRes::Local(slot) => {
                    if slot < fr.slots.len() { *fr.slots[slot].borrow_mut() = value; }
                }
                DeclRes::Global => { /* nome resolvido pelo chamador */ }
            }
        };

        if let Some(alias_name) = alias {
            let exp: HashMap<String, Value> = exports.into_iter().filter(|(k, _)| !k.starts_with('_')).collect();
            let v = Value::Module(Rc::new(Module { name: module.to_string(), exports: exp }));
            match targets.first() {
                Some((_, DeclRes::Local(slot))) => { if *slot < fr.slots.len() { *fr.slots[*slot].borrow_mut() = v; } }
                Some((tname, DeclRes::Global)) => { fr.globals.borrow_mut().vars.insert(tname.clone(), v); }
                None => { fr.globals.borrow_mut().vars.insert(alias_name.to_string(), v); }
            }
        } else if names.is_empty() {
            // No nível superior do módulo os nomes vão para os globais; dentro
            // de uma função, ficam no ambiente local da chamada (overlay).
            if fr.is_module_main {
                for (k, v) in exports { if !k.starts_with('_') { fr.globals.borrow_mut().vars.insert(k, v); } }
            } else {
                for (k, v) in exports { if !k.starts_with('_') { fr.overlay.insert(k, v); } }
            }
        } else {
            for (name, target) in targets {
                if name.starts_with('_') {
                    return Err(NebError::runtime(format!("'{}' é privado no módulo '{}'", name, module), &file, Some(pos)));
                }
                let v = exports.get(name).cloned()
                    .ok_or_else(|| NebError::runtime(format!("'{}' não existe no módulo '{}'", name, module), &file, Some(pos)))?;
                match target {
                    DeclRes::Local(_) => store(fr, *target, v),
                    DeclRes::Global => { fr.globals.borrow_mut().vars.insert(name.clone(), v); }
                }
            }
        }
        Ok(())
    }

    fn exec_import_vm(&mut self, fr: &mut Frame, names: &[String], module: &str, alias: Option<&str>, targets: &[(String, DeclRes)], pos: Pos) -> Result<(), NebError> {
        let file = fr.file.clone();
        let main_func = self.vm_modules.as_ref().and_then(|m| m.get(module).copied())
            .ok_or_else(|| NebError::runtime(format!("Módulo '{}' não encontrado", module), &file, Some(pos)))?;
        if self.importing.contains(&module.to_string()) {
            return Err(NebError::runtime(format!("Importação circular do módulo '{}'", module), &file, Some(pos)));
        }
        let mod_globals = builtins_globals();
        let clos = IRClosure {
            name: "<main>".to_string(), module: 0, func: main_func,
            captures: Vec::new(), default_closures: Vec::new(), bound: None,
            globals: mod_globals.clone(),
        };
        self.importing.push(module.to_string());
        let res = self.exec_func(&Rc::new(clos), Vec::new(), pos);
        self.importing.pop();
        res?;
        let exports = mod_globals.borrow().vars.clone();
        self.apply_exports(fr, exports, names, module, alias, targets, pos)
    }

    fn step(&mut self, fr: &mut Frame, instr: &Instr, handlers: &mut Vec<(usize, usize)>, file: &str) -> Result<(), NebError> {
        match instr {
            Instr::ConstInt { dst, val } => fr.set(*dst, Value::Int(*val)),
            Instr::ConstFloat { dst, val } => fr.set(*dst, Value::Float(*val)),
            Instr::ConstStr { dst, val } => fr.set(*dst, Value::Str(val.clone())),
            Instr::ConstBool { dst, val } => fr.set(*dst, Value::Bool(*val)),
            Instr::ConstNull { dst } => fr.set(*dst, Value::Null),
            Instr::Copy { dst, src } => { let v = fr.get(*src); fr.set(*dst, v); }
            Instr::LoadLocal { dst, slot } => { let v = if *slot < fr.slots.len() { fr.slots[*slot].borrow().clone() } else { Value::Null }; fr.set(*dst, v); }
            Instr::StoreLocal { slot, src } => { let v = fr.get(*src); if *slot < fr.slots.len() { *fr.slots[*slot].borrow_mut() = v; } }
            Instr::DeclLocal { slot, src } => {
                let v = fr.get(*src);
                if *slot < fr.slots.len() {
                    if fr.shared_slots.contains(&(*slot as u32)) {
                        fr.slots[*slot] = Rc::new(RefCell::new(v));
                    } else if let Some(cell) = fr.slots.get(*slot) {
                        *cell.borrow_mut() = v;
                    }
                }
            }
            Instr::LoadCapture { dst, idx } => {
                let v = fr.captures.get(*idx).map(|c| c.borrow().clone()).unwrap_or(Value::Null);
                fr.set(*dst, v);
            }
            Instr::StoreCapture { idx, src } => {
                let v = fr.get(*src);
                if let Some(c) = fr.captures.get(*idx) { *c.borrow_mut() = v; }
            }
            Instr::LoadGlobal { dst, name, pos } => {
                let v = match fr.overlay.get(name) {
                    Some(v) => Some(v.clone()),
                    None => fr.globals.borrow().vars.get(name).cloned(),
                };
                let v = v.ok_or_else(|| NebError::name_err(format!("Nome '{}' não está definido: declare a variável antes de usar (ex.: declarar {} = ...)", name, name), &file, Some(*pos)))?;
                fr.set(*dst, v);
            }
            Instr::StoreGlobal { name, src, pos } => {
                let v = fr.get(*src);
                if fr.overlay.contains_key(name) {
                    fr.overlay.insert(name.clone(), v);
                } else {
                    let mut g = fr.globals.borrow_mut();
                    if g.consts.contains(name) {
                        return Err(NebError::runtime(format!("Não é possível reatribuir a constante '{}'", name), &file, Some(*pos)));
                    }
                    g.vars.insert(name.clone(), v);
                }
            }
            Instr::DeclGlobal { name, src, constant } => {
                let v = fr.get(*src);
                let mut g = fr.globals.borrow_mut();
                g.vars.insert(name.clone(), v);
                if *constant { g.consts.insert(name.clone()); } else { g.consts.remove(name); }
            }
            Instr::LoadSuper { dst, pos, src } => {
                let esse = match src {
                    EsseSrc::Local0 => fr.slot_cell(0).borrow().clone(),
                    EsseSrc::Capture(i) => fr.captures.get(*i).map(|c| c.borrow().clone()).unwrap_or(Value::Null),
                    EsseSrc::None => Value::Null,
                };
                match esse {
                    Value::Instance(inst) => {
                        let parent = inst.borrow().class.parent.clone()
                            .ok_or_else(|| NebError::runtime("'super' usado fora de classe com herança", &file, Some(*pos)))?;
                        fr.set(*dst, Value::SuperInst(inst, parent));
                    }
                    _ => return Err(NebError::runtime("'super' só pode ser usado em método de instância", &file, Some(*pos))),
                }
            }
            Instr::Binary { dst, op, l, r, pos } => {
                let lv = fr.get(*l); let rv = fr.get(*r);
                // Caminho rápido inteiro (Stage 6): mesmo comportamento de binop_values.
                let fast: Option<IResult> = match (op, &lv, &rv) {
                    (BinOp::Add, Value::Int(a), Value::Int(b)) => Some(a.checked_add(*b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(*pos)))),
                    (BinOp::Sub, Value::Int(a), Value::Int(b)) => Some(a.checked_sub(*b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(*pos)))),
                    (BinOp::Mul, Value::Int(a), Value::Int(b)) => Some(a.checked_mul(*b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(*pos)))),
                    (BinOp::Div, Value::Int(a), Value::Int(b)) => Some(if *b == 0 { Err(NebError::runtime("Divisão por zero", file, Some(*pos))) } else { Ok(Value::Float(*a as f64 / *b as f64)) }),
                    (BinOp::Mod, Value::Int(a), Value::Int(b)) => Some(if *b == 0 { Err(NebError::runtime("Divisão por zero", file, Some(*pos))) } else { Ok(Value::Int(a.wrapping_rem(*b))) }),
                    (BinOp::Eq, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a == b))),
                    (BinOp::Ne, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a != b))),
                    (BinOp::Lt, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a < b))),
                    (BinOp::Gt, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a > b))),
                    (BinOp::LtEq, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a <= b))),
                    (BinOp::GtEq, Value::Int(a), Value::Int(b)) => Some(Ok(Value::Bool(a >= b))),
                    _ => None,
                };
                let v = match fast {
                    Some(r) => r?,
                    None => binop_values(*op, lv, rv, *pos, file)?,
                };
                fr.set(*dst, v);
            }
            Instr::Unary { dst, op, src, pos } => {
                let v = fr.get(*src);
                let out = match op {
                    UnOp::Neg => match v {
                        Value::Int(n) => n.checked_neg().map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", &file, Some(*pos)))?,
                        Value::Float(n) => Value::Float(-n),
                        _ => return Err(NebError::runtime("Negação numérica inválida", &file, Some(*pos))),
                    },
                    UnOp::Not => Value::Bool(!v.truthy()),
                };
                fr.set(*dst, out);
            }
            Instr::IndexGet { dst, target, index, pos } => {
                let t = fr.get(*target); let idx = fr.get(*index);
                let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
                let v = match (t, idx) {
                    (Value::List(l), Value::Int(i)) => {
                        let list = l.borrow();
                        let ix = if i < 0 { (list.len() as i64 + i) as usize } else { i as usize };
                        list.get(ix).cloned().ok_or_else(|| NebError::runtime(if list.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", list.len(), list.len() as i64 - 1) }, &file, Some(*pos)))?
                    }
                    (Value::Str(s), Value::Int(i)) => {
                        let chars: Vec<char> = s.chars().collect();
                        let ix = if i < 0 { (chars.len() as i64 + i) as usize } else { i as usize };
                        chars.get(ix).map(|c| Value::Str(c.to_string())).ok_or_else(|| NebError::runtime(if chars.is_empty() { "Índice fora do intervalo: o texto está vazio".to_string() } else { format!("Índice {i} fora do intervalo: o texto tem {} caracteres (índices válidos de 0 a {})", chars.len(), chars.len() as i64 - 1) }, &file, Some(*pos)))?
                    }
                    (Value::Dict(d), key) => {
                        match d.borrow().get(&key) {
                            Ok(Some(v)) => v,
                            Ok(None) => return Err(NebError::runtime(format!("Chave '{}' não encontrada neste dicionário: confira a grafia da chave", key), &file, Some(*pos))),
                            Err(m) => return Err(NebError::runtime(m, &file, Some(*pos))),
                        }
                    }
                    _ => return Err(NebError::runtime(format!("Índice inválido: não dá para indexar {ta} com {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), &file, Some(*pos))),
                };
                fr.set(*dst, v);
            }
            Instr::MemberGet { dst, target, name, pos } => {
                let t = fr.get(*target);
                let v = self.ir_member_get(t, name, *pos, &file)?;
                fr.set(*dst, v);
            }
            Instr::MemberSet { target, name, src, pos } => {
                let t = fr.get(*target); let v = fr.get(*src);
                match t {
                    Value::Instance(inst) => { inst.borrow_mut().fields.insert(name.clone(), v); }
                    Value::Dict(dict) => {
                        dict.borrow_mut().set(Value::Str(name.clone()), v)
                            .map_err(|m| NebError::runtime(m, &file, Some(*pos)))?;
                    }
                    _ => return Err(NebError::runtime("Atribuição de membro só é suportada em instâncias", &file, Some(*pos))),
                }
            }
            Instr::IndexSet { target, index, src, pos } => {
                let t = fr.get(*target); let idx = fr.get(*index); let v = fr.get(*src);
                let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
                match (t, idx) {
                    (Value::List(list), Value::Int(i)) => {
                        let mut l = list.borrow_mut();
                        let ix = if i < 0 { (l.len() as i64 + i) as usize } else { i as usize };
                        if ix >= l.len() { return Err(NebError::runtime(if l.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", l.len(), l.len() as i64 - 1) }, &file, Some(*pos))); }
                        l[ix] = v;
                    }
                    (Value::Dict(dict), key) => {
                        dict.borrow_mut().set(key, v)
                            .map_err(|m| NebError::runtime(m, &file, Some(*pos)))?;
                    }
                    _ => return Err(NebError::runtime(format!("Atribuição por índice inválida: não dá para atribuir em {ta} com índice {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), &file, Some(*pos))),
                }
            }
            Instr::MakeList { dst, items } => {
                let vals: Vec<Value> = items.iter().map(|r| fr.get(*r)).collect();
                fr.set(*dst, Value::List(Rc::new(RefCell::new(vals))));
            }
            Instr::MakeDict { dst, pairs, pos } => {
                let mut d = DictVal::new();
                for (kr, vr) in pairs {
                    let k = fr.get(*kr); let v = fr.get(*vr);
                    d.set(k, v).map_err(|m| NebError::runtime(m, &file, Some(*pos)))?;
                }
                fr.set(*dst, Value::Dict(Rc::new(RefCell::new(d))));
            }
            Instr::MakeFunc { dst, func, capture_srcs, defaults, name } => {
                let clos = Rc::new(IRClosure {
                    name: name.clone(), module: fr.module, func: *func,
                    captures: self.capture_cells(fr, capture_srcs),
                    default_closures: self.build_default_closures(fr, defaults),
                    bound: None, globals: fr.globals.clone(),
                });
                fr.set(*dst, Value::IRClosure(clos));
            }
            Instr::Call { dst, callee, args, pos } => {
                let cal = fr.get(*callee);
                let argv: Vec<Value> = args.iter().map(|r| fr.get(*r)).collect();
                let v = self.call_value_ir(cal, argv, *pos, &file)?;
                fr.set(*dst, v);
            }
            Instr::MapCall { dst, target, name, func_arg, filter, pos } => {
                let t = fr.get(*target);
                let fv = fr.get(*func_arg);
                let v = if let Value::List(list) = &t {
                    let items: Vec<Value> = list.borrow().iter().cloned().collect();
                    let mut out = Vec::new();
                    for item in items {
                        let r = self.call_value_ir(fv.clone(), vec![item.clone()], *pos, &file)?;
                        if *filter { if r.truthy() { out.push(item); } } else { out.push(r); }
                    }
                    // Forma com ponto muta o receptor e o devolve
                    *list.borrow_mut() = out;
                    Value::List(list.clone())
                } else {
                    let cal = self.ir_member_get(t, name, *pos, &file)?;
                    self.call_value_ir(cal, vec![fv], *pos, &file)?
                };
                fr.set(*dst, v);
            }
            Instr::MakeClass { dst, name, parent_name, parent_reg, methods, defaults, pos } => {
                let parent = match (parent_name, parent_reg) {
                    (Some(pname), Some(pr)) => {
                        match fr.get(*pr) {
                            Value::Class(c) => Some(c),
                            _ => return Err(NebError::name_err(format!("Superclasse '{}' não encontrada", pname), &file, Some(*pos))),
                        }
                    }
                    _ => None,
                };
                let mut ir_methods: HashMap<String, IRMethodRef> = HashMap::new();
                for m in methods {
                    ir_methods.insert(m.name.clone(), IRMethodRef {
                        module: fr.module, func: m.func,
                        captures: self.capture_cells(fr, &m.capture_srcs),
                        default_closures: self.build_default_closures(fr, &m.defaults),
                        globals: fr.globals.clone(),
                    });
                }
                if let Some((fid, srcs)) = defaults {
                    ir_methods.insert("__defaults__".to_string(), IRMethodRef {
                        module: fr.module, func: *fid,
                        captures: self.capture_cells(fr, srcs),
                        default_closures: Vec::new(), globals: fr.globals.clone(),
                    });
                }
                let cls = Rc::new(Class {
                    name: name.clone(), parent,
                    methods: HashMap::new(), ir_methods, native_methods: HashMap::new(),
                });
                fr.set(*dst, Value::Class(cls));
            }
            Instr::Import { names, module, alias, targets, pos } => {
                self.exec_import_ir(fr, names, module, alias.as_deref(), targets, *pos)?;
            }
            Instr::PushHandler { catch_block, err_reg } => {
                handlers.push((*catch_block, *err_reg));
            }
            Instr::PopHandler => { handlers.pop(); }
            Instr::PopHandlers { count } => {
                let n = (*count).min(handlers.len());
                handlers.truncate(handlers.len() - n);
            }
            Instr::RaiseErr { name_reg, details_reg, pos } => {
                let n = format!("{}", fr.get(*name_reg));
                let d = format!("{}", fr.get(*details_reg));
                return Err(NebError::new(&n, d, &file, Some(*pos)));
            }
            Instr::FlowErr { details, pos } => {
                return Err(NebError::runtime(details.clone(), &file, *pos));
            }
            Instr::IterInit { items_slot, idx_slot, src } => {
                let v = fr.get(*src);
                let items: Vec<Value> = match v {
                    Value::List(l) => l.borrow().clone(),
                    Value::Str(s) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
                    Value::Dict(d) => d.borrow().keys(),
                    _ => return Err(NebError::runtime("Valor não é iterável no 'para cada'", &file, None)),
                };
                *fr.slot_cell(*items_slot).borrow_mut() = Value::List(Rc::new(RefCell::new(items)));
                *fr.slot_cell(*idx_slot).borrow_mut() = Value::Int(0);
            }
            Instr::IterAdvance { dst, item_slot, items_slot, idx_slot } => {
                let idx = match fr.slot_cell(*idx_slot).borrow().clone() { Value::Int(n) => n, _ => 0 };
                let item = if idx >= 0 {
                    let cell = fr.slot_cell(*items_slot);
                    let b = cell.borrow();
                    match &*b {
                        Value::List(l) => l.borrow().get(idx as usize).cloned(),
                        _ => None,
                    }
                } else { None };
                if let Some(item) = item {
                    fr.slots[*item_slot] = Rc::new(RefCell::new(item));
                    *fr.slot_cell(*idx_slot).borrow_mut() = Value::Int(idx + 1);
                    fr.set(*dst, Value::Bool(true));
                } else {
                    fr.set(*dst, Value::Bool(false));
                }
            }
        }
        Ok(())
    }
}

// ---------- Dump legível ----------

pub fn dump_module(m: &IRModule) -> String {
    let mut out = String::new();
    out.push_str(&format!("modulo {}\n", m.file));
    for (i, f) in m.functions.iter().enumerate() {
        out.push_str(&format!("\nfuncao {}#{} (params={}, esse={}, slots={}, regs={}, capturas={:?})\n",
            f.name, i, f.param_count, f.has_esse, f.num_slots, f.num_regs, f.captures));
        for (bi, b) in f.blocks.iter().enumerate() {
            out.push_str(&format!("  bloco {}:\n", bi));
            for ins in &b.instrs {
                out.push_str(&format!("    {}\n", dump_instr(ins)));
            }
            out.push_str(&format!("    -> {}\n", dump_term(&b.term)));
        }
    }
    out
}

fn dump_term(t: &Term) -> String {
    match t {
        Term::Jump(b) => format!("salta {}", b),
        Term::Branch { cond, then_b, else_b } => format!("se r{} entao {} senao {}", cond, then_b, else_b),
        Term::Return(r) => format!("retorna r{}", r),
        Term::Unreachable => "(inalcancavel)".to_string(),
    }
}

fn dump_srcs(srcs: &[CaptureSrc]) -> String {
    let parts: Vec<String> = srcs.iter().map(|s| match s { CaptureSrc::Local(n) => format!("L{}", n), CaptureSrc::Capture(n) => format!("C{}", n) }).collect();
    format!("[{}]", parts.join(", "))
}

fn dump_instr(i: &Instr) -> String {
    match i {
        Instr::ConstInt { dst, val } => format!("r{} = {}", dst, val),
        Instr::ConstFloat { dst, val } => format!("r{} = {}", dst, val),
        Instr::ConstStr { dst, val } => format!("r{} = {:?}", dst, val),
        Instr::ConstBool { dst, val } => format!("r{} = {}", dst, val),
        Instr::ConstNull { dst } => format!("r{} = nulo", dst),
        Instr::Copy { dst, src } => format!("r{} = r{}", dst, src),
        Instr::LoadLocal { dst, slot } => format!("r{} = local[{}]", dst, slot),
        Instr::StoreLocal { slot, src } => format!("local[{}] = r{}", slot, src),
        Instr::DeclLocal { slot, src } => format!("decl local[{}] = r{}", slot, src),
        Instr::LoadCapture { dst, idx } => format!("r{} = captura[{}]", dst, idx),
        Instr::StoreCapture { idx, src } => format!("captura[{}] = r{}", idx, src),
        Instr::LoadGlobal { dst, name, .. } => format!("r{} = global {:?}", dst, name),
        Instr::StoreGlobal { name, src, .. } => format!("global {:?} = r{}", name, src),
        Instr::DeclGlobal { name, src, constant } => format!("decl global {:?}{} = r{}", name, if *constant { " (constante)" } else { "" }, src),
        Instr::LoadSuper { dst, src, .. } => format!("r{} = super {:?}", dst, src),
        Instr::Binary { dst, op, l, r, .. } => format!("r{} = r{} {:?} r{}", dst, l, op, r),
        Instr::Unary { dst, op, src, .. } => format!("r{} = {:?} r{}", dst, op, src),
        Instr::IndexGet { dst, target, index, .. } => format!("r{} = r{}[r{}]", dst, target, index),
        Instr::MemberGet { dst, target, name, .. } => format!("r{} = r{}.{}", dst, target, name),
        Instr::MemberSet { target, name, src, .. } => format!("r{}.{} = r{}", target, name, src),
        Instr::IndexSet { target, index, src, .. } => format!("r{}[r{}] = r{}", target, index, src),
        Instr::MakeList { dst, items } => format!("r{} = lista {:?}", dst, items),
        Instr::MakeDict { dst, pairs, .. } => format!("r{} = dict {:?}", dst, pairs),
        Instr::MakeFunc { dst, func, capture_srcs, name, .. } => format!("r{} = funcao {}#{} captura {}", dst, name, func, dump_srcs(capture_srcs)),
        Instr::Call { dst, callee, args, .. } => format!("r{} = chamar r{}({:?})", dst, callee, args),
        Instr::MapCall { dst, target, name, func_arg, filter, .. } => format!("r{} = r{}.{} r{} (filtro={})", dst, target, name, func_arg, filter),
        Instr::MakeClass { dst, name, methods, .. } => format!("r{} = classe {} {:?}", dst, name, methods.iter().map(|m| m.name.clone()).collect::<Vec<_>>()),
        Instr::Import { names, module, alias, .. } => format!("importar {} de {} alias={:?}", names.join(","), module, alias),
        Instr::PushHandler { catch_block, err_reg } => format!("empurrar tratador bloco {} -> r{}", catch_block, err_reg),
        Instr::PopHandler => "desempurrar tratador".to_string(),
        Instr::PopHandlers { count } => format!("desempurrar {} tratadores", count),
        Instr::RaiseErr { name_reg, details_reg, .. } => format!("levantar r{} r{}", name_reg, details_reg),
        Instr::FlowErr { details, .. } => format!("erro {:?}", details),
        Instr::IterInit { items_slot, idx_slot, src } => format!("iter.iniciar itens=slot{} idx=slot{} de r{}", items_slot, idx_slot, src),
        Instr::IterAdvance { dst, item_slot, items_slot, idx_slot } => format!("r{} = iter.avancar item=slot{} itens=slot{} idx=slot{}", dst, item_slot, items_slot, idx_slot),
    }
}
