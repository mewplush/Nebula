//! Bytecode (Stage 3): codificação binária compacta da IR.
//!
//! Um programa é um conjunto de módulos; as funções de todos os módulos são
//! achatadas num pool único e os ids referenciados por `MakeFunc`/`MakeClass`
//! são remapeados para ids globais na codificação. Cada função guarda o
//! arquivo de origem para as mensagens de erro continuarem posicionadas.
//!
//! Formato:
//!   "NEBVM1" | u32 n_modulos | por módulo: str nome, str arquivo, u32 n_funcs,
//!   por função: str nome, u8 tem_esse, u32 params, u32 slots, u32 regs,
//!   u32 n_capturas + strs, u32 n_blocos; por bloco: u32 n_instrs, instrs, termo.

use std::collections::HashMap;
use crate::ast::{BinOp, UnOp};
use crate::error::{NebError, Pos};
use crate::ir::{EsseSrc, Instr, IRFunction, IRModule, IRInterp, MakeMethod, Term};
use crate::resolver::{CaptureSrc, DeclRes};

pub struct Program {
    pub funcs: Vec<IRFunction>,
    pub module_mains: HashMap<String, usize>,
    pub entry: usize,
    pub main_file: String,
}

pub(crate) struct W { pub(crate) buf: Vec<u8> }

impl W {
    pub(crate) fn u8(&mut self, v: u8) { self.buf.push(v); }
    pub(crate) fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn i64(&mut self, v: i64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub(crate) fn f64(&mut self, v: f64) { self.buf.extend_from_slice(&v.to_bits().to_le_bytes()); }
    pub(crate) fn s(&mut self, v: &str) {
        self.u32(v.len() as u32);
        self.buf.extend_from_slice(v.as_bytes());
    }
    pub(crate) fn pos(&mut self, p: Pos) { self.u32(p.line as u32); self.u32(p.col as u32); }
    pub(crate) fn captures(&mut self, srcs: &[CaptureSrc]) {
        self.u32(srcs.len() as u32);
        for s in srcs {
            match s {
                CaptureSrc::Local(n) => { self.u8(0); self.u32(*n as u32); }
                CaptureSrc::Capture(n) => { self.u8(1); self.u32(*n as u32); }
            }
        }
    }
    pub(crate) fn defaults(&mut self, defs: &[Option<(usize, Vec<CaptureSrc>)>], offset: usize) {
        self.u32(defs.len() as u32);
        for d in defs {
            match d {
                Some((fid, srcs)) => { self.u8(1); self.u32((fid + offset) as u32); self.captures(srcs); }
                None => self.u8(0),
            }
        }
    }
}

fn binop_code(op: &BinOp) -> u8 {
    match op {
        BinOp::Add => 0, BinOp::Sub => 1, BinOp::Mul => 2, BinOp::Div => 3,
        BinOp::Mod => 4, BinOp::Pow => 5, BinOp::Eq => 6, BinOp::Ne => 7,
        BinOp::Lt => 8, BinOp::Gt => 9, BinOp::LtEq => 10, BinOp::GtEq => 11,
        BinOp::And => 12, BinOp::Or => 13, BinOp::In => 14,
    }
}

fn binop_from(code: u8) -> Result<BinOp, String> {
    Ok(match code {
        0 => BinOp::Add, 1 => BinOp::Sub, 2 => BinOp::Mul, 3 => BinOp::Div,
        4 => BinOp::Mod, 5 => BinOp::Pow, 6 => BinOp::Eq, 7 => BinOp::Ne,
        8 => BinOp::Lt, 9 => BinOp::Gt, 10 => BinOp::LtEq, 11 => BinOp::GtEq,
        12 => BinOp::And, 13 => BinOp::Or, 14 => BinOp::In,
        _ => return Err(format!("opcode de operador inválido: {}", code)),
    })
}

fn write_instr(w: &mut W, i: &Instr, offset: usize) {
    match i {
        Instr::ConstInt { dst, val } => { w.u8(0); w.u32(*dst as u32); w.i64(*val); }
        Instr::ConstFloat { dst, val } => { w.u8(1); w.u32(*dst as u32); w.f64(*val); }
        Instr::ConstStr { dst, val } => { w.u8(2); w.u32(*dst as u32); w.s(val); }
        Instr::ConstBool { dst, val } => { w.u8(3); w.u32(*dst as u32); w.u8(if *val { 1 } else { 0 }); }
        Instr::ConstNull { dst } => { w.u8(4); w.u32(*dst as u32); }
        Instr::Copy { dst, src } => { w.u8(5); w.u32(*dst as u32); w.u32(*src as u32); }
        Instr::LoadLocal { dst, slot } => { w.u8(6); w.u32(*dst as u32); w.u32(*slot as u32); }
        Instr::StoreLocal { slot, src } => { w.u8(7); w.u32(*slot as u32); w.u32(*src as u32); }
        Instr::DeclLocal { slot, src } => { w.u8(8); w.u32(*slot as u32); w.u32(*src as u32); }
        Instr::LoadCapture { dst, idx } => { w.u8(9); w.u32(*dst as u32); w.u32(*idx as u32); }
        Instr::StoreCapture { idx, src } => { w.u8(10); w.u32(*idx as u32); w.u32(*src as u32); }
        Instr::LoadGlobal { dst, name, pos } => { w.u8(11); w.u32(*dst as u32); w.s(name); w.pos(*pos); }
        Instr::StoreGlobal { name, src, pos } => { w.u8(12); w.s(name); w.u32(*src as u32); w.pos(*pos); }
        Instr::DeclGlobal { name, src, constant } => { w.u8(13); w.s(name); w.u32(*src as u32); w.u8(if *constant { 1 } else { 0 }); }
        Instr::LoadSuper { dst, pos, src } => {
            w.u8(14); w.u32(*dst as u32); w.pos(*pos);
            match src {
                EsseSrc::Local0 => w.u8(0),
                EsseSrc::Capture(n) => { w.u8(1); w.u32(*n as u32); }
                EsseSrc::None => w.u8(2),
            }
        }
        Instr::Binary { dst, op, l, r, pos } => { w.u8(15); w.u32(*dst as u32); w.u8(binop_code(op)); w.u32(*l as u32); w.u32(*r as u32); w.pos(*pos); }
        Instr::Unary { dst, op, src, pos } => { w.u8(16); w.u32(*dst as u32); w.u8(if matches!(op, UnOp::Neg) { 0 } else { 1 }); w.u32(*src as u32); w.pos(*pos); }
        Instr::IndexGet { dst, target, index, pos } => { w.u8(17); w.u32(*dst as u32); w.u32(*target as u32); w.u32(*index as u32); w.pos(*pos); }
        Instr::MemberGet { dst, target, name, pos } => { w.u8(18); w.u32(*dst as u32); w.u32(*target as u32); w.s(name); w.pos(*pos); }
        Instr::MemberSet { target, name, src, pos } => { w.u8(19); w.u32(*target as u32); w.s(name); w.u32(*src as u32); w.pos(*pos); }
        Instr::IndexSet { target, index, src, pos } => { w.u8(20); w.u32(*target as u32); w.u32(*index as u32); w.u32(*src as u32); w.pos(*pos); }
        Instr::MakeList { dst, items } => {
            w.u8(21); w.u32(*dst as u32); w.u32(items.len() as u32);
            for r in items { w.u32(*r as u32); }
        }
        Instr::MakeDict { dst, pairs, pos } => {
            w.u8(22); w.u32(*dst as u32); w.pos(*pos); w.u32(pairs.len() as u32);
            for (k, v) in pairs { w.u32(*k as u32); w.u32(*v as u32); }
        }
        Instr::MakeFunc { dst, func, capture_srcs, defaults, name } => {
            w.u8(23); w.u32(*dst as u32); w.u32((func + offset) as u32);
            w.captures(capture_srcs); w.defaults(defaults, offset); w.s(name);
        }
        Instr::Call { dst, callee, args, pos } => {
            w.u8(24); w.u32(*dst as u32); w.u32(*callee as u32); w.pos(*pos); w.u32(args.len() as u32);
            for r in args { w.u32(*r as u32); }
        }
        Instr::MapCall { dst, target, name, func_arg, filter, pos } => {
            w.u8(25); w.u32(*dst as u32); w.u32(*target as u32); w.s(name); w.u32(*func_arg as u32); w.u8(if *filter { 1 } else { 0 }); w.pos(*pos);
        }
        Instr::MakeClass { dst, name, parent_name, parent_reg, methods, defaults, pos } => {
            w.u8(26); w.u32(*dst as u32); w.s(name); w.pos(*pos);
            match parent_name { Some(n) => { w.u8(1); w.s(n); } None => w.u8(0) }
            match parent_reg { Some(r) => { w.u8(1); w.u32(*r as u32); } None => w.u8(0) }
            w.u32(methods.len() as u32);
            for m in methods {
                w.s(&m.name); w.u32((m.func + offset) as u32);
                w.captures(&m.capture_srcs); w.defaults(&m.defaults, offset);
            }
            match defaults {
                Some((fid, srcs)) => { w.u8(1); w.u32((fid + offset) as u32); w.captures(srcs); }
                None => w.u8(0),
            }
        }
        Instr::Import { names, module, alias, targets, pos } => {
            w.u8(27); w.pos(*pos); w.s(module);
            match alias { Some(a) => { w.u8(1); w.s(a); } None => w.u8(0) }
            w.u32(names.len() as u32);
            for n in names { w.s(n); }
            w.u32(targets.len() as u32);
            for (n, res) in targets {
                w.s(n);
                match res {
                    DeclRes::Local(slot) => { w.u8(0); w.u32(*slot as u32); }
                    DeclRes::Global => w.u8(1),
                }
            }
        }
        Instr::PushHandler { catch_block, err_reg } => { w.u8(28); w.u32(*catch_block as u32); w.u32(*err_reg as u32); }
        Instr::PopHandler => w.u8(29),
        Instr::PopHandlers { count } => { w.u8(30); w.u32(*count as u32); }
        Instr::RaiseErr { name_reg, details_reg, pos } => { w.u8(31); w.u32(*name_reg as u32); w.u32(*details_reg as u32); w.pos(*pos); }
        Instr::FlowErr { details, pos } => {
            w.u8(32); w.s(details);
            match pos { Some(p) => { w.u8(1); w.pos(*p); } None => w.u8(0) }
        }
        Instr::IterInit { items_slot, idx_slot, src } => { w.u8(33); w.u32(*items_slot as u32); w.u32(*idx_slot as u32); w.u32(*src as u32); }
        Instr::IterAdvance { dst, item_slot, items_slot, idx_slot } => { w.u8(34); w.u32(*dst as u32); w.u32(*item_slot as u32); w.u32(*items_slot as u32); w.u32(*idx_slot as u32); }
    }
}

pub fn encode_program(modules: &[(String, IRModule)]) -> Vec<u8> {
    let mut w = W { buf: Vec::new() };
    w.buf.extend_from_slice(b"NEBVM2");
    w.u32(modules.len() as u32);
    let mut offset = 0usize;
    for (name, module) in modules {
        w.s(name);
        w.s(&module.file);
        w.u32(module.functions.len() as u32);
        for f in &module.functions {
            w.s(&f.name);
            w.u8(if f.has_esse { 1 } else { 0 });
            w.u32(f.param_count as u32);
            w.u32(f.param_is_int.len() as u32);
            for b in &f.param_is_int { w.u8(if *b { 1 } else { 0 }); }
            w.u32(f.variadic_at.map(|k| k as u32 + 1).unwrap_or(0));
            w.u32(f.shared_slots.len() as u32);
            for sslot in &f.shared_slots { w.u32(*sslot); }
            w.u32(f.num_slots as u32);
            w.u32(f.num_regs as u32);
            w.u32(f.captures.len() as u32);
            for c in &f.captures { w.s(c); }
            w.u32(f.blocks.len() as u32);
            for b in &f.blocks {
                w.u32(b.instrs.len() as u32);
                for i in &b.instrs { write_instr(&mut w, i, offset); }
                match &b.term {
                    Term::Jump(t) => { w.u8(0); w.u32(*t as u32); }
                    Term::Branch { cond, then_b, else_b } => { w.u8(1); w.u32(*cond as u32); w.u32(*then_b as u32); w.u32(*else_b as u32); }
                    Term::Return(r) => { w.u8(2); w.u32(*r as u32); }
                    Term::Unreachable => w.u8(3),
                }
            }
        }
        offset += module.functions.len();
    }
    w.buf
}

pub(crate) struct R<'a> { pub(crate) buf: &'a [u8], pub(crate) pos: usize }

impl<'a> R<'a> {
    pub(crate) fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("bytecode corrompido: tamanho")?;
        if end > self.buf.len() { return Err("bytecode corrompido: fim inesperado".to_string()); }
        let s = &self.buf[self.pos..end];
        self.pos = end;
        Ok(s)
    }
    pub(crate) fn u8(&mut self) -> Result<u8, String> { Ok(self.take(1)?[0]) }
    pub(crate) fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()))
    }
    pub(crate) fn i64(&mut self) -> Result<i64, String> {
        let b = self.take(8)?;
        Ok(i64::from_le_bytes(b.try_into().unwrap()))
    }
    pub(crate) fn f64(&mut self) -> Result<f64, String> {
        let b = self.take(8)?;
        Ok(f64::from_bits(u64::from_le_bytes(b.try_into().unwrap())))
    }
    pub(crate) fn s(&mut self) -> Result<String, String> {
        let n = self.u32()? as usize;
        let b = self.take(n)?;
        String::from_utf8(b.to_vec()).map_err(|_| "bytecode corrompido: utf-8 inválido".to_string())
    }
    pub(crate) fn pos(&mut self) -> Result<Pos, String> {
        let line = self.u32()? as usize;
        let col = self.u32()? as usize;
        Ok(Pos::new(line, col))
    }
    pub(crate) fn captures(&mut self) -> Result<Vec<CaptureSrc>, String> {
        let n = self.u32()?;
        let mut out = Vec::new();
        for _ in 0..n {
            match self.u8()? {
                0 => out.push(CaptureSrc::Local(self.u32()? as usize)),
                1 => out.push(CaptureSrc::Capture(self.u32()? as usize)),
                t => return Err(format!("bytecode corrompido: captura {}", t)),
            }
        }
        Ok(out)
    }
    pub(crate) fn defaults(&mut self) -> Result<Vec<Option<(usize, Vec<CaptureSrc>)>>, String> {
        let n = self.u32()?;
        let mut out = Vec::new();
        for _ in 0..n {
            match self.u8()? {
                1 => {
                    let fid = self.u32()? as usize;
                    let srcs = self.captures()?;
                    out.push(Some((fid, srcs)));
                }
                0 => out.push(None),
                t => return Err(format!("bytecode corrompido: padrão {}", t)),
            }
        }
        Ok(out)
    }
    pub(crate) fn instr(&mut self) -> Result<Instr, String> {
        Ok(match self.u8()? {
            0 => Instr::ConstInt { dst: self.u32()? as usize, val: self.i64()? },
            1 => Instr::ConstFloat { dst: self.u32()? as usize, val: self.f64()? },
            2 => Instr::ConstStr { dst: self.u32()? as usize, val: self.s()? },
            3 => Instr::ConstBool { dst: self.u32()? as usize, val: self.u8()? != 0 },
            4 => Instr::ConstNull { dst: self.u32()? as usize },
            5 => Instr::Copy { dst: self.u32()? as usize, src: self.u32()? as usize },
            6 => Instr::LoadLocal { dst: self.u32()? as usize, slot: self.u32()? as usize },
            7 => Instr::StoreLocal { slot: self.u32()? as usize, src: self.u32()? as usize },
            8 => Instr::DeclLocal { slot: self.u32()? as usize, src: self.u32()? as usize },
            9 => Instr::LoadCapture { dst: self.u32()? as usize, idx: self.u32()? as usize },
            10 => Instr::StoreCapture { idx: self.u32()? as usize, src: self.u32()? as usize },
            11 => Instr::LoadGlobal { dst: self.u32()? as usize, name: self.s()?, pos: self.pos()? },
            12 => { let name = self.s()?; let src = self.u32()? as usize; let pos = self.pos()?; Instr::StoreGlobal { name, src, pos } }
            13 => { let name = self.s()?; let src = self.u32()? as usize; let c = self.u8()? != 0; Instr::DeclGlobal { name, src, constant: c } }
            14 => {
                let dst = self.u32()? as usize;
                let pos = self.pos()?;
                let src = match self.u8()? {
                    0 => EsseSrc::Local0,
                    1 => EsseSrc::Capture(self.u32()? as usize),
                    _ => EsseSrc::None,
                };
                Instr::LoadSuper { dst, pos, src }
            }
            15 => {
                let dst = self.u32()? as usize;
                let op = binop_from(self.u8()?)?;
                let l = self.u32()? as usize;
                let r = self.u32()? as usize;
                let pos = self.pos()?;
                Instr::Binary { dst, op, l, r, pos }
            }
            16 => {
                let dst = self.u32()? as usize;
                let op = if self.u8()? == 0 { UnOp::Neg } else { UnOp::Not };
                let src = self.u32()? as usize;
                let pos = self.pos()?;
                Instr::Unary { dst, op, src, pos }
            }
            17 => Instr::IndexGet { dst: self.u32()? as usize, target: self.u32()? as usize, index: self.u32()? as usize, pos: self.pos()? },
            18 => { let dst = self.u32()? as usize; let target = self.u32()? as usize; let name = self.s()?; let pos = self.pos()?; Instr::MemberGet { dst, target, name, pos } }
            19 => { let target = self.u32()? as usize; let name = self.s()?; let src = self.u32()? as usize; let pos = self.pos()?; Instr::MemberSet { target, name, src, pos } }
            20 => Instr::IndexSet { target: self.u32()? as usize, index: self.u32()? as usize, src: self.u32()? as usize, pos: self.pos()? },
            21 => {
                let dst = self.u32()? as usize;
                let n = self.u32()?;
                let mut items = Vec::new();
                for _ in 0..n { items.push(self.u32()? as usize); }
                Instr::MakeList { dst, items }
            }
            22 => {
                let dst = self.u32()? as usize;
                let pos = self.pos()?;
                let n = self.u32()?;
                let mut pairs = Vec::new();
                for _ in 0..n { let k = self.u32()? as usize; let v = self.u32()? as usize; pairs.push((k, v)); }
                Instr::MakeDict { dst, pairs, pos }
            }
            23 => {
                let dst = self.u32()? as usize;
                let func = self.u32()? as usize;
                let capture_srcs = self.captures()?;
                let defaults = self.defaults()?;
                let name = self.s()?;
                Instr::MakeFunc { dst, func, capture_srcs, defaults, name }
            }
            24 => {
                let dst = self.u32()? as usize;
                let callee = self.u32()? as usize;
                let pos = self.pos()?;
                let n = self.u32()?;
                let mut args = Vec::new();
                for _ in 0..n { args.push(self.u32()? as usize); }
                Instr::Call { dst, callee, args, pos }
            }
            25 => {
                let dst = self.u32()? as usize;
                let target = self.u32()? as usize;
                let name = self.s()?;
                let func_arg = self.u32()? as usize;
                let filter = self.u8()? != 0;
                let pos = self.pos()?;
                Instr::MapCall { dst, target, name, func_arg, filter, pos }
            }
            26 => {
                let dst = self.u32()? as usize;
                let name = self.s()?;
                let pos = self.pos()?;
                let parent_name = if self.u8()? != 0 { Some(self.s()?) } else { None };
                let parent_reg = if self.u8()? != 0 { Some(self.u32()? as usize) } else { None };
                let nm = self.u32()?;
                let mut methods = Vec::new();
                for _ in 0..nm {
                    let mname = self.s()?;
                    let func = self.u32()? as usize;
                    let capture_srcs = self.captures()?;
                    let defaults = self.defaults()?;
                    methods.push(MakeMethod { name: mname, func, capture_srcs, defaults });
                }
                let defaults = if self.u8()? != 0 {
                    let fid = self.u32()? as usize;
                    let srcs = self.captures()?;
                    Some((fid, srcs))
                } else { None };
                Instr::MakeClass { dst, name, parent_name, parent_reg, methods, defaults, pos }
            }
            27 => {
                let pos = self.pos()?;
                let module = self.s()?;
                let alias = if self.u8()? != 0 { Some(self.s()?) } else { None };
                let nn = self.u32()?;
                let mut names = Vec::new();
                for _ in 0..nn { names.push(self.s()?); }
                let nt = self.u32()?;
                let mut targets = Vec::new();
                for _ in 0..nt {
                    let n = self.s()?;
                    let res = match self.u8()? {
                        0 => DeclRes::Local(self.u32()? as usize),
                        _ => DeclRes::Global,
                    };
                    targets.push((n, res));
                }
                Instr::Import { names, module, alias, targets, pos }
            }
            28 => Instr::PushHandler { catch_block: self.u32()? as usize, err_reg: self.u32()? as usize },
            29 => Instr::PopHandler,
            30 => Instr::PopHandlers { count: self.u32()? as usize },
            31 => Instr::RaiseErr { name_reg: self.u32()? as usize, details_reg: self.u32()? as usize, pos: self.pos()? },
            32 => {
                let details = self.s()?;
                let pos = if self.u8()? != 0 { Some(self.pos()?) } else { None };
                Instr::FlowErr { details, pos }
            }
            33 => Instr::IterInit { items_slot: self.u32()? as usize, idx_slot: self.u32()? as usize, src: self.u32()? as usize },
            34 => Instr::IterAdvance { dst: self.u32()? as usize, item_slot: self.u32()? as usize, items_slot: self.u32()? as usize, idx_slot: self.u32()? as usize },
            op => return Err(format!("bytecode corrompido: opcode {}", op)),
        })
    }
}

pub fn decode_program(bytes: &[u8]) -> Result<Program, String> {
    let mut r = R { buf: bytes, pos: 0 };
    if r.take(6)? != b"NEBVM2" { return Err("bytecode inválido: cabeçalho".to_string()); }
    let nmod = r.u32()?;
    let mut funcs: Vec<IRFunction> = Vec::new();
    let mut module_mains: HashMap<String, usize> = HashMap::new();
    let mut main_file = String::new();
    let mut entry = 0usize;
    for mi in 0..nmod {
        let name = r.s()?;
        let file = r.s()?;
        if mi == 0 { main_file = file.clone(); entry = funcs.len(); }
        let start = funcs.len();
        module_mains.insert(name, start);
        let nf = r.u32()?;
        for _ in 0..nf {
            let fname = r.s()?;
            let has_esse = r.u8()? != 0;
            let param_count = r.u32()? as usize;
            let npint = r.u32()?;
            let mut param_is_int = Vec::new();
            for _ in 0..npint { param_is_int.push(r.u8()? != 0); }
            let variadic_at = match r.u32()? { 0 => None, v => Some(v as usize - 1) };
            let nshared = r.u32()?;
            let mut shared_slots = Vec::new();
            for _ in 0..nshared { shared_slots.push(r.u32()?); }
            let num_slots = r.u32()? as usize;
            let num_regs = r.u32()? as usize;
            let nc = r.u32()?;
            let mut captures = Vec::new();
            for _ in 0..nc { captures.push(r.s()?); }
            let nb = r.u32()?;
            let mut blocks = Vec::new();
            for _ in 0..nb {
                let ni = r.u32()?;
                let mut instrs = Vec::new();
                for _ in 0..ni { instrs.push(r.instr()?); }
                let term = match r.u8()? {
                    0 => Term::Jump(r.u32()? as usize),
                    1 => Term::Branch { cond: r.u32()? as usize, then_b: r.u32()? as usize, else_b: r.u32()? as usize },
                    2 => Term::Return(r.u32()? as usize),
                    _ => Term::Unreachable,
                };
                blocks.push(crate::ir::IRBlock { instrs, term });
            }
            funcs.push(IRFunction {
                name: fname, file: std::rc::Rc::from(file.as_str()), param_count, param_is_int, variadic_at, shared_slots, has_esse,
                num_slots, num_regs, captures, blocks,
            });
        }
    }
    if r.pos != bytes.len() { return Err("bytecode corrompido: bytes extras".to_string()); }
    Ok(Program { funcs, module_mains, entry, main_file })
}

/// Executa um programa codificado (usado por `neb run` no modo VM e pelo .exe gerado).
pub fn execute_program(bytes: &[u8]) -> Result<(), NebError> {
    let program = decode_program(bytes)
        .map_err(|m| NebError::new("Erro de Bytecode", m, "<bytecode>", None))?;
    let mut interp = IRInterp::new(HashMap::new());
    interp.run_bytecode(program.funcs, program.main_file, program.module_mains, program.entry)
}
