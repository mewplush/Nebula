//! Backend nativo (Stage 5): código de máquina via Cranelift, sem linker.
//!
//! Cada função da IR vira uma função nativa `(ctx, frame) -> status`.
//! O código gerado não tem realocações externas: toda chamada ao runtime
//! é indireta pela tabela (`ctx.host`), toda constante vem de tabelas em
//! memória apontadas por `ctx`, e os saltos internos são resolvidos pelo
//! próprio Cranelift. O loader copia o código para memória RW, aplica a
//! proteção RX (`VirtualProtect`/`mprotect` — nunca RWX ao mesmo tempo),
//! monta a tabela de funções e chama a entrada.
//!
//! O payload v3 carrega a seção nativa **e** o bytecode (fallback
//! `--backend vm` / arquiteturas sem backend nativo).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use cranelift::codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift::codegen::ir::{
    AbiParam, Block, InstBuilder, MemFlagsData, Signature, StackSlot, StackSlotData, StackSlotKind,
    UserFuncName, Value as ClValue,
};
use cranelift::codegen::isa::CallConv;

/// Convenção de chamada do código gerado: a mesma de `extern "C"` do Rust
/// na plataforma (as funções geradas são chamadas por ponteiros Rust).
fn host_call_conv() -> CallConv {
    #[cfg(windows)]
    {
        CallConv::WindowsFastcall
    }
    #[cfg(not(windows))]
    {
        CallConv::SystemV
    }
}
use cranelift::codegen::ir::types;
use cranelift::codegen::{isa, Context};
use cranelift::frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_control::ControlPlane;

use crate::ast::{BinOp, UnOp};
use crate::bytecode::{R, W};
use crate::error::{NebError, Pos};
use crate::ir::{EsseSrc, Instr, IRFunction, IRModule, Term};
use crate::resolver::{CaptureSrc, DeclRes};
use nebrt::ffi::{self, RuntimeTable, TValue, TAG_BOOL, TAG_FLOAT, TAG_INT, TAG_NULL};
use nebrt::value::{Class, Globals, NativeClosure, Value};

// ---------- estruturas compartilhadas com o código gerado (repr C) ----------

#[repr(C)]
pub struct ConstEntry {
    pub ptr: *const u8,
    pub len: u32,
    pub _pad: u32,
}

#[repr(C)]
pub struct HostTable {
    pub rt: *const RuntimeTable,
    pub load_global: usize,
    pub store_global: usize,
    pub decl_global: usize,
    pub decl_cell: usize,
    pub load_super: usize,
    pub member_get_op: usize,
    pub map_call_op: usize,
    pub make_closure: usize,
    pub make_class: usize,
    pub import_op: usize,
    pub iter_init: usize,
    pub iter_advance: usize,
    pub push_handler: usize,
    pub pop_handler: usize,
    pub pop_handlers: usize,
    pub raise_err: usize,
    pub flow_err: usize,
    pub set_pos: usize,
}

#[repr(C)]
pub struct NativeCtx {
    pub host: *const HostTable,
    pub funcs: *const usize,
    pub consts: *const ConstEntry,
    pub interp: *mut std::ffi::c_void,
}

#[repr(C)]
pub struct NativeFrame {
    pub regs: *mut TValue,
    pub slots: *mut *mut TValue,
    pub captures: *const *mut TValue,
    pub scratch: *mut TValue,
    pub scratch_cells: *mut *mut TValue,
    pub globals: *const std::ffi::c_void,
    pub handlers: *mut std::ffi::c_void,
    pub overlay: *mut std::ffi::c_void,
    pub out_value: TValue,
    pub last_err_reg: i64,
    pub func_id: u32,
    pub is_main: i32,
}

type IResult = Result<Value, NebError>;

// ---------- metadados do programa (decodificados da seção nativa) ----------

#[derive(Clone)]
pub struct FuncMeta {
    pub name: String,
    pub file: Rc<str>,
    pub has_esse: bool,
    pub param_count: usize,
    pub param_is_int: Vec<bool>,
    pub variadic_at: Option<usize>,
    pub num_slots: usize,
    pub num_regs: usize,
    pub shared_slots: Vec<u32>,
    pub scratch_needed: usize,
}

fn scratch_of(f: &IRFunction) -> usize {
    let mut mx = 0usize;
    for b in &f.blocks {
        for i in &b.instrs {
            let n = match i {
                Instr::Call { args, .. } => args.len(),
                Instr::MakeList { items, .. } => items.len(),
                Instr::MakeDict { pairs, .. } => pairs.len() * 2,
                Instr::MakeFunc { capture_srcs, defaults, .. } => {
                    capture_srcs.len() + defaults.iter().flatten().map(|d| d.1.len()).sum::<usize>()
                }
                Instr::MakeClass { methods, defaults, .. } => {
                    let mut t = defaults.as_ref().map(|d| d.1.len()).unwrap_or(0);
                    for m in methods {
                        t += m.capture_srcs.len();
                        t += m.defaults.iter().flatten().map(|d| d.1.len()).sum::<usize>();
                    }
                    t
                }
                _ => 0,
            };
            if n > mx { mx = n; }
        }
    }
    mx
}

#[derive(Clone)]
pub struct MakeSite {
    pub func: usize,
    pub name: String,
    /// segmentos[0] = capturas do fechamento; demais = padrões (None = sem padrão)
    pub segments: Vec<Option<(usize, usize)>>,
}

#[derive(Clone)]
pub struct ClassMethodSite {
    pub name: String,
    pub func: usize,
    pub segments: Vec<Option<(usize, usize)>>,
}

#[derive(Clone)]
pub struct ClassSite {
    pub name: String,
    pub parent_name: Option<String>,
    pub methods: Vec<ClassMethodSite>,
    pub defaults: Option<(usize, usize)>,
    pub pos: (u32, u32),
}

#[derive(Clone)]
pub struct ImportSite {
    pub module: String,
    pub names: Vec<String>,
    pub alias: Option<String>,
    pub targets: Vec<(String, DeclRes)>,
    pub pos: (u32, u32),
}

pub struct NativeProgram {
    pub funcs: Vec<FuncMeta>,
    pub code_ptrs: Vec<usize>,
    pub code_memory: *mut u8,
    pub const_strings: Vec<String>,
    pub const_entries: Vec<ConstEntry>,
    pub make_sites: Vec<MakeSite>,
    pub class_sites: Vec<ClassSite>,
    pub import_sites: Vec<ImportSite>,
    pub module_mains: HashMap<String, usize>,
    pub main_file: Rc<str>,
    pub scratch_size: usize,
    pub bytecode: Vec<u8>,
}

// ---------- compilação Cranelift ----------

#[derive(Default)]
struct ConstPool {
    map: HashMap<String, u32>,
    strings: Vec<String>,
}

impl ConstPool {
    fn get(&mut self, s: &str) -> u32 {
        if let Some(i) = self.map.get(s) { return *i; }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.map.insert(s.to_string(), i);
        i
    }
}

struct CompileState {
    pool: ConstPool,
    make_sites: Vec<MakeSite>,
    class_sites: Vec<ClassSite>,
    import_sites: Vec<ImportSite>,
    scratch_needed: usize,
}

impl CompileState {
    fn need_scratch(&mut self, n: usize) {
        if n > self.scratch_needed { self.scratch_needed = n; }
    }
}

fn shared_slots_of(f: &IRFunction) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut push = |s: &CaptureSrc| {
        if let CaptureSrc::Local(slot) = s {
            if !out.contains(&(*slot as u32)) { out.push(*slot as u32); }
        }
    };
    for b in &f.blocks {
        for i in &b.instrs {
            match i {
                Instr::MakeFunc { capture_srcs, defaults, .. } => {
                    for s in capture_srcs { push(s); }
                    for d in defaults.iter().flatten() {
                        for s in &d.1 { push(s); }
                    }
                }
                Instr::MakeClass { methods, defaults, .. } => {
                    for m in methods {
                        for s in &m.capture_srcs { push(s); }
                        for d in m.defaults.iter().flatten() {
                            for s in &d.1 { push(s); }
                        }
                    }
                    if let Some((_, srcs)) = defaults {
                        for s in srcs { push(s); }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

struct CG<'a> {
    b: FunctionBuilder<'a>,
    blocks: Vec<Block>,
    ctx_v: ClValue,
    frame_v: ClValue,
    regs_base: ClValue,
    slots_base: ClValue,
    captures_base: ClValue,
    scratch_base: ClValue,
    scratch_cells_base: ClValue,
    consts_base: ClValue,
    host_base: ClValue,
    rt_base: ClValue,
    sigs: HashMap<String, cranelift::codegen::ir::SigRef>,
    error_block: Option<Block>,
    catch_blocks: Vec<(i32, Block)>,
    stack_slot: Option<StackSlot>,
    known_regs: std::collections::HashSet<usize>,
    state: &'a mut CompileState,
    offset: usize,
}

type SigKey = String;

impl<'a> CG<'a> {
    fn sig(&mut self, params: &[cranelift::codegen::ir::Type], returns: &[cranelift::codegen::ir::Type]) -> cranelift::codegen::ir::SigRef {
        let key: SigKey = format!("{:?}->{:?}", params, returns);
        if let Some(s) = self.sigs.get(&key) { return *s; }
        let mut sig = Signature::new(host_call_conv());
        for p in params { sig.params.push(AbiParam::new(*p)); }
        for r in returns { sig.returns.push(AbiParam::new(*r)); }
        let s = self.b.import_signature(sig);
        self.sigs.insert(key, s);
        s
    }
    fn iconst(&mut self, ty: cranelift::codegen::ir::Type, v: i64) -> ClValue {
        self.b.ins().iconst(ty, v)
    }
    fn i64c(&mut self, v: i64) -> ClValue { self.iconst(types::I64, v) }
    fn load64(&mut self, addr: ClValue) -> ClValue {
        self.b.ins().load(types::I64, MemFlagsData::new(), addr, 0i32)
    }
    fn load_at(&mut self, ty: cranelift::codegen::ir::Type, addr: ClValue, off: i32) -> ClValue {
        self.b.ins().load(ty, MemFlagsData::new(), addr, off)
    }
    fn store64(&mut self, val: ClValue, addr: ClValue) {
        self.b.ins().store(MemFlagsData::new(), val, addr, 0i32);
    }
    fn add_off(&mut self, base: ClValue, off: i64) -> ClValue {
        self.b.ins().iadd_imm_s(base, off)
    }
    fn reg_addr(&mut self, reg: usize) -> ClValue {
        self.b.ins().iadd_imm_s(self.regs_base, (reg as i64) * 16)
    }
    fn load_pair_at(&mut self, addr: ClValue) -> (ClValue, ClValue) {
        let c = self.load64(addr);
        let b = self.b.ins().load(types::I64, MemFlagsData::new(), addr, 8i32);
        (c, b)
    }
    fn store_pair_at(&mut self, addr: ClValue, c: ClValue, b: ClValue) {
        self.store64(c, addr);
        self.b.ins().store(MemFlagsData::new(), b, addr, 8i32);
    }
    fn load_reg(&mut self, reg: usize) -> (ClValue, ClValue) {
        let a = self.reg_addr(reg);
        self.load_pair_at(a)
    }
    fn store_reg(&mut self, reg: usize, c: ClValue, b: ClValue) {
        let a = self.reg_addr(reg);
        self.store_pair_at(a, c, b);
    }
    fn call_ind(&mut self, sig: cranelift::codegen::ir::SigRef, fptr: ClValue, args: &[ClValue]) -> Vec<ClValue> {
        let inst = self.b.ins().call_indirect(sig, fptr, args);
        self.b.inst_results(inst).to_vec()
    }
    fn rt_ptr(&mut self, offset: usize) -> ClValue {
        let a = self.add_off(self.rt_base, offset as i64);
        self.load64(a)
    }
    fn host_ptr(&mut self, offset: usize) -> ClValue {
        let a = self.add_off(self.host_base, offset as i64);
        self.load64(a)
    }
    fn error_block(&mut self) -> Block {
        self.error_block.expect("bloco de erro criado antecipadamente")
    }

    fn fill_error_block_body(&mut self) {
        // Chamado no fim da função, já posicionado no bloco de erro.
        // bid = pop_handler(ctx, frame)
        let sig = self.sig(&[types::I64, types::I64], &[types::I32]);
        let fptr = self.host_ptr(std::mem::offset_of!(HostTable, pop_handler));
        let ctx = self.ctx_v;
        let frame = self.frame_v;
        let res = self.call_ind(sig, fptr, &[ctx, frame]);
        let bid = res[0];
        // err_reg = frame.last_err_reg; copy frame.out_value -> regs[err_reg]
        let out_addr = self.add_off(self.frame_v, std::mem::offset_of!(NativeFrame, out_value) as i64);
        let (oc, ob) = self.load_pair_at(out_addr);
        let err_reg_v = self.load_at(types::I64, self.frame_v, std::mem::offset_of!(NativeFrame, last_err_reg) as i32);
        let mul = self.b.ins().imul_imm_s(err_reg_v, 16i64);
        let dst_addr = self.b.ins().iadd(self.regs_base, mul);
        self.store_pair_at(dst_addr, oc, ob);
        let catches = self.catch_blocks.clone();
        for (id, target) in catches {
            let next = self.b.create_block();
            let c = self.b.ins().icmp_imm_s(IntCC::Equal, bid, id as i64);
            self.b.ins().brif(c, target, &[], next, &[]);
            self.b.switch_to_block(next);
        }
        let one = self.b.ins().iconst(types::I32, 1i64);
        self.b.ins().return_(&[one]);
    }
    fn check_status(&mut self, status: ClValue) {
        let errb = self.error_block();
        let cont = self.b.create_block();
        let nz = self.b.ins().icmp_imm_s(IntCC::NotEqual, status, 0i64);
        self.b.ins().brif(nz, errb, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }
    fn call_rt_checked(&mut self, offset: usize, sig_params: &[cranelift::codegen::ir::Type], args: &[ClValue]) -> Vec<ClValue> {
        let sig = self.sig(sig_params, &[types::I32]);
        let fptr = self.rt_ptr(offset);
        let res = self.call_ind(sig, fptr, args);
        self.check_status(res[0]);
        res
    }
    fn call_host_checked(&mut self, offset: usize, sig_params: &[cranelift::codegen::ir::Type], args: &[ClValue]) -> Vec<ClValue> {
        let sig = self.sig(sig_params, &[types::I32]);
        let fptr = self.host_ptr(offset);
        let res = self.call_ind(sig, fptr, args);
        self.check_status(res[0]);
        res
    }
    fn call_host(&mut self, offset: usize, sig_params: &[cranelift::codegen::ir::Type], args: &[ClValue]) -> Vec<ClValue> {
        let sig = self.sig(sig_params, &[types::I32]);
        let fptr = self.host_ptr(offset);
        self.call_ind(sig, fptr, args)
    }
    fn slot(&mut self) -> StackSlot {
        if let Some(s) = self.stack_slot { return s; }
        let s = self.b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 0));
        self.stack_slot = Some(s);
        s
    }
    fn bitcast_f64_to_i64(&mut self, v: ClValue) -> ClValue {
        let s = self.slot();
        let addr = self.b.ins().stack_addr(types::I64, s, 0i32);
        self.b.ins().store(MemFlagsData::new(), v, addr, 0i32);
        self.b.ins().load(types::I64, MemFlagsData::new(), addr, 0i32)
    }
    fn bitcast_i64_to_f64(&mut self, v: ClValue) -> ClValue {
        let s = self.slot();
        let addr = self.b.ins().stack_addr(types::I64, s, 0i32);
        self.b.ins().store(MemFlagsData::new(), v, addr, 0i32);
        self.b.ins().load(types::F64, MemFlagsData::new(), addr, 0i32)
    }
    fn bool_to_i64(&mut self, c: ClValue) -> ClValue {
        let one = self.i64c(1);
        let zero = self.i64c(0);
        self.b.ins().select(c, one, zero)
    }
    fn truthy_i64(&mut self, reg: usize) -> ClValue {
        let (c, b) = self.load_reg(reg);
        let zero = self.i64c(0);
        let one = self.i64c(1);
        let is_heap = self.b.ins().icmp_imm_s(IntCC::SignedGreaterThan, c, 3i64);
        // escalar: por tag
        let is_bool = self.b.ins().icmp_imm_s(IntCC::Equal, c, TAG_BOOL as i64);
        let bool_res = self.b.ins().band(b, one);
        let is_int = self.b.ins().icmp_imm_s(IntCC::Equal, c, TAG_INT as i64);
        let int_cmp = self.b.ins().icmp_imm_s(IntCC::NotEqual, b, 0i64);
        let int_res = self.bool_to_i64(int_cmp);
        let is_float = self.b.ins().icmp_imm_s(IntCC::Equal, c, TAG_FLOAT as i64);
        let fv = self.bitcast_i64_to_f64(b);
        let fz = self.b.ins().f64const(0.0f64);
        let float_cmp = self.b.ins().fcmp(FloatCC::NotEqual, fv, fz);
        let float_res = self.bool_to_i64(float_cmp);
        let scalar1 = self.b.ins().select(is_bool, bool_res, zero);
        let scalar2 = self.b.ins().select(is_int, int_res, scalar1);
        let scalar = self.b.ins().select(is_float, float_res, scalar2);
        let addr = self.reg_addr(reg);
        let sig = self.sig(&[types::I64], &[types::I32]);
        let fptr = self.rt_ptr(std::mem::offset_of!(RuntimeTable, is_truthy));
        let res = self.call_ind(sig, fptr, &[addr]);
        let heap_i64 = self.b.ins().uextend(types::I64, res[0]);
        self.b.ins().select(is_heap, heap_i64, scalar)
    }
    fn const_idx(&mut self, s: &str) -> u32 {
        self.state.pool.get(s)
    }
    fn const_ptr_len(&mut self, idx: u32) -> (ClValue, ClValue) {
        let base = self.b.ins().iadd_imm_s(self.consts_base, (idx as i64) * 16);
        let p = self.load64(base);
        let l = self.load_at(types::I32, base, 8i32);
        (p, l)
    }
    fn new_block(&mut self) -> Block { self.b.create_block() }
    fn switch(&mut self, blk: Block) { self.b.switch_to_block(blk); }

    fn cell_ptr(&mut self, base: ClValue, idx: usize) -> ClValue {
        let a = self.b.ins().iadd_imm_s(base, (idx as i64) * 8);
        self.load64(a)
    }
    fn scratch_addr(&mut self, i: usize) -> ClValue {
        self.b.ins().iadd_imm_s(self.scratch_base, (i as i64) * 16)
    }
    fn copy_reg_to(&mut self, dst_addr: ClValue, reg: usize) {
        let (c, b) = self.load_reg(reg);
        self.store_pair_at(dst_addr, c, b);
    }

    fn rt_binop_offset(op: &BinOp) -> usize {
        match op {
            BinOp::Add => std::mem::offset_of!(RuntimeTable, add),
            BinOp::Sub => std::mem::offset_of!(RuntimeTable, sub),
            BinOp::Mul => std::mem::offset_of!(RuntimeTable, mul),
            BinOp::Div => std::mem::offset_of!(RuntimeTable, div),
            BinOp::Mod => std::mem::offset_of!(RuntimeTable, mod_),
            BinOp::Pow => std::mem::offset_of!(RuntimeTable, pow),
            BinOp::Eq => std::mem::offset_of!(RuntimeTable, eq),
            BinOp::Ne => std::mem::offset_of!(RuntimeTable, ne),
            BinOp::Lt => std::mem::offset_of!(RuntimeTable, lt),
            BinOp::Gt => std::mem::offset_of!(RuntimeTable, gt),
            BinOp::LtEq => std::mem::offset_of!(RuntimeTable, le),
            BinOp::GtEq => std::mem::offset_of!(RuntimeTable, ge),
            BinOp::In => std::mem::offset_of!(RuntimeTable, in_op),
            _ => 0,
        }
    }

    fn emit_set_pos(&mut self, pos: Pos) {
        let ctx = self.ctx_v;
        let frame = self.frame_v;
        let ln = self.i64c(pos.line as i64);
        let cl = self.i64c(pos.col as i64);
        self.call_host(std::mem::offset_of!(HostTable, set_pos), &[types::I64, types::I64, types::I64, types::I64], &[ctx, frame, ln, cl]);
    }

    fn emit_binary_slow(&mut self, op: &BinOp, dst: usize, l: usize, r: usize, pos: Pos) {
        self.emit_set_pos(pos);
        let off = Self::rt_binop_offset(op);
        let a = self.reg_addr(l);
        let b = self.reg_addr(r);
        let d = self.reg_addr(dst);
        let ctx = self.ctx_v;
        let _ = ctx;
        self.call_rt_checked(off, &[types::I64, types::I64, types::I64], &[a, b, d]);
    }

    fn emit_binary(&mut self, op: &BinOp, dst: usize, l: usize, r: usize, pos: Pos) {
        if matches!(op, BinOp::Pow | BinOp::In | BinOp::And | BinOp::Or) {
            self.emit_binary_slow(op, dst, l, r, pos);
            return;
        }
        if self.known_regs.contains(&l) && self.known_regs.contains(&r) {
            // ambos inteiros provados: caminho inteiro direto, sem testar tags
            let slow = self.new_block();
            let join = self.new_block();
            let (_ca, ba) = self.load_reg(l);
            let (_cb, bb) = self.load_reg(r);
            self.emit_int_binary(op, dst, ba, bb, slow, join);
            self.switch(slow);
            self.emit_binary_slow(op, dst, l, r, pos);
            self.b.ins().jump(join, &[]);
            self.switch(join);
            return;
        }
        let join = self.new_block();
        let slow = self.new_block();
        let int_blk = self.new_block();
        let float_blk = self.new_block();
        let (ca, ba) = self.load_reg(l);
        let (cb, bb) = self.load_reg(r);
        let ca1 = self.b.ins().icmp_imm_s(IntCC::Equal, ca, TAG_INT as i64);
        let cb1 = self.b.ins().icmp_imm_s(IntCC::Equal, cb, TAG_INT as i64);
        let int_test = self.new_block();
        self.b.ins().brif(ca1, int_test, &[], float_blk, &[]);
        self.switch(int_test);
        self.b.ins().brif(cb1, int_blk, &[], float_blk, &[]);
        // float/str: despacho — strings (só no +, via rt_str_concat sem clonar operandos)
        self.switch(float_blk);
        let num_blk = self.new_block();
        let str_blk = self.new_block();
        if matches!(op, BinOp::Add) {
            // TAG_STR = 4 (ffi::TAG_STR)
            let sa4 = self.b.ins().icmp_imm_s(IntCC::Equal, ca, 4i64);
            let sb4 = self.b.ins().icmp_imm_s(IntCC::Equal, cb, 4i64);
            let both_str = self.b.ins().band(sa4, sb4);
            self.b.ins().brif(both_str, str_blk, &[], num_blk, &[]);
            self.switch(str_blk);
            let a_addr = self.reg_addr(l);
            let b_addr = self.reg_addr(r);
            let d_addr = self.reg_addr(dst);
            self.call_rt_checked(std::mem::offset_of!(RuntimeTable, str_concat), &[types::I64, types::I64, types::I64], &[a_addr, b_addr, d_addr]);
            self.b.ins().jump(join, &[]);
        } else {
            self.b.ins().jump(num_blk, &[]);
        }
        self.switch(num_blk);
        let ca_num = {
            let e1 = self.b.ins().icmp_imm_s(IntCC::Equal, ca, TAG_INT as i64);
            let e2 = self.b.ins().icmp_imm_s(IntCC::Equal, ca, TAG_FLOAT as i64);
            self.b.ins().bor(e1, e2)
        };
        let cb_num = {
            let e1 = self.b.ins().icmp_imm_s(IntCC::Equal, cb, TAG_INT as i64);
            let e2 = self.b.ins().icmp_imm_s(IntCC::Equal, cb, TAG_FLOAT as i64);
            self.b.ins().bor(e1, e2)
        };
        let both_num = self.b.ins().band(ca_num, cb_num);
        let float_ok = self.new_block();
        self.b.ins().brif(both_num, float_ok, &[], slow, &[]);
        self.switch(float_ok);
        self.emit_float_binary(op, dst, ca, ba, cb, bb, slow, join);
        // int
        self.switch(int_blk);
        self.emit_int_binary(op, dst, ba, bb, slow, join);
        // slow
        self.switch(slow);
        self.emit_binary_slow(op, dst, l, r, pos);
        self.b.ins().jump(join, &[]);
        self.switch(join);
    }

    fn emit_int_binary(&mut self, op: &BinOp, dst: usize, a: ClValue, b: ClValue, slow: Block, join: Block) {
        let store_join = |cg: &mut CG<'a>, tag: i64, bits: ClValue| {
            let c = cg.i64c(tag);
            cg.store_reg(dst, c, bits);
            cg.b.ins().jump(join, &[]);
        };
        match op {
            BinOp::Add => {
                let (r, ovf) = self.b.ins().sadd_overflow(a, b);
                let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, ovf, 0i64);
                let ok = self.new_block();
                self.b.ins().brif(bad, slow, &[], ok, &[]);
                self.switch(ok);
                store_join(self, TAG_INT as i64, r);
            }
            BinOp::Sub => {
                let (r, ovf) = self.b.ins().ssub_overflow(a, b);
                let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, ovf, 0i64);
                let ok = self.new_block();
                self.b.ins().brif(bad, slow, &[], ok, &[]);
                self.switch(ok);
                store_join(self, TAG_INT as i64, r);
            }
            BinOp::Mul => {
                let (r, ovf) = self.b.ins().smul_overflow(a, b);
                let bad = self.b.ins().icmp_imm_s(IntCC::NotEqual, ovf, 0i64);
                let ok = self.new_block();
                self.b.ins().brif(bad, slow, &[], ok, &[]);
                self.switch(ok);
                store_join(self, TAG_INT as i64, r);
            }
            BinOp::Div => {
                let is_zero = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0i64);
                let ok = self.new_block();
                self.b.ins().brif(is_zero, slow, &[], ok, &[]);
                self.switch(ok);
                let fa = self.b.ins().fcvt_from_sint(types::F64, a);
                let fb = self.b.ins().fcvt_from_sint(types::F64, b);
                let fr = self.b.ins().fdiv(fa, fb);
                let bits = self.bitcast_f64_to_i64(fr);
                store_join(self, TAG_FLOAT as i64, bits);
            }
            BinOp::Mod => {
                let is_zero = self.b.ins().icmp_imm_s(IntCC::Equal, b, 0i64);
                let chk = self.new_block();
                let ok = self.new_block();
                self.b.ins().brif(is_zero, slow, &[], chk, &[]);
                self.switch(chk);
                let is_min = self.b.ins().icmp_imm_s(IntCC::Equal, a, i64::MIN);
                let chk2 = self.new_block();
                self.b.ins().brif(is_min, chk2, &[], ok, &[]);
                self.switch(chk2);
                let is_m1 = self.b.ins().icmp_imm_s(IntCC::Equal, b, -1i64);
                self.b.ins().brif(is_m1, slow, &[], ok, &[]);
                self.switch(ok);
                let r = self.b.ins().srem(a, b);
                store_join(self, TAG_INT as i64, r);
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq => {
                let cc = match op {
                    BinOp::Eq => IntCC::Equal,
                    BinOp::Ne => IntCC::NotEqual,
                    BinOp::Lt => IntCC::SignedLessThan,
                    BinOp::Gt => IntCC::SignedGreaterThan,
                    BinOp::LtEq => IntCC::SignedLessThanOrEqual,
                    _ => IntCC::SignedGreaterThanOrEqual,
                };
                let c = self.b.ins().icmp(cc, a, b);
                let bits = self.bool_to_i64(c);
                store_join(self, TAG_BOOL as i64, bits);
            }
            _ => {
                self.b.ins().jump(slow, &[]);
            }
        }
    }

    fn to_f64(&mut self, tag: ClValue, bits: ClValue) -> ClValue {
        let int_blk = self.new_block();
        let flt_blk = self.new_block();
        let join = self.new_block();
        let var = self.b.declare_var(types::F64);
        let is_int = self.b.ins().icmp_imm_s(IntCC::Equal, tag, TAG_INT as i64);
        self.b.ins().brif(is_int, int_blk, &[], flt_blk, &[]);
        self.switch(int_blk);
        let v = self.b.ins().fcvt_from_sint(types::F64, bits);
        self.b.def_var(var, v);
        self.b.ins().jump(join, &[]);
        self.switch(flt_blk);
        let v = self.bitcast_i64_to_f64(bits);
        self.b.def_var(var, v);
        self.b.ins().jump(join, &[]);
        self.switch(join);
        self.b.use_var(var)
    }

    fn emit_float_binary(&mut self, op: &BinOp, dst: usize, ca: ClValue, ba: ClValue, cb: ClValue, bb: ClValue, slow: Block, join: Block) {
        let fa = self.to_f64(ca, ba);
        let fb = self.to_f64(cb, bb);
        let store_join = |cg: &mut CG<'a>, tag: i64, bits: ClValue| {
            let c = cg.i64c(tag);
            cg.store_reg(dst, c, bits);
            cg.b.ins().jump(join, &[]);
        };
        match op {
            BinOp::Mod => {
                // Cranelift não tem resto float: caminho lento via runtime.
                self.b.ins().jump(slow, &[]);
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div => {
                if matches!(op, BinOp::Div | BinOp::Mod) {
                    let fz = self.b.ins().f64const(0.0f64);
                    let is_zero = self.b.ins().fcmp(FloatCC::Equal, fb, fz);
                    let ok = self.new_block();
                    self.b.ins().brif(is_zero, slow, &[], ok, &[]);
                    self.switch(ok);
                }
                let fr = match op {
                    BinOp::Add => self.b.ins().fadd(fa, fb),
                    BinOp::Sub => self.b.ins().fsub(fa, fb),
                    BinOp::Mul => self.b.ins().fmul(fa, fb),
                    BinOp::Div => self.b.ins().fdiv(fa, fb),
                    _ => unreachable!(),
                };
                let bits = self.bitcast_f64_to_i64(fr);
                store_join(self, TAG_FLOAT as i64, bits);
            }
            BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq => {
                let cc = match op {
                    BinOp::Eq => FloatCC::Equal,
                    BinOp::Ne => FloatCC::NotEqual,
                    BinOp::Lt => FloatCC::LessThan,
                    BinOp::Gt => FloatCC::GreaterThan,
                    BinOp::LtEq => FloatCC::LessThanOrEqual,
                    _ => FloatCC::GreaterThanOrEqual,
                };
                let c = self.b.ins().fcmp(cc, fa, fb);
                let bits = self.bool_to_i64(c);
                store_join(self, TAG_BOOL as i64, bits);
            }
            _ => {
                self.b.ins().jump(slow, &[]);
            }
        }
    }

    fn emit_instr(&mut self, instr: &Instr) {
        match instr {
            Instr::ConstInt { dst, val } => {
                let c = self.i64c(TAG_INT as i64);
                let b = self.i64c(*val);
                self.store_reg(*dst, c, b);
            }
            Instr::ConstFloat { dst, val } => {
                let c = self.i64c(TAG_FLOAT as i64);
                let b = self.i64c(val.to_bits() as i64);
                self.store_reg(*dst, c, b);
            }
            Instr::ConstStr { dst, val } => {
                let idx = self.const_idx(val);
                let (p, l) = self.const_ptr_len(idx);
                let d = self.reg_addr(*dst);
                self.call_rt_checked(
                    std::mem::offset_of!(RuntimeTable, make_string),
                    &[types::I64, types::I32, types::I64],
                    &[p, l, d],
                );
            }
            Instr::ConstBool { dst, val } => {
                let c = self.i64c(TAG_BOOL as i64);
                let b = self.i64c(if *val { 1 } else { 0 });
                self.store_reg(*dst, c, b);
            }
            Instr::ConstNull { dst } => {
                let z = self.i64c(0);
                self.store_reg(*dst, z, z);
            }
            Instr::Copy { dst, src } => {
                let (c, b) = self.load_reg(*src);
                self.store_reg(*dst, c, b);
            }
            Instr::LoadLocal { dst, slot } => {
                let cell = self.cell_ptr(self.slots_base, *slot);
                let (c, b) = self.load_pair_at(cell);
                self.store_reg(*dst, c, b);
            }
            Instr::StoreLocal { slot, src } => {
                let cell = self.cell_ptr(self.slots_base, *slot);
                let (c, b) = self.load_reg(*src);
                self.store_pair_at(cell, c, b);
            }
            Instr::DeclLocal { slot, src } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let s = self.i64c(*slot as i64);
                let r = self.i64c(*src as i64);
                self.call_host(std::mem::offset_of!(HostTable, decl_cell), &[types::I64, types::I64, types::I64, types::I64], &[ctx, frame, s, r]);
            }
            Instr::LoadCapture { dst, idx } => {
                let cell = self.cell_ptr(self.captures_base, *idx);
                let (c, b) = self.load_pair_at(cell);
                self.store_reg(*dst, c, b);
            }
            Instr::StoreCapture { idx, src } => {
                let cell = self.cell_ptr(self.captures_base, *idx);
                let (c, b) = self.load_reg(*src);
                self.store_pair_at(cell, c, b);
            }
            Instr::LoadGlobal { dst, name, pos } => {
                let idx = self.const_idx(name);
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let ni = self.i64c(idx as i64);
                let dr = self.i64c(*dst as i64);
                let ln = self.i64c(pos.line as i64);
                let cl = self.i64c(pos.col as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, load_global), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, ni, dr, ln, cl]);
            }
            Instr::StoreGlobal { name, src, pos } => {
                let idx = self.const_idx(name);
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let ni = self.i64c(idx as i64);
                let sr = self.i64c(*src as i64);
                let ln = self.i64c(pos.line as i64);
                let cl = self.i64c(pos.col as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, store_global), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, ni, sr, ln, cl]);
            }
            Instr::DeclGlobal { name, src, constant } => {
                let idx = self.const_idx(name);
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let ni = self.i64c(idx as i64);
                let sr = self.i64c(*src as i64);
                let k = self.i64c(if *constant { 1 } else { 0 });
                self.call_host_checked(std::mem::offset_of!(HostTable, decl_global), &[types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, ni, sr, k]);
            }
            Instr::LoadSuper { dst, src, pos } => {
                let (kind, idx) = match src {
                    EsseSrc::Local0 => (0i64, 0i64),
                    EsseSrc::Capture(i) => (1i64, *i as i64),
                    EsseSrc::None => (2i64, 0i64),
                };
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let dr = self.i64c(*dst as i64);
                let k = self.i64c(kind);
                let ix = self.i64c(idx);
                let ln = self.i64c(pos.line as i64);
                let cl = self.i64c(pos.col as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, load_super), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, dr, k, ix, ln, cl]);
            }
            Instr::Binary { dst, op, l, r, pos } => {
                self.emit_binary(op, *dst, *l, *r, *pos);
            }
            Instr::Unary { dst, op, src, pos } => {
                let _ = pos;
                match op {
                    UnOp::Neg => {
                        let neg_pos = *pos;
                        let join = self.new_block();
                        let slow = self.new_block();
                        let (c, b) = self.load_reg(*src);
                        let is_int = self.b.ins().icmp_imm_s(IntCC::Equal, c, TAG_INT as i64);
                        let int_blk = self.new_block();
                        let flt_blk = self.new_block();
                        self.b.ins().brif(is_int, int_blk, &[], flt_blk, &[]);
                        self.switch(int_blk);
                        let is_min = self.b.ins().icmp_imm_s(IntCC::Equal, b, i64::MIN);
                        let ok = self.new_block();
                        self.b.ins().brif(is_min, slow, &[], ok, &[]);
                        self.switch(ok);
                        let zero = self.i64c(0);
                        let r = self.b.ins().isub(zero, b);
                        let ct = self.i64c(TAG_INT as i64);
                        self.store_reg(*dst, ct, r);
                        self.b.ins().jump(join, &[]);
                        self.switch(flt_blk);
                        let is_float = self.b.ins().icmp_imm_s(IntCC::Equal, c, TAG_FLOAT as i64);
                        let fok = self.new_block();
                        self.b.ins().brif(is_float, fok, &[], slow, &[]);
                        self.switch(fok);
                        let fv = self.bitcast_i64_to_f64(b);
                        let nv = self.b.ins().fneg(fv);
                        let bits = self.bitcast_f64_to_i64(nv);
                        let ct = self.i64c(TAG_FLOAT as i64);
                        self.store_reg(*dst, ct, bits);
                        self.b.ins().jump(join, &[]);
                        self.switch(slow);
                        let a = self.reg_addr(*src);
                        let d = self.reg_addr(*dst);
                        self.emit_set_pos(neg_pos);
                        self.call_rt_checked(std::mem::offset_of!(RuntimeTable, neg), &[types::I64, types::I64], &[a, d]);
                        self.b.ins().jump(join, &[]);
                        self.switch(join);
                    }
                    UnOp::Not => {
                        let a = self.reg_addr(*src);
                        let d = self.reg_addr(*dst);
                        self.call_rt_checked(std::mem::offset_of!(RuntimeTable, not_), &[types::I64, types::I64], &[a, d]);
                    }
                }
            }
            Instr::IndexGet { dst, target, index, pos } => {
                self.emit_set_pos(*pos);
                let t = self.reg_addr(*target);
                let i = self.reg_addr(*index);
                let d = self.reg_addr(*dst);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, index_get), &[types::I64, types::I64, types::I64], &[t, i, d]);
            }
            Instr::MemberGet { dst, target, name, pos } => {
                let idx = self.const_idx(name);
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let tr = self.i64c(*target as i64);
                let ni = self.i64c(idx as i64);
                let dr = self.i64c(*dst as i64);
                let ln = self.i64c(pos.line as i64);
                let cl = self.i64c(pos.col as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, member_get_op), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, tr, ni, dr, ln, cl]);
            }
            Instr::MemberSet { target, name, src, pos } => {
                self.emit_set_pos(*pos);
                let idx = self.const_idx(name);
                let (np, _len) = self.const_ptr_len(idx);
                let t = self.reg_addr(*target);
                let s = self.reg_addr(*src);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, member_set), &[types::I64, types::I64, types::I64], &[t, np, s]);
            }
            Instr::IndexSet { target, index, src, pos } => {
                self.emit_set_pos(*pos);
                let t = self.reg_addr(*target);
                let i = self.reg_addr(*index);
                let s = self.reg_addr(*src);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, index_set), &[types::I64, types::I64, types::I64], &[t, i, s]);
            }
            Instr::MakeList { dst, items } => {
                self.state.need_scratch(items.len());
                for (k, r) in items.iter().enumerate() {
                    let a = self.scratch_addr(k);
                    self.copy_reg_to(a, *r);
                }
                let sp = self.scratch_base;
                let n = self.b.ins().iconst(types::I32, items.len() as i64);
                let d = self.reg_addr(*dst);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, make_list), &[types::I64, types::I32, types::I64], &[sp, n, d]);
            }
            Instr::MakeDict { dst, pairs, pos } => {
                self.emit_set_pos(*pos);
                self.state.need_scratch(pairs.len() * 2);
                for (k, (kr, vr)) in pairs.iter().enumerate() {
                    let a = self.scratch_addr(k);
                    self.copy_reg_to(a, *kr);
                    let a2 = self.scratch_addr(pairs.len() + k);
                    self.copy_reg_to(a2, *vr);
                }
                let sp = self.scratch_base;
                let spv = self.b.ins().iadd_imm_s(self.scratch_base, (pairs.len() as i64) * 16);
                let n = self.b.ins().iconst(types::I32, pairs.len() as i64);
                let d = self.reg_addr(*dst);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, make_dict), &[types::I64, types::I64, types::I32, types::I64], &[sp, spv, n, d]);
            }
            Instr::MakeFunc { func, capture_srcs, defaults, name, dst } => {
                let mut segments: Vec<Option<(usize, usize)>> = Vec::new();
                let mut total = 0usize;
                segments.push(Some((func + self.offset, capture_srcs.len())));
                total += capture_srcs.len();
                for d in defaults {
                    match d {
                        Some((dfid, dsrcs)) => { segments.push(Some((dfid + self.offset, dsrcs.len()))); total += dsrcs.len(); }
                        None => segments.push(None),
                    }
                }
                let site_idx = self.state.make_sites.len() as u32;
                self.state.make_sites.push(MakeSite { func: func + self.offset, name: name.clone(), segments: segments.clone() });
                self.state.need_scratch(total);
                // células de captura no scratch_cells, na ordem dos segmentos
                let mut pos = 0usize;
                let all_srcs: Vec<&CaptureSrc> = {
                    let mut v: Vec<&CaptureSrc> = capture_srcs.iter().collect();
                    for d in defaults.iter().flatten() {
                        for s in &d.1 { v.push(s); }
                    }
                    v
                };
                for s in all_srcs {
                    let cell = match s {
                        CaptureSrc::Local(slot) => self.cell_ptr(self.slots_base, *slot),
                        CaptureSrc::Capture(idx) => self.cell_ptr(self.captures_base, *idx),
                    };
                    let a = self.b.ins().iadd_imm_s(self.scratch_cells_base, (pos as i64) * 8);
                    self.store64(cell, a);
                    pos += 1;
                }
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let si = self.i64c(site_idx as i64);
                let dr = self.i64c(*dst as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, make_closure), &[types::I64, types::I64, types::I64, types::I64], &[ctx, frame, si, dr]);
            }
            Instr::Call { dst, callee, args, pos } => {
                self.emit_set_pos(*pos);
                self.state.need_scratch(args.len());
                for (k, r) in args.iter().enumerate() {
                    let a = self.scratch_addr(k);
                    self.copy_reg_to(a, *r);
                }
                let cal = self.reg_addr(*callee);
                let sp = self.scratch_base;
                let n = self.b.ins().iconst(types::I32, args.len() as i64);
                let d = self.reg_addr(*dst);
                self.call_rt_checked(std::mem::offset_of!(RuntimeTable, call), &[types::I64, types::I64, types::I32, types::I64], &[cal, sp, n, d]);
            }
            Instr::MapCall { dst, target, func_arg, filter, pos, .. } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let tr = self.i64c(*target as i64);
                let fr = self.i64c(*func_arg as i64);
                let f = self.i64c(if *filter { 1 } else { 0 });
                let dr = self.i64c(*dst as i64);
                let ln = self.i64c(pos.line as i64);
                let cl = self.i64c(pos.col as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, map_call_op), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, tr, fr, f, dr, ln, cl]);
            }
            Instr::MakeClass { dst, name, parent_name, parent_reg, methods, defaults, pos } => {
                let mut total = 0usize;
                let mut msites: Vec<ClassMethodSite> = Vec::new();
                for m in methods {
                    let mut segs: Vec<Option<(usize, usize)>> = Vec::new();
                    segs.push(Some((m.func + self.offset, m.capture_srcs.len())));
                    total += m.capture_srcs.len();
                    for d in &m.defaults {
                        match d {
                            Some((dfid, dsrcs)) => { segs.push(Some((dfid + self.offset, dsrcs.len()))); total += dsrcs.len(); }
                            None => segs.push(None),
                        }
                    }
                    msites.push(ClassMethodSite { name: m.name.clone(), func: m.func + self.offset, segments: segs });
                }
                let def_site = defaults.as_ref().map(|(fid, srcs)| {
                    total += srcs.len();
                    (*fid + self.offset, srcs.len())
                });
                let site_idx = self.state.class_sites.len() as u32;
                self.state.class_sites.push(ClassSite {
                    name: name.clone(), parent_name: parent_name.clone(), methods: msites,
                    defaults: def_site, pos: (pos.line as u32, pos.col as u32),
                });
                self.state.need_scratch(total);
                let mut all_srcs: Vec<&CaptureSrc> = Vec::new();
                for m in methods {
                    for s in &m.capture_srcs { all_srcs.push(s); }
                    for d in m.defaults.iter().flatten() {
                        for s in &d.1 { all_srcs.push(s); }
                    }
                }
                if let Some((_, srcs)) = defaults {
                    for s in srcs { all_srcs.push(s); }
                }
                for (k, s) in all_srcs.iter().enumerate() {
                    let cell = match s {
                        CaptureSrc::Local(slot) => self.cell_ptr(self.slots_base, *slot),
                        CaptureSrc::Capture(idx) => self.cell_ptr(self.captures_base, *idx),
                    };
                    let a = self.b.ins().iadd_imm_s(self.scratch_cells_base, (k as i64) * 8);
                    self.store64(cell, a);
                }
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let si = self.i64c(site_idx as i64);
                let pr = self.i64c(parent_reg.map(|r| r as i64).unwrap_or(-1));
                let dr = self.i64c(*dst as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, make_class), &[types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, si, pr, dr]);
            }
            Instr::Import { names, module, alias, targets, pos } => {
                let site_idx = self.state.import_sites.len() as u32;
                self.state.import_sites.push(ImportSite {
                    module: module.clone(), names: names.clone(), alias: alias.clone(),
                    targets: targets.clone(), pos: (pos.line as u32, pos.col as u32),
                });
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let si = self.i64c(site_idx as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, import_op), &[types::I64, types::I64, types::I64], &[ctx, frame, si]);
            }
            Instr::PushHandler { catch_block, err_reg } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let cb = self.i64c(*catch_block as i64);
                let er = self.i64c(*err_reg as i64);
                self.call_host(std::mem::offset_of!(HostTable, push_handler), &[types::I64, types::I64, types::I64, types::I64], &[ctx, frame, cb, er]);
            }
            Instr::PopHandler => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                self.call_host(std::mem::offset_of!(HostTable, pop_handler), &[types::I64, types::I64], &[ctx, frame]);
            }
            Instr::PopHandlers { count } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let n = self.i64c(*count as i64);
                self.call_host(std::mem::offset_of!(HostTable, pop_handlers), &[types::I64, types::I64, types::I64], &[ctx, frame, n]);
            }
            Instr::RaiseErr { name_reg, details_reg, pos } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let nr = self.i64c(*name_reg as i64);
                let dr = self.i64c(*details_reg as i64);
                let line = self.i64c(pos.line as i64);
                let col = self.i64c(pos.col as i64);
                let res = self.call_host(std::mem::offset_of!(HostTable, raise_err), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, nr, dr, line, col]);
                self.check_status(res[0]);
            }
            Instr::FlowErr { details, pos } => {
                let idx = self.const_idx(details);
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let mi = self.i64c(idx as i64);
                let (has, line, col) = match pos {
                    Some(p) => (1i64, p.line as i64, p.col as i64),
                    None => (0i64, 0i64, 0i64),
                };
                let hp = self.i64c(has);
                let ln = self.i64c(line);
                let cl = self.i64c(col);
                let res = self.call_host(std::mem::offset_of!(HostTable, flow_err), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, mi, hp, ln, cl]);
                self.check_status(res[0]);
            }
            Instr::IterInit { items_slot, idx_slot, src } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let a = self.i64c(*items_slot as i64);
                let b = self.i64c(*idx_slot as i64);
                let s = self.i64c(*src as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, iter_init), &[types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, a, b, s]);
            }
            Instr::IterAdvance { dst, item_slot, items_slot, idx_slot } => {
                let ctx = self.ctx_v;
                let frame = self.frame_v;
                let d = self.i64c(*dst as i64);
                let a = self.i64c(*item_slot as i64);
                let b = self.i64c(*items_slot as i64);
                let c = self.i64c(*idx_slot as i64);
                self.call_host_checked(std::mem::offset_of!(HostTable, iter_advance), &[types::I64, types::I64, types::I64, types::I64, types::I64, types::I64], &[ctx, frame, d, a, b, c]);
            }
        }
    }

    fn emit_term(&mut self, term: &Term) {
        match term {
            Term::Jump(t) => {
                let b = self.blocks[*t];
                self.b.ins().jump(b, &[]);
            }
            Term::Branch { cond, then_b, else_b } => {
                let tv = self.truthy_i64(*cond);
                let nz = self.b.ins().icmp_imm_s(IntCC::NotEqual, tv, 0i64);
                let tb = self.blocks[*then_b];
                let eb = self.blocks[*else_b];
                self.b.ins().brif(nz, tb, &[], eb, &[]);
            }
            Term::Return(r) => {
                let (c, b) = self.load_reg(*r);
                let out_addr = self.add_off(self.frame_v, std::mem::offset_of!(NativeFrame, out_value) as i64);
                self.store_pair_at(out_addr, c, b);
                let z = self.b.ins().iconst(types::I32, 0i64);
                self.b.ins().return_(&[z]);
            }
            Term::Unreachable => {
                let z = self.b.ins().iconst(types::I32, 0i64);
                self.b.ins().return_(&[z]);
            }
        }
    }
}

/// Análise de inteiros conhecidos (Stage 6): registradores/slots que são
/// sempre Int — a partir de constantes, parâmetros anotados `inteiro` e
/// propagação pelas atribuições. Com o checked de anotação na fronteira,
/// a suposição é sólida.
fn analyze_ints(f: &IRFunction) -> std::collections::HashSet<usize> {
    use std::collections::HashSet;
    let offset = if f.has_esse { 1usize } else { 0usize };
    let param_slots: HashSet<usize> = (0..f.param_count)
        .filter(|&i| f.param_is_int.get(i) == Some(&true))
        .map(|i| offset + i)
        .collect();
    let mut slot_sources: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut known_slots: HashSet<usize> = param_slots.clone();
    let mut known_regs: HashSet<usize> = HashSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        // slots: anotados (sem atribuição desconhecida) ou todas as fontes conhecidas
        let mut new_slots: HashSet<usize> = HashSet::new();
        for (slot, srcs) in &slot_sources {
            if srcs.iter().all(|r| known_regs.contains(r)) {
                new_slots.insert(*slot);
            }
        }
        for slot in &param_slots {
            let bad = slot_sources.get(slot).map(|srcs| srcs.iter().any(|r| !known_regs.contains(r) && *r != usize::MAX)).unwrap_or(false);
            if !bad { new_slots.insert(*slot); }
        }
        if new_slots != known_slots { known_slots = new_slots; changed = true; }
        for blk in &f.blocks {
            for i in &blk.instrs {
                match i {
                    Instr::ConstInt { dst, .. } => { if known_regs.insert(*dst) { changed = true; } }
                    Instr::Copy { dst, src } => { if known_regs.contains(src) && known_regs.insert(*dst) { changed = true; } }
                    Instr::LoadLocal { dst, slot } => { if known_slots.contains(slot) && known_regs.insert(*dst) { changed = true; } }
                    Instr::Binary { dst, op, l, r, .. } => {
                        if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Mod)
                            && known_regs.contains(l) && known_regs.contains(r)
                            && known_regs.insert(*dst) { changed = true; }
                    }
                    Instr::Unary { op: UnOp::Neg, dst, src, .. } => {
                        if known_regs.contains(src) && known_regs.insert(*dst) { changed = true; }
                    }
                    Instr::DeclLocal { slot, src } | Instr::StoreLocal { slot, src } => {
                        let v = slot_sources.entry(*slot).or_default();
                        if !v.contains(src) { v.push(*src); changed = true; }
                    }
                    Instr::IterAdvance { item_slot, .. } => {
                        let v = slot_sources.entry(*item_slot).or_default();
                        if !v.contains(&usize::MAX) { v.push(usize::MAX); changed = true; }
                    }
                    _ => {}
                }
            }
        }
    }
    known_regs
}

fn compile_one_func(
    state: &mut CompileState,
    isa: &dyn cranelift::codegen::isa::TargetIsa,
    ctrl: &mut ControlPlane,
    global_id: usize,
    f: &IRFunction,
    offset: usize,
) -> Result<(Vec<u8>, String), String> {
    let mut sig = Signature::new(host_call_conv());
    sig.params.push(AbiParam::new(types::I64));
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I32));
    let mut func = cranelift::codegen::ir::Function::with_name_signature(UserFuncName::user(0, global_id as u32), sig);
    let mut fbcx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fbcx);
    let mut blocks: Vec<Block> = Vec::new();
    for _ in &f.blocks {
        blocks.push(b.create_block());
    }
    // blocos de captura (PushHandler) desta função
    let mut catch_blocks: Vec<(i32, Block)> = Vec::new();
    for blk in &f.blocks {
        for i in &blk.instrs {
            if let Instr::PushHandler { catch_block, .. } = i {
                if !catch_blocks.iter().any(|(id, _)| *id as usize == *catch_block) {
                    catch_blocks.push((*catch_block as i32, blocks[*catch_block]));
                }
            }
        }
    }
    b.switch_to_block(blocks[0]);
    b.append_block_params_for_function_params(blocks[0]);
    let ctx_v = b.block_params(blocks[0])[0];
    let frame_v = b.block_params(blocks[0])[1];
    let load_field = |b: &mut FunctionBuilder, off: usize| -> ClValue {
        b.ins().load(types::I64, MemFlagsData::new(), frame_v, off as i32)
    };
    // bases carregadas uma vez (dominam todos os blocos)
    let regs_base = load_field(&mut b, std::mem::offset_of!(NativeFrame, regs));
    let slots_base = load_field(&mut b, std::mem::offset_of!(NativeFrame, slots));
    let captures_base = load_field(&mut b, std::mem::offset_of!(NativeFrame, captures));
    let scratch_base = load_field(&mut b, std::mem::offset_of!(NativeFrame, scratch));
    let scratch_cells_base = load_field(&mut b, std::mem::offset_of!(NativeFrame, scratch_cells));
    let host_base = {
        let a = b.ins().iadd_imm_s(ctx_v, std::mem::offset_of!(NativeCtx, host) as i64);
        b.ins().load(types::I64, MemFlagsData::new(), a, 0i32)
    };
    let consts_base = {
        let a = b.ins().iadd_imm_s(ctx_v, std::mem::offset_of!(NativeCtx, consts) as i64);
        b.ins().load(types::I64, MemFlagsData::new(), a, 0i32)
    };
    let rt_base = b.ins().load(types::I64, MemFlagsData::new(), host_base, 0i32);
    let mut cg = CG {
        b, blocks, ctx_v, frame_v, regs_base, slots_base, captures_base,
        scratch_base, scratch_cells_base, consts_base, host_base, rt_base,
        sigs: HashMap::new(), error_block: None, catch_blocks,
        stack_slot: None,
        known_regs: analyze_ints(f),
        state, offset,
    };
    // bloco de despacho de erros criado agora, preenchido no fim
    let err_blk = cg.b.create_block();
    cg.error_block = Some(err_blk);
    for (bi, blk) in f.blocks.iter().enumerate() {
        if bi > 0 {
            cg.switch(cg.blocks[bi]);
        }
        for instr in &blk.instrs {
            cg.emit_instr(instr);
        }
        cg.emit_term(&blk.term);
    }
    cg.switch(err_blk);
    cg.fill_error_block_body();
    cg.b.seal_all_blocks();
    cg.b.finalize(isa.frontend_config());
    let text = func.to_string();
    let mut ctx2 = Context::new();
    ctx2.func = func;
    #[cfg(debug_assertions)]
    ctx2.verify(isa).map_err(|e| format!("função {}#{}: {}", f.name, global_id, e))?;
    let compiled = ctx2.compile(isa, ctrl).map_err(|e| format!("função {}#{}: {:?}", f.name, global_id, e))?;
    if !compiled.buffer.relocs().is_empty() {
        return Err(format!("função {}#{}: relocações inesperadas no código gerado", f.name, global_id));
    }
    Ok((compiled.code_buffer().to_vec(), text))
}

fn write_segments(w: &mut W, segs: &[Option<(usize, usize)>]) {
    w.u32(segs.len() as u32);
    for s in segs {
        match s {
            Some((fid, count)) => { w.u8(1); w.u32(*fid as u32); w.u32(*count as u32); }
            None => w.u8(0),
        }
    }
}

fn read_segments(r: &mut R) -> Result<Vec<Option<(usize, usize)>>, String> {
    let n = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..n {
        match r.u8()? {
            1 => {
                let f = r.u32()? as usize;
                let c = r.u32()? as usize;
                out.push(Some((f, c)));
            }
            _ => out.push(None),
        }
    }
    Ok(out)
}

/// Compila todos os módulos para a seção nativa (+ textos CLIF e código para --emit-asm).
pub fn build_native_section(modules: &[(String, IRModule)], bytecode: &[u8]) -> Result<(Vec<u8>, Vec<(String, Vec<u8>)>), String> {
    use cranelift::codegen::settings;
    use target_lexicon::Triple;
    let fb = settings::builder();
    let flags = settings::Flags::new(fb);
    let isa = isa::lookup(Triple::host())
        .map_err(|e| format!("backend nativo indisponível nesta plataforma: {}", e))?
        .finish(flags)
        .map_err(|e| format!("backend nativo indisponível nesta plataforma: {:?}", e))?;
    let mut ctrl = ControlPlane::default();
    let mut state = CompileState {
        pool: ConstPool::default(),
        make_sites: Vec::new(),
        class_sites: Vec::new(),
        import_sites: Vec::new(),
        scratch_needed: 16,
    };
    let mut metas: Vec<FuncMeta> = Vec::new();
    let mut codes: Vec<Vec<u8>> = Vec::new();
    let mut texts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut module_mains: Vec<(String, usize)> = Vec::new();
    let mut offset = 0usize;
    for (mod_name, module) in modules {
        module_mains.push((mod_name.clone(), offset));
        let mod_start = offset;
        for f in &module.functions {
            let gid = offset;
            let (code, text) = compile_one_func(&mut state, &*isa, &mut ctrl, gid, f, mod_start)?;
            texts.push((text, code.clone()));
            metas.push(FuncMeta {
                name: f.name.clone(),
                file: module.file.clone(),
                has_esse: f.has_esse,
                param_count: f.param_count,
                param_is_int: f.param_is_int.clone(),
                variadic_at: f.variadic_at,
                num_slots: f.num_slots,
                num_regs: f.num_regs,
                shared_slots: shared_slots_of(f),
                scratch_needed: scratch_of(f),
            });
            codes.push(code);
            offset += 1;
        }
    }
    let mut w = W { buf: Vec::new() };
    w.buf.extend_from_slice(b"NEBNTV2");
    w.u32(metas.len() as u32);
    for (i, m) in metas.iter().enumerate() {
        w.s(&m.name);
        w.s(&m.file);
        w.u8(if m.has_esse { 1 } else { 0 });
        w.u32(m.param_count as u32);
        w.u32(m.param_is_int.len() as u32);
        for b in &m.param_is_int { w.u8(if *b { 1 } else { 0 }); }
        w.u32(m.variadic_at.map(|k| k as u32 + 1).unwrap_or(0));
        w.u32(m.num_slots as u32);
        w.u32(m.num_regs as u32);
        w.u32(m.scratch_needed as u32);
        w.u32(m.shared_slots.len() as u32);
        for s in &m.shared_slots { w.u32(*s); }
        w.u32(codes[i].len() as u32);
        w.buf.extend_from_slice(&codes[i]);
    }
    w.u32(state.pool.strings.len() as u32);
    for s in &state.pool.strings { w.s(s); }
    w.u32(state.make_sites.len() as u32);
    for s in &state.make_sites {
        w.u32(s.func as u32);
        w.s(&s.name);
        write_segments(&mut w, &s.segments);
    }
    w.u32(state.class_sites.len() as u32);
    for s in &state.class_sites {
        w.s(&s.name);
        match &s.parent_name { Some(n) => { w.u8(1); w.s(n); } None => w.u8(0) }
        w.u32(s.pos.0);
        w.u32(s.pos.1);
        w.u32(s.methods.len() as u32);
        for m in &s.methods {
            w.s(&m.name);
            w.u32(m.func as u32);
            write_segments(&mut w, &m.segments);
        }
        match &s.defaults {
            Some((fid, count)) => { w.u8(1); w.u32(*fid as u32); w.u32(*count as u32); }
            None => w.u8(0),
        }
    }
    w.u32(state.import_sites.len() as u32);
    for s in &state.import_sites {
        w.s(&s.module);
        w.u32(s.pos.0);
        w.u32(s.pos.1);
        match &s.alias { Some(a) => { w.u8(1); w.s(a); } None => w.u8(0) }
        w.u32(s.names.len() as u32);
        for n in &s.names { w.s(n); }
        w.u32(s.targets.len() as u32);
        for (n, res) in &s.targets {
            w.s(n);
            match res {
                DeclRes::Local(slot) => { w.u8(0); w.u32(*slot as u32); }
                DeclRes::Global => w.u8(1),
            }
        }
    }
    w.u32(module_mains.len() as u32);
    for (n, mf) in &module_mains {
        w.s(n);
        w.u32(*mf as u32);
    }
    w.u32(state.scratch_needed as u32);
    w.s(&modules[0].1.file);
    w.buf.extend_from_slice(&(bytecode.len() as u64).to_le_bytes());
    w.buf.extend_from_slice(bytecode);
    Ok((w.buf, texts))
}

fn decode_native_section(section: &[u8]) -> Result<(NativeProgram, Vec<Vec<u8>>), String> {
    let mut r = R { buf: section, pos: 0 };
    if r.take(7)? != b"NEBNTV2" { return Err("seção nativa inválida: cabeçalho".to_string()); }
    let nf = r.u32()?;
    let mut metas = Vec::new();
    let mut codes = Vec::new();
    for _ in 0..nf {
        let name = r.s()?;
        let file = r.s()?;
        let has_esse = r.u8()? != 0;
        let param_count = r.u32()? as usize;
        let npint = r.u32()?;
        let mut param_is_int = Vec::new();
        for _ in 0..npint { param_is_int.push(r.u8()? != 0); }
        let variadic_at = match r.u32()? { 0 => None, v => Some(v as usize - 1) };
        let num_slots = r.u32()? as usize;
        let num_regs = r.u32()? as usize;
        let scratch_needed = r.u32()? as usize;
        let ns = r.u32()?;
        let mut shared_slots = Vec::new();
        for _ in 0..ns { shared_slots.push(r.u32()?); }
        let clen = r.u32()? as usize;
        let code = r.take(clen)?.to_vec();
        metas.push(FuncMeta {
            name, file: Rc::from(file.as_str()), has_esse, param_count, param_is_int, variadic_at,
            num_slots, num_regs, shared_slots, scratch_needed,
        });
        codes.push(code);
    }
    let nconsts = r.u32()?;
    let mut const_strings = Vec::new();
    for _ in 0..nconsts { const_strings.push(r.s()?); }
    let nmake = r.u32()?;
    let mut make_sites = Vec::new();
    for _ in 0..nmake {
        let func = r.u32()? as usize;
        let name = r.s()?;
        let segments = read_segments(&mut r)?;
        make_sites.push(MakeSite { func, name, segments });
    }
    let nclass = r.u32()?;
    let mut class_sites = Vec::new();
    for _ in 0..nclass {
        let name = r.s()?;
        let parent_name = if r.u8()? != 0 { Some(r.s()?) } else { None };
        let pline = r.u32()?;
        let pcol = r.u32()?;
        let nm = r.u32()?;
        let mut methods = Vec::new();
        for _ in 0..nm {
            let mname = r.s()?;
            let func = r.u32()? as usize;
            let segments = read_segments(&mut r)?;
            methods.push(ClassMethodSite { name: mname, func, segments });
        }
        let defaults = if r.u8()? != 0 {
            let fid = r.u32()? as usize;
            let c = r.u32()? as usize;
            Some((fid, c))
        } else { None };
        class_sites.push(ClassSite { name, parent_name, methods, defaults, pos: (pline, pcol) });
    }
    let nimp = r.u32()?;
    let mut import_sites = Vec::new();
    for _ in 0..nimp {
        let module = r.s()?;
        let pline = r.u32()?;
        let pcol = r.u32()?;
        let alias = if r.u8()? != 0 { Some(r.s()?) } else { None };
        let nn = r.u32()?;
        let mut names = Vec::new();
        for _ in 0..nn { names.push(r.s()?); }
        let nt = r.u32()?;
        let mut targets = Vec::new();
        for _ in 0..nt {
            let n = r.s()?;
            let res = match r.u8()? {
                0 => DeclRes::Local(r.u32()? as usize),
                _ => DeclRes::Global,
            };
            targets.push((n, res));
        }
        import_sites.push(ImportSite { module, names, alias, targets, pos: (pline, pcol) });
    }
    let nmod = r.u32()?;
    let mut module_mains: HashMap<String, usize> = HashMap::new();
    for _ in 0..nmod {
        let n = r.s()?;
        let mf = r.u32()? as usize;
        module_mains.insert(n, mf);
    }
    let scratch_size = r.u32()? as usize;
    let main_file = r.s()?;
    let blen_bytes = r.take(8)?;
    let blen = u64::from_le_bytes(blen_bytes.try_into().unwrap()) as usize;
    let bytecode = r.take(blen)?.to_vec();
    if r.pos != section.len() { return Err("seção nativa corrompida: bytes extras".to_string()); }
    // entradas das constantes sobre um buffer único e estável
    let mut storage: Vec<u8> = Vec::new();
    let mut entries: Vec<(usize, u32)> = Vec::new();
    for s in &const_strings {
        entries.push((storage.len(), s.len() as u32));
        storage.extend_from_slice(s.as_bytes());
        storage.push(0);
    }
    // o buffer precisa viver enquanto as entradas forem usadas: vazamento intencional único por programa
    let leaked: &'static [u8] = Box::leak(storage.into_boxed_slice());
    let base = leaked.as_ptr() as usize;
    let const_entries: Vec<ConstEntry> = entries.iter().map(|(off, len)| ConstEntry {
        ptr: (base + off) as *const u8,
        len: *len,
        _pad: 0,
    }).collect();
    let program = NativeProgram {
        funcs: metas,
        code_ptrs: Vec::new(),
        code_memory: std::ptr::null_mut(),
        const_strings,
        const_entries,
        make_sites,
        class_sites,
        import_sites,
        module_mains,
        main_file: Rc::from(main_file.as_str()),
        scratch_size,
        bytecode,
    };
    Ok((program, codes))
}

// ---------- loader (único unsafe fora de nebrt::ffi, isolado aqui) ----------

#[cfg(windows)]
mod loader {
    use std::ffi::c_void;
    extern "system" {
        fn VirtualAlloc(addr: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
        fn VirtualProtect(addr: *mut c_void, size: usize, new_protect: u32, old: *mut u32) -> i32;
    }
    const MEM_COMMIT: u32 = 0x1000;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_EXECUTE_READ: u32 = 0x20;
    pub fn alloc_code(total: usize) -> Result<*mut u8, String> {
        // SAFETY: alocamos `total` bytes RW; a proteção vira RX em protect_code.
        let p = unsafe { VirtualAlloc(std::ptr::null_mut(), total, MEM_COMMIT, PAGE_READWRITE) };
        if p.is_null() { return Err("falha ao alocar memória para o código nativo".to_string()); }
        Ok(p as *mut u8)
    }
    pub fn protect_code(base: *mut u8, total: usize) -> Result<(), String> {
        let mut old: u32 = 0;
        // SAFETY: base/total vêm de alloc_code; viramos RX (nunca RW+RX ao mesmo tempo).
        let ok = unsafe { VirtualProtect(base as *mut c_void, total, PAGE_EXECUTE_READ, &mut old) };
        if ok == 0 { return Err("falha ao proteger o código nativo (VirtualProtect)".to_string()); }
        Ok(())
    }
}

#[cfg(unix)]
mod loader {
    use std::ffi::c_void;
    extern "C" {
        fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
        fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
    }
    const PROT_READ: i32 = 1;
    const PROT_WRITE: i32 = 2;
    const PROT_EXEC: i32 = 4;
    #[cfg(target_os = "macos")]
    const MAP_FLAGS: i32 = 0x02 | 0x1000; // MAP_PRIVATE | MAP_ANON
    #[cfg(not(target_os = "macos"))]
    const MAP_FLAGS: i32 = 0x02 | 0x20; // MAP_PRIVATE | MAP_ANONYMOUS (Linux)
    pub fn alloc_code(total: usize) -> Result<*mut u8, String> {
        // SAFETY: mmap anônimo RW; mprotect vira RX em protect_code.
        let p = unsafe { mmap(std::ptr::null_mut(), total, PROT_READ | PROT_WRITE, MAP_FLAGS, -1, 0) };
        if p.is_null() || p as isize == -1 { return Err("falha ao alocar memória para o código nativo (mmap)".to_string()); }
        Ok(p as *mut u8)
    }
    pub fn protect_code(base: *mut u8, total: usize) -> Result<(), String> {
        // SAFETY: base/total vêm de alloc_code.
        let rc = unsafe { mprotect(base as *mut std::ffi::c_void, total, PROT_READ | PROT_EXEC) };
        if rc != 0 { return Err("falha ao proteger o código nativo (mprotect)".to_string()); }
        Ok(())
    }
}

#[cfg(not(any(windows, unix)))]
mod loader {
    pub fn alloc_code(_total: usize) -> Result<*mut u8, String> {
        Err("backend nativo não suportado nesta plataforma".to_string())
    }
    pub fn protect_code(_base: *mut u8, _total: usize) -> Result<(), String> {
        Err("backend nativo não suportado nesta plataforma".to_string())
    }
}

fn align16(x: usize) -> usize { (x + 15) & !15 }

// ---------- interpretador hospedeiro ----------

#[repr(C)]
struct FrameOwner {
    // repr(C) + frame em primeiro: o ponteiro para `frame` é também o
    // ponteiro para o FrameOwner inteiro (usado pelos helpers).
    frame: NativeFrame,
    regs: Vec<TValue>,
    slots_ptrs: Vec<*mut TValue>,
    cells: Vec<Option<Box<TValue>>>,
    cells_inline: Vec<TValue>,
    scratch: Vec<TValue>,
    scratch_cells: Vec<*mut TValue>,
    captures_ptrs: Vec<*mut TValue>,
    handlers: Vec<(i32, usize)>,
    overlay: HashMap<String, Value>,
    globals_rc: Rc<RefCell<Globals>>,
}

pub struct NativeInterp {
    program: Rc<NativeProgram>,
    ctx: Box<NativeCtx>,
    depth: usize,
    importing: Vec<String>,
    live_globals: Vec<Rc<RefCell<Globals>>>,
    regs_pool: Vec<Vec<TValue>>,
    scratch_pool: Vec<Vec<TValue>>,
    scratch_cells_pool: Vec<Vec<*mut TValue>>,
    slots_pool: Vec<Vec<*mut TValue>>,
    inline_pool: Vec<Vec<TValue>>,
    cells_pool: Vec<Vec<Option<Box<TValue>>>>,
    owner_pool: Vec<Box<FrameOwner>>,
    member_cache: HashMap<(usize, usize, usize), Value>,
}

thread_local! {
    static CURRENT: Cell<*mut NativeInterp> = const { Cell::new(std::ptr::null_mut()) };
}

fn null_tv() -> TValue { TValue { tag: TAG_NULL, _pad: 0, bits: 0 } }

fn neberror_from_parts() -> NebError {
    let (name, details, file, line, col) = ffi::last_error_parts();
    let pos = if line > 0 { Some(Pos::new(line as usize, col as usize)) } else { None };
    let name = if name.is_empty() { "Erro em Tempo de Execução".to_string() } else { name };
    NebError::new(&name, details, &file, pos)
}

impl NativeInterp {
    fn instantiate_native(&mut self, class: &Rc<Class>, args: Vec<Value>, pos: Pos) -> IResult {
        let inst = Rc::new(RefCell::new(nebrt::value::Instance { class: class.clone(), fields: HashMap::new() }));
        let inst_val = Value::Instance(inst.clone());
        let mut chain: Vec<Rc<Class>> = Vec::new();
        let mut cur = Some(class.clone());
        while let Some(c) = cur { cur = c.parent.clone(); chain.push(c); }
        for c in chain.iter().rev() {
            if let Some(m) = c.native_methods.get("__defaults__") {
                let clos = make_bound(m, inst_val.clone());
                if let Value::NativeClosure(nc) = clos {
                    self.exec_native(&nc, Vec::new(), pos)?;
                }
            }
        }
        let ctor = find_native_method(self, class, "construtor")
            .or_else(|| find_native_method(self, class, "principal"));
        match ctor {
            Some(m) => {
                let clos = make_bound(&m, inst_val.clone());
                if let Value::NativeClosure(nc) = clos {
                    self.exec_native(&nc, args, pos)?;
                }
                Ok(inst_val)
            }
            None => {
                if !args.is_empty() {
                    return Err(NebError::runtime(format!("A classe '{}' não aceita argumentos no construtor", class.name), &self.program.main_file, Some(pos)));
                }
                Ok(inst_val)
            }
        }
    }

    fn dispatch_value(&mut self, cal: Value, args: Vec<Value>, pos: Pos) -> IResult {
        match cal {
            Value::Class(cls) => self.instantiate_native(&cls, args, pos),
            Value::NativeClosure(c) => self.exec_native(&c, args, pos),
            Value::Native(f) => {
                let file = self.program.main_file.to_string();
                f(args).map_err(|e| e.to_neb_error(&file, Some(pos)))
            }
            Value::IRClosure(_) | Value::Func(_) => Err(NebError::runtime(
                "chamada de função não suportada no backend nativo",
                &self.program.main_file, Some(pos))),
            _ => Err(NebError::runtime("Tentativa de chamar um valor que não é função", &self.program.main_file, Some(pos))),
        }
    }

    fn exec_native(&mut self, clos: &NativeClosure, args: Vec<Value>, pos: Pos) -> IResult {
        let meta = self.program.funcs[clos.func].clone();
        let provided = args.len();
        if let Some(k) = meta.variadic_at {
            let req_k = {
                let mut r = k;
                while r > 0 && matches!(clos.default_closures.get(r - 1), Some(Some(_))) { r -= 1; }
                r
            };
            if provided < req_k {
                return Err(NebError::runtime(format!("Função '{}' esperava {} ou mais argumento(s), recebeu {}", meta.name, req_k, provided), &meta.file, Some(pos)));
            }
        } else {
            let req = {
                let mut r = meta.param_count;
                while r > 0 && matches!(clos.default_closures.get(r - 1), Some(Some(_))) { r -= 1; }
                r
            };
            if provided > meta.param_count || provided < req {
                let esperado = if req == meta.param_count { format!("{}", meta.param_count) } else { format!("entre {} e {}", req, meta.param_count) };
                return Err(NebError::runtime(format!("Função '{}' esperava {} argumento(s), recebeu {}", meta.name, esperado, provided), &meta.file, Some(pos)));
            }
        }
        if self.depth >= 2000 {
            return Err(NebError::runtime("Limite de recursão excedido", &meta.file, Some(pos)));
        }
        // valores dos parâmetros (padrões avaliados por chamada)
        let mut param_vals: Vec<Value> = Vec::new();
        let mut it = args.into_iter();
        for i in 0..meta.param_count {
            if meta.variadic_at == Some(i) {
                let rest: Vec<Value> = it.by_ref().collect();
                param_vals.push(Value::List(Rc::new(RefCell::new(rest))));
            } else if i < provided {
                param_vals.push(it.next().unwrap());
            } else if let Some(Some(dv)) = clos.default_closures.get(i) {
                let v = self.dispatch_value(dv.clone(), Vec::new(), pos)?;
                param_vals.push(v);
            } else {
                param_vals.push(Value::Null);
            }
            if meta.param_is_int.get(i) == Some(&true) {
                let v = param_vals.last().unwrap();
                if !matches!(v, Value::Int(_)) {
                    return Err(NebError::runtime(format!("argumento {} de '{}' esperado inteiro", i + 1, meta.name), &meta.file, Some(pos)));
                }
            }
        }
        self.depth += 1;
        let r = self.run_frame(clos, &meta, param_vals, pos);
        self.depth -= 1;
        r
    }

    fn run_frame(&mut self, clos: &NativeClosure, meta: &FuncMeta, param_vals: Vec<Value>, _pos: Pos) -> IResult {
        let scratch_n = meta.scratch_needed.max(1);
        let mut regs = self.regs_pool.pop().unwrap_or_default();
        regs.clear();
        regs.resize(meta.num_regs.max(1), null_tv());
        let mut scratch = self.scratch_pool.pop().unwrap_or_default();
        scratch.clear();
        scratch.resize(scratch_n, null_tv());
        let mut scratch_cells = self.scratch_cells_pool.pop().unwrap_or_default();
        scratch_cells.clear();
        scratch_cells.resize(scratch_n, std::ptr::null_mut());
        let mut cells_inline = self.inline_pool.pop().unwrap_or_default();
        cells_inline.clear();
        cells_inline.resize(meta.num_slots, null_tv());
        let mut cells: Vec<Option<Box<TValue>>> = self.cells_pool.pop().unwrap_or_default();
        cells.clear();
        cells.resize_with(meta.num_slots, || None);
        let mut slots_ptrs: Vec<*mut TValue> = self.slots_pool.pop().unwrap_or_default();
        slots_ptrs.clear();
        for slot in 0..meta.num_slots {
            if meta.shared_slots.contains(&(slot as u32)) {
                let p = Box::into_raw(Box::new(null_tv()));
                cells[slot] = Some(unsafe { Box::from_raw(p) });
                slots_ptrs.push(p);
            } else {
                // SAFETY: cells_inline tem num_slots elementos e nunca realoca durante o frame.
                let p = unsafe { cells_inline.as_mut_ptr().add(slot) };
                slots_ptrs.push(p);
            }
        }
        let mut owner = self.owner_pool.pop().unwrap_or_else(|| {
            Box::new(FrameOwner {
                frame: NativeFrame {
                    regs: std::ptr::null_mut(),
                    slots: std::ptr::null_mut(),
                    captures: std::ptr::null(),
                    scratch: std::ptr::null_mut(),
                    scratch_cells: std::ptr::null_mut(),
                    globals: std::ptr::null(),
                    handlers: std::ptr::null_mut(),
                    overlay: std::ptr::null_mut(),
                    out_value: null_tv(),
                    last_err_reg: 0,
                    func_id: 0,
                    is_main: 0,
                },
                regs: Vec::new(),
                slots_ptrs: Vec::new(),
                cells: Vec::new(),
                cells_inline: Vec::new(),
                scratch: Vec::new(),
                scratch_cells: Vec::new(),
                captures_ptrs: Vec::new(),
                handlers: Vec::new(),
                overlay: HashMap::new(),
                globals_rc: clos.globals.clone(),
            })
        });
        owner.frame = NativeFrame {
            regs: std::ptr::null_mut(),
            slots: std::ptr::null_mut(),
            captures: std::ptr::null(),
            scratch: std::ptr::null_mut(),
            scratch_cells: std::ptr::null_mut(),
            globals: std::ptr::null(),
            handlers: std::ptr::null_mut(),
            overlay: std::ptr::null_mut(),
            out_value: null_tv(),
            last_err_reg: 0,
            func_id: clos.func as u32,
            is_main: if meta.name == "<main>" { 1 } else { 0 },
        };
        owner.regs = regs;
        owner.scratch = scratch;
        owner.scratch_cells = scratch_cells;
        owner.cells = cells;
        owner.cells_inline = cells_inline;
        owner.slots_ptrs = slots_ptrs;
        owner.captures_ptrs = clos.captures.clone();
        owner.handlers.clear();
        owner.overlay.clear();
        owner.globals_rc = clos.globals.clone();
        let offset = if meta.has_esse { 1 } else { 0 };
        if meta.has_esse {
            if let Some(bound) = &clos.bound {
                if !owner.slots_ptrs.is_empty() {
                    let tv = ffi::value_to_tvalue(bound.clone());
                    // SAFETY: slots_ptrs aponta para células válidas do frame.
                    unsafe { *owner.slots_ptrs[0] = tv };
                }
            }
        }
        for (i, v) in param_vals.into_iter().enumerate() {
            let slot = offset + i;
            if slot < owner.slots_ptrs.len() {
                let tv = ffi::value_to_tvalue(v);
                // SAFETY: idem acima.
                unsafe { *owner.slots_ptrs[slot] = tv };
            }
        }
        owner.frame.regs = owner.regs.as_mut_ptr();
        owner.frame.slots = owner.slots_ptrs.as_mut_ptr();
        owner.frame.captures = owner.captures_ptrs.as_ptr();
        owner.frame.scratch = owner.scratch.as_mut_ptr();
        owner.frame.scratch_cells = owner.scratch_cells.as_mut_ptr();
        owner.frame.globals = Rc::as_ptr(&owner.globals_rc) as *const std::ffi::c_void;
        owner.frame.handlers = &mut owner.handlers as *mut _ as *mut std::ffi::c_void;
        owner.frame.overlay = &mut owner.overlay as *mut _ as *mut std::ffi::c_void;
        owner.frame.globals = Rc::as_ptr(&owner.globals_rc) as *const std::ffi::c_void;
        let code_ptr = self.program.code_ptrs[clos.func];
        // SAFETY: code_ptr aponta para o código RX carregado pelo loader, cuja
        // assinatura gerada é (ctx, frame) -> i32 com convenção Host (= extern "C").
        let f: extern "C" fn(i64, i64) -> i32 = unsafe { std::mem::transmute(code_ptr) };
        let ctx_ptr = &*self.ctx as *const NativeCtx as i64;
        let frame_ptr = &mut owner.frame as *mut NativeFrame as i64;
        let status = f(ctx_ptr, frame_ptr);
        let result: IResult = if status != 0 {
            Err(neberror_from_parts())
        } else {
            let out_tv = owner.frame.out_value;
            let r = unsafe { ffi::tvalue_to_value(&out_tv) };
            unsafe { ffi::release_tvalue(&out_tv) };
            Ok(r)
        };
        // libera células restantes (não promovidas) e devolve os buffers aos pools;
        // as promovidas (None) foram vazadas de propósito para os fechamentos.
        for e in owner.cells.iter_mut() { *e = None; }
        self.regs_pool.push(std::mem::take(&mut owner.regs));
        self.scratch_pool.push(std::mem::take(&mut owner.scratch));
        self.scratch_cells_pool.push(std::mem::take(&mut owner.scratch_cells));
        self.slots_pool.push(std::mem::take(&mut owner.slots_ptrs));
        self.inline_pool.push(std::mem::take(&mut owner.cells_inline));
        self.cells_pool.push(std::mem::take(&mut owner.cells));
        self.owner_pool.push(owner);
        result
    }
}

// ---------- helpers chamados pelo código gerado ----------

fn owner_of(frame_ptr: i64) -> &'static mut FrameOwner {
    // SAFETY: todo frame passado ao código gerado nasce de FrameOwner caixado
    // pelo despachante e vive durante toda a chamada nativa.
    unsafe { &mut *(frame_ptr as *mut FrameOwner) }
}
fn interp_of(ctx_ptr: i64) -> &'static mut NativeInterp {
    // SAFETY: ctx.interp aponta para o NativeInterp dono da execução atual.
    let ctx = unsafe { &*(ctx_ptr as *const NativeCtx) };
    unsafe { &mut *(ctx.interp as *mut NativeInterp) }
}
fn reg_value(owner: &FrameOwner, reg: usize) -> Value {
    let t = owner.regs.get(reg).copied().unwrap_or_else(null_tv);
    unsafe { ffi::tvalue_to_value(&t) }
}
fn set_reg(owner: &mut FrameOwner, reg: usize, v: Value) {
    if reg < owner.regs.len() {
        let old = owner.regs[reg];
        owner.regs[reg] = ffi::value_to_tvalue(v);
        unsafe { ffi::release_tvalue(&old) };
    }
}
fn error_parts_here(name: &str, details: String, file: &str, pos: Pos) -> i32 {
    ffi::set_last_error_parts(name, &details, file, pos.line as i64, pos.col as i64);
    1
}

fn cur_file(interp: &NativeInterp, owner: &FrameOwner) -> Rc<str> {
    interp.program.funcs[owner.frame.func_id as usize].file.clone()
}

extern "C" fn h_set_pos(ctx: i64, frame: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let f = cur_file(interp, owner);
    ffi::set_cur_position(&f, line, col);
    0
}

extern "C" fn h_load_global(ctx: i64, frame: i64, name_idx: i64, dst_reg: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let name: &str = &interp.program.const_strings[name_idx as usize];
    let v = match owner.overlay.get(name) {
        Some(v) => Some(v.clone()),
        None => owner.globals_rc.borrow().vars.get(name).cloned(),
    };
    match v {
        Some(v) => { set_reg(owner, dst_reg as usize, v); 0 }
        None => { let f = cur_file(interp, owner); error_parts_here("Erro de Nome", format!("Nome '{}' não está definido: declare a variável antes de usar (ex.: declarar {} = ...)", name, name), &f, Pos::new(line as usize, col as usize)) },
    }
}

extern "C" fn h_store_global(ctx: i64, frame: i64, name_idx: i64, src_reg: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let name: &str = &interp.program.const_strings[name_idx as usize];
    let v = reg_value(owner, src_reg as usize);
    if let Some(slot) = owner.overlay.get_mut(name) {
        *slot = v;
        return 0;
    }
    {
        let mut g = owner.globals_rc.borrow_mut();
        if g.consts.contains(name) {
            let f = cur_file(interp, owner);
            return error_parts_here("Erro em Tempo de Execução", format!("Não é possível reatribuir a constante '{}'", name), &f, Pos::new(line as usize, col as usize));
        }
        match g.vars.get_mut(name) {
            Some(slot) => *slot = v,
            None => { g.vars.insert(name.to_string(), v); }
        }
    }
    0
}

extern "C" fn h_decl_global(ctx: i64, frame: i64, name_idx: i64, src_reg: i64, constant: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let name = interp.program.const_strings[name_idx as usize].clone();
    let v = reg_value(owner, src_reg as usize);
    let mut g = owner.globals_rc.borrow_mut();
    g.vars.insert(name.clone(), v);
    if constant != 0 { g.consts.insert(name); } else { g.consts.remove(&name); }
    0
}

extern "C" fn h_decl_cell(ctx: i64, frame: i64, slot: i64, src_reg: i64) -> i32 {
    let owner = owner_of(frame);
    let interp = interp_of(ctx);
    let slot = slot as usize;
    let src = match owner.regs.get(src_reg as usize) { Some(t) => *t, None => null_tv() };
    if slot >= owner.cells.len() { return 0; }
    let shared = {
        let meta = &interp.program.funcs[owner.frame.func_id as usize];
        meta.shared_slots.contains(&(slot as u32))
    };
    if shared {
        // célula nova; a anterior pode estar capturada por fechamentos: vaza de propósito
        if let Some(old) = owner.cells[slot].take() {
            let _ = Box::into_raw(old);
        }
        let b = Box::new(src);
        let p = Box::into_raw(b);
        owner.cells[slot] = Some(unsafe { Box::from_raw(p) });
        owner.slots_ptrs[slot] = p;
    } else if slot < owner.slots_ptrs.len() {
        // SAFETY: slots_ptrs aponta para células válidas do frame.
        unsafe { *owner.slots_ptrs[slot] = src };
    }
    0
}

extern "C" fn h_load_super(ctx: i64, frame: i64, dst_reg: i64, kind: i64, idx: i64, line: i64, col: i64) -> i32 {
    let owner = owner_of(frame);
    let esse_tv = match kind {
        0 => {
            if owner.slots_ptrs.is_empty() { null_tv() } else { unsafe { *owner.slots_ptrs[0] } }
        }
        1 => {
            let i = idx as usize;
            match owner.captures_ptrs.get(i) {
                Some(p) => unsafe { **p },
                None => null_tv(),
            }
        }
        _ => null_tv(),
    };
    let esse = unsafe { ffi::tvalue_to_value(&esse_tv) };
    match esse {
        Value::Instance(inst) => {
            let parent_opt = inst.borrow().class.parent.clone();
            match parent_opt {
                Some(parent) => {
                    set_reg(owner, dst_reg as usize, Value::SuperInst(inst, parent));
                    0
                }
                None => { let f = cur_file(interp_of(ctx), owner); error_parts_here("Erro em Tempo de Execução", "'super' usado fora de classe com herança".to_string(), &f, Pos::new(line as usize, col as usize)) },
            }
        }
        _ => { let f = cur_file(interp_of(ctx), owner); error_parts_here("Erro em Tempo de Execução", "'super' só pode ser usado em método de instância".to_string(), &f, Pos::new(line as usize, col as usize)) },
    }
}

fn find_native_method(interp: &NativeInterp, class: &Rc<Class>, name: &str) -> Option<Rc<NativeClosure>> {
    if let Some(m) = class.native_methods.get(name) { return Some(m.clone()); }
    if let Some(p) = &class.parent { return find_native_method(interp, p, name); }
    None
}

fn make_bound(template: &Rc<NativeClosure>, bound: Value) -> Value {
    Value::NativeClosure(Rc::new(NativeClosure {
        name: template.name.clone(),
        func: template.func,
        captures: template.captures.clone(),
        default_closures: template.default_closures.clone(),
        bound: Some(bound),
        globals: template.globals.clone(),
    }))
}

extern "C" fn h_member_get_op(ctx: i64, frame: i64, target_reg: i64, name_idx: i64, dst_reg: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let name: &str = &interp.program.const_strings[name_idx as usize];
    let t = reg_value(owner, target_reg as usize);
    let r: IResult = match &t {
        Value::Instance(inst) => {
            if let Some(v) = inst.borrow().fields.get(name).cloned() {
                Ok(v)
            } else {
                let class = inst.borrow().class.clone();
                let key = (Rc::as_ptr(&inst) as usize, name.as_ptr() as usize, Rc::as_ptr(&class) as usize);
                if let Some(v) = interp.member_cache.get(&key) {
                    Ok(v.clone())
                } else {
                    match find_native_method(interp, &class, &name) {
                        Some(m) => {
                            let v = make_bound(&m, Value::Instance(inst.clone()));
                            interp.member_cache.insert(key, v.clone());
                            Ok(v)
                        }
                        None => nebrt::ops::member_get_value(t.clone(), name, Pos::new(line as usize, col as usize), &cur_file(interp, owner)),
                    }
                }
            }
        }
        Value::SuperInst(inst, parent) => {
            let key = (Rc::as_ptr(&inst) as usize, name.as_ptr() as usize, Rc::as_ptr(parent) as usize);
            if let Some(v) = interp.member_cache.get(&key) {
                Ok(v.clone())
            } else {
                match find_native_method(interp, parent, name) {
                    Some(m) => {
                        let v = make_bound(&m, Value::Instance(inst.clone()));
                        interp.member_cache.insert(key, v.clone());
                        Ok(v)
                    }
                    None => nebrt::ops::member_get_value(t.clone(), name, Pos::new(line as usize, col as usize), &cur_file(interp, owner)),
                }
            }
        }
        _ => nebrt::ops::member_get_value(t.clone(), name, Pos::new(line as usize, col as usize), &cur_file(interp, owner)),
    };
    match r {
        Ok(v) => { set_reg(owner, dst_reg as usize, v); 0 }
        Err(e) => {
            ffi::set_last_error_parts(&e.name, &e.details, &e.file, e.pos.map(|p| p.line as i64).unwrap_or(0), e.pos.map(|p| p.col as i64).unwrap_or(0));
            1
        }
    }
}

extern "C" fn h_map_call_op(ctx: i64, frame: i64, target_reg: i64, func_reg: i64, filter: i64, dst_reg: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let target = reg_value(owner, target_reg as usize);
    let fv = reg_value(owner, func_reg as usize);
    let is_filter = filter != 0;
    let result: IResult = (|| {
        match &target {
            Value::List(list) => {
                let items: Vec<Value> = list.borrow().iter().cloned().collect();
                let mut out = Vec::new();
                for item in items {
                    let r = interp.dispatch_value(fv.clone(), vec![item.clone()], Pos::new(line as usize, col as usize))?;
                    if is_filter { if r.truthy() { out.push(item); } } else { out.push(r); }
                }
                // Forma com ponto muta o receptor e o devolve
                *list.borrow_mut() = out;
                Ok(Value::List(list.clone()))
            }
            _ => {
                // cai para membro+chamada pelo despachante (compatível com a referência p/ não-listas)
                let name = if is_filter { "filtrar" } else { "map" };
                let cal = nebrt::ops::member_get_value(target.clone(), name, Pos::new(line as usize, col as usize), &cur_file(interp, owner))?;
                interp.dispatch_value(cal, vec![fv.clone()], Pos::new(line as usize, col as usize))
            }
        }
    })();
    match result {
        Ok(v) => { set_reg(owner, dst_reg as usize, v); 0 }
        Err(e) => {
            ffi::set_last_error_parts(&e.name, &e.details, &e.file, e.pos.map(|p| p.line as i64).unwrap_or(0), e.pos.map(|p| p.col as i64).unwrap_or(0));
            1
        }
    }
}

fn promote(owner: &mut FrameOwner, cell_ptr: *mut TValue) {
    for entry in owner.cells.iter_mut() {
        if let Some(b) = entry {
            if b.as_ref() as *const TValue as *mut TValue == cell_ptr {
                let taken = entry.take().unwrap();
                let _ = Box::into_raw(taken);
                return;
            }
        }
    }
}

fn build_closures(_interp: &NativeInterp, owner: &mut FrameOwner, segments: &[Option<(usize, usize)>], mut base: usize) -> Vec<Option<Value>> {
    // segmentos[0] é o fechamento principal; os demais são padrões, cujas
    // células começam em `base` dentro de scratch_cells.
    let mut out = Vec::new();
    for seg in segments.iter().skip(1) {
        match seg {
            Some((fid, count)) => {
                let caps: Vec<*mut TValue> = owner.scratch_cells[base..base + count].to_vec();
                for p in &caps { promote(owner, *p); }
                let clos = Rc::new(NativeClosure {
                    name: "<padrao>".to_string(),
                    func: *fid,
                    captures: caps,
                    default_closures: Vec::new(),
                    bound: None,
                    globals: owner.globals_rc.clone(),
                });
                out.push(Some(Value::NativeClosure(clos)));
                base += count;
            }
            None => out.push(None),
        }
    }
    out
}

extern "C" fn h_make_closure(ctx: i64, frame: i64, site_idx: i64, dst_reg: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let site = interp.program.make_sites[site_idx as usize].clone();
    let main_count = site.segments[0].map(|(_, c)| c).unwrap_or(0);
    let caps: Vec<*mut TValue> = owner.scratch_cells[..main_count].to_vec();
    for p in &caps { promote(owner, *p); }
    let defaults = build_closures(interp, owner, &site.segments, main_count);
    let clos = Rc::new(NativeClosure {
        name: site.name.clone(),
        func: site.func,
        captures: caps,
        default_closures: defaults,
        bound: None,
        globals: owner.globals_rc.clone(),
    });
    set_reg(owner, dst_reg as usize, Value::NativeClosure(clos));
    0
}

extern "C" fn h_make_class(ctx: i64, frame: i64, site_idx: i64, parent_reg: i64, dst_reg: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let site = interp.program.class_sites[site_idx as usize].clone();
    let parent = if parent_reg < 0 {
        None
    } else {
        let pv = reg_value(owner, parent_reg as usize);
        match pv {
            Value::Class(c) => Some(c),
            _ => {
                let pname = site.parent_name.clone().unwrap_or_default();
                let p = Pos::new(site.pos.0 as usize, site.pos.1 as usize);
                { let f = cur_file(interp, owner); return error_parts_here("Erro de Nome", format!("Superclasse '{}' não encontrada", pname), &f, p); }
            }
        }
    };
    let mut native_methods: HashMap<String, Rc<NativeClosure>> = HashMap::new();
    let mut base = 0usize;
    for m in &site.methods {
        let main_count = m.segments[0].map(|(_, c)| c).unwrap_or(0);
        let caps: Vec<*mut TValue> = owner.scratch_cells[base..base + main_count].to_vec();
        for p in &caps { promote(owner, *p); }
        base += main_count;
        let defaults = build_closures(interp, owner, &m.segments, base);
        // build_closures avança sobre os segmentos dos padrões
        let def_total: usize = m.segments.iter().skip(1).map(|s| s.map(|(_, c)| c).unwrap_or(0)).sum();
        base += def_total;
        native_methods.insert(m.name.clone(), Rc::new(NativeClosure {
            name: m.name.clone(),
            func: m.func,
            captures: caps,
            default_closures: defaults,
            bound: None,
            globals: owner.globals_rc.clone(),
        }));
    }
    if let Some((fid, count)) = site.defaults {
        let clos = Rc::new(NativeClosure {
            name: "__defaults__".to_string(),
            func: fid,
            captures: owner.scratch_cells[base..base + count].to_vec(),
            default_closures: Vec::new(),
            bound: None,
            globals: owner.globals_rc.clone(),
        });
        for p in &clos.captures { promote(owner, *p); }
        native_methods.insert("__defaults__".to_string(), clos);
    }
    let cls = Rc::new(Class {
        name: site.name.clone(),
        parent,
        methods: HashMap::new(),
        ir_methods: HashMap::new(),
        native_methods,
    });
    set_reg(owner, dst_reg as usize, Value::Class(cls));
    0
}

extern "C" fn h_import_op(ctx: i64, frame: i64, site_idx: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let site = interp.program.import_sites[site_idx as usize].clone();
    let file = cur_file(interp, owner);
    let pos = Pos::new(site.pos.0 as usize, site.pos.1 as usize);
    let r = interp.exec_import_native(owner, &site, &file, pos);
    match r {
        Ok(()) => 0,
        Err(e) => {
            ffi::set_last_error_parts(&e.name, &e.details, &e.file, e.pos.map(|p| p.line as i64).unwrap_or(0), e.pos.map(|p| p.col as i64).unwrap_or(0));
            1
        }
    }
}

extern "C" fn h_iter_init(ctx: i64, frame: i64, items_slot: i64, idx_slot: i64, src_reg: i64) -> i32 {
    let owner = owner_of(frame);
    let _ = ctx;
    let v = reg_value(owner, src_reg as usize);
    let items: Vec<Value> = match v {
        Value::List(l) => l.borrow().clone(),
        Value::Str(s) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
        Value::Dict(d) => d.borrow().keys(),
        _ => { let f = cur_file(interp_of(ctx), owner); return error_parts_here("Erro em Tempo de Execução", "Valor não é iterável no 'para cada'".to_string(), &f, Pos::new(0, 0)); },
    };
    // escreve através das células existentes (slots já alocados pelo frame)
    let tv = ffi::value_to_tvalue(Value::List(Rc::new(RefCell::new(items))));
    if (items_slot as usize) < owner.slots_ptrs.len() {
        // SAFETY: ponteiros de células válidos durante o frame.
        unsafe { *owner.slots_ptrs[items_slot as usize] = tv };
    }
    if (idx_slot as usize) < owner.slots_ptrs.len() {
        let z = ffi::value_to_tvalue(Value::Int(0));
        unsafe { *owner.slots_ptrs[idx_slot as usize] = z };
    }
    0
}

extern "C" fn h_iter_advance(ctx: i64, frame: i64, dst_reg: i64, item_slot: i64, items_slot: i64, idx_slot: i64) -> i32 {
    let interp = interp_of(ctx);
    let _ = interp;
    let owner = owner_of(frame);
    let idx_tv = if (idx_slot as usize) < owner.slots_ptrs.len() { unsafe { *owner.slots_ptrs[idx_slot as usize] } } else { null_tv() };
    let idx = match unsafe { ffi::tvalue_to_value(&idx_tv) } { Value::Int(n) => n, _ => 0 };
    let items_tv = if (items_slot as usize) < owner.slots_ptrs.len() { unsafe { *owner.slots_ptrs[items_slot as usize] } } else { null_tv() };
    let item = match unsafe { ffi::tvalue_to_value(&items_tv) } {
        Value::List(l) => {
            if idx >= 0 { l.borrow().get(idx as usize).cloned() } else { None }
        }
        _ => None,
    };
    match item {
        Some(v) => {
            // semântica de DeclLocal para a variável do laço
            let slot = item_slot as usize;
            let meta_shared = interp.program.funcs[owner.frame.func_id as usize].shared_slots.contains(&(slot as u32));
            let tv = ffi::value_to_tvalue(v);
            if meta_shared {
                let b = Box::new(tv);
                let p = Box::into_raw(b);
                if let Some(old) = owner.cells[slot].take() { let _ = Box::into_raw(old); }
                owner.cells[slot] = Some(unsafe { Box::from_raw(p) });
                owner.slots_ptrs[slot] = p;
            } else if slot < owner.slots_ptrs.len() {
                // SAFETY: ponteiros de células válidos durante o frame.
                unsafe { *owner.slots_ptrs[slot] = tv };
            }
            if (idx_slot as usize) < owner.slots_ptrs.len() {
                let ntv = ffi::value_to_tvalue(Value::Int(idx + 1));
                // SAFETY: ponteiros de células válidos durante o frame.
                unsafe { *owner.slots_ptrs[idx_slot as usize] = ntv };
            }
            set_reg(owner, dst_reg as usize, Value::Bool(true));
            0
        }
        None => {
            set_reg(owner, dst_reg as usize, Value::Bool(false));
            0
        }
    }
}

extern "C" fn h_push_handler(_ctx: i64, frame: i64, catch_block: i64, err_reg: i64) -> i32 {
    let owner = owner_of(frame);
    owner.handlers.push((catch_block as i32, err_reg as usize));
    0
}

extern "C" fn h_pop_handler(_ctx: i64, frame: i64) -> i32 {
    let owner = owner_of(frame);
    match owner.handlers.pop() {
        Some((block, err_reg)) => {
            let (name, details, file, line, col) = ffi::last_error_parts();
            let e = NebError::new(
                if name.is_empty() { "Erro em Tempo de Execução" } else { &name },
                details, &file,
                if line > 0 { Some(Pos::new(line as usize, col as usize)) } else { None },
            );
            let dv = nebrt::ops::error_to_value(&e);
            owner.frame.out_value = ffi::value_to_tvalue(dv);
            owner.frame.last_err_reg = err_reg as i64;
            block
        }
        None => -1,
    }
}

extern "C" fn h_pop_handlers(_ctx: i64, frame: i64, count: i64) -> i32 {
    let owner = owner_of(frame);
    let n = (count as usize).min(owner.handlers.len());
    let keep = owner.handlers.len() - n;
    owner.handlers.truncate(keep);
    0
}

extern "C" fn h_raise_err(ctx: i64, frame: i64, name_reg: i64, details_reg: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let n = format!("{}", reg_value(owner, name_reg as usize));
    let d = format!("{}", reg_value(owner, details_reg as usize));
    ffi::set_last_error_parts(&n, &d, &cur_file(interp, owner), line, col);
    1
}

extern "C" fn h_flow_err(ctx: i64, frame: i64, msg_idx: i64, has_pos: i64, line: i64, col: i64) -> i32 {
    let interp = interp_of(ctx);
    let owner = owner_of(frame);
    let msg = interp.program.const_strings[msg_idx as usize].clone();
    let (l, c) = if has_pos != 0 { (line, col) } else { (0, 0) };
    ffi::set_last_error_parts("Erro em Tempo de Execução", &msg, &cur_file(interp, owner), l, c);
    1
}

unsafe extern "C" fn host_call_trampoline(callee: *const TValue, args: *const TValue, len: u32, out: *mut TValue) -> i32 {
    let interp = unsafe { &mut *CURRENT.with(|c| c.get()) };
    // SAFETY: pelo contrato da ABI, callee/args são TValue válidas emprestadas.
    let cal = unsafe { ffi::tvalue_to_value(&*callee) };
    let mut argv: Vec<Value> = Vec::new();
    if len > 0 {
        // SAFETY: fatia válida pelo contrato da ABI.
        let slice = unsafe { std::slice::from_raw_parts(args, len as usize) };
        for a in slice { argv.push(unsafe { ffi::tvalue_to_value(a) }); }
    }
    let (_f, line, col) = ffi::cur_position();
    let call_pos = Pos::new(if line < 0 { 0 } else { line as usize }, if col < 0 { 0 } else { col as usize });
    match interp.dispatch_value(cal, argv, call_pos) {
        Ok(v) => {
            // SAFETY: out é gravável pelo contrato da ABI.
            unsafe { *out = ffi::value_to_tvalue(v) };
            0
        }
        Err(e) => {
            ffi::set_last_error_parts(&e.name, &e.details, &e.file, e.pos.map(|p| p.line as i64).unwrap_or(0), e.pos.map(|p| p.col as i64).unwrap_or(0));
            1
        }
    }
}

impl NativeInterp {
    fn exec_import_native(&mut self, owner: &mut FrameOwner, site: &ImportSite, file: &str, pos: Pos) -> Result<(), NebError> {
        let main_func = self.program.module_mains.get(&site.module).copied()
            .ok_or_else(|| NebError::runtime(format!("Módulo '{}' não encontrado", site.module), file, Some(pos)))?;
        if self.importing.contains(&site.module) {
            return Err(NebError::runtime(format!("Importação circular do módulo '{}'", site.module), file, Some(pos)));
        }
        let mod_globals = crate::ir::builtins_globals();
        self.live_globals.push(mod_globals.clone());
        let clos = Rc::new(NativeClosure {
            name: "<main>".to_string(),
            func: main_func,
            captures: Vec::new(),
            default_closures: Vec::new(),
            bound: None,
            globals: mod_globals.clone(),
        });
        self.importing.push(site.module.clone());
        let res = self.exec_native(&clos, Vec::new(), pos);
        self.importing.pop();
        res?;
        let exports = mod_globals.borrow().vars.clone();
        if let Some(alias) = &site.alias {
            let exp: HashMap<String, Value> = exports.into_iter().filter(|(k, _)| !k.starts_with('_')).collect();
            let v = Value::Module(Rc::new(nebrt::value::Module { name: site.module.clone(), exports: exp }));
            match site.targets.first() {
                Some((_, DeclRes::Local(slot))) => {
                    let tv = ffi::value_to_tvalue(v);
                    if *slot < owner.slots_ptrs.len() { unsafe { *owner.slots_ptrs[*slot] = tv }; }
                }
                Some((tname, DeclRes::Global)) => { owner.globals_rc.borrow_mut().vars.insert(tname.clone(), v); }
                None => { owner.globals_rc.borrow_mut().vars.insert(alias.clone(), v); }
            }
        } else if site.names.is_empty() {
            if owner.frame.is_main != 0 {
                for (k, v) in exports { if !k.starts_with('_') { owner.globals_rc.borrow_mut().vars.insert(k, v); } }
            } else {
                for (k, v) in exports { if !k.starts_with('_') { owner.overlay.insert(k, v); } }
            }
        } else {
            for (name, target) in &site.targets {
                if name.starts_with('_') {
                    return Err(NebError::runtime(format!("'{}' é privado no módulo '{}'", name, site.module), file, Some(pos)));
                }
                let v = exports.get(name).cloned()
                    .ok_or_else(|| NebError::runtime(format!("'{}' não existe no módulo '{}'", name, site.module), file, Some(pos)))?;
                match target {
                    DeclRes::Local(slot) => {
                        let tv = ffi::value_to_tvalue(v);
                        if *slot < owner.slots_ptrs.len() { unsafe { *owner.slots_ptrs[*slot] = tv }; }
                    }
                    DeclRes::Global => { owner.globals_rc.borrow_mut().vars.insert(name.clone(), v); }
                }
            }
        }
        Ok(())
    }
}

/// Resultado da tentativa de execução nativa.
/// `LoadFailed` carrega os bytes do bytecode embutidos para fallback.
pub enum NativeRun {
    Ran(Result<(), NebError>),
    LoadFailed(Vec<u8>),
}

pub fn execute_native_section(section: &[u8]) -> NativeRun {
    let (mut program, codes) = match decode_native_section(section) {
        Ok(v) => v,
        Err(_) => return NativeRun::LoadFailed(Vec::new()),
    };
    let bytecode = program.bytecode.clone();
    let total: usize = codes.iter().map(|c| align16(c.len())).sum::<usize>().max(16);
    let base = match loader::alloc_code(total) {
        Ok(b) => b,
        Err(_) => return NativeRun::LoadFailed(bytecode),
    };
    let mut ptrs: Vec<usize> = Vec::new();
    let mut off = 0usize;
    for code in &codes {
        // SAFETY: base/total vêm do loader; cada código cabe no seu intervalo alinhado.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), base.add(off), code.len());
        }
        ptrs.push((base as usize) + off);
        off += align16(code.len());
    }
    if loader::protect_code(base, total).is_err() {
        return NativeRun::LoadFailed(bytecode);
    }
    program.code_ptrs = ptrs;
    program.code_memory = base;
    let main_file = program.main_file.clone();
    let module_mains = program.module_mains.clone();
    let entry = module_mains.get("").copied().unwrap_or(0);
    let program = Rc::new(program);
    let host_table = Box::new(HostTable {
        rt: unsafe { ffi::rt_table() } as *const RuntimeTable,
        load_global: h_load_global as *const () as usize,
        store_global: h_store_global as *const () as usize,
        decl_global: h_decl_global as *const () as usize,
        decl_cell: h_decl_cell as *const () as usize,
        load_super: h_load_super as *const () as usize,
        member_get_op: h_member_get_op as *const () as usize,
        map_call_op: h_map_call_op as *const () as usize,
        make_closure: h_make_closure as *const () as usize,
        make_class: h_make_class as *const () as usize,
        import_op: h_import_op as *const () as usize,
        iter_init: h_iter_init as *const () as usize,
        iter_advance: h_iter_advance as *const () as usize,
        push_handler: h_push_handler as *const () as usize,
        pop_handler: h_pop_handler as *const () as usize,
        pop_handlers: h_pop_handlers as *const () as usize,
        raise_err: h_raise_err as *const () as usize,
        flow_err: h_flow_err as *const () as usize,
        set_pos: h_set_pos as *const () as usize,
    });
    let host_ptr = Box::leak(host_table) as *const HostTable;
    let funcs_ptr = program.code_ptrs.as_ptr();
    let consts_ptr = program.const_entries.as_ptr();
    let mut interp = Box::new(NativeInterp {
        program: program.clone(),
        ctx: Box::new(NativeCtx {
            host: host_ptr,
            funcs: funcs_ptr,
            consts: consts_ptr,
            interp: std::ptr::null_mut(),
        }),
        depth: 0,
        importing: Vec::new(),
        live_globals: Vec::new(),
        regs_pool: Vec::new(),
        scratch_pool: Vec::new(),
        scratch_cells_pool: Vec::new(),
        slots_pool: Vec::new(),
        inline_pool: Vec::new(),
        cells_pool: Vec::new(),
        owner_pool: Vec::new(),
        member_cache: HashMap::new(),
    });
    interp.ctx.interp = &mut *interp as *mut NativeInterp as *mut std::ffi::c_void;
    CURRENT.with(|c| c.set(&mut *interp as *mut NativeInterp));
    ffi::rt_set_host_call(Some(host_call_trampoline));
    let globals = crate::ir::builtins_globals();
    interp.live_globals.push(globals.clone());
    let main_clos = Rc::new(NativeClosure {
        name: "<main>".to_string(),
        func: entry,
        captures: Vec::new(),
        default_closures: Vec::new(),
        bound: None,
        globals: globals.clone(),
    });
    let result = interp.exec_native(&main_clos, Vec::new(), Pos::new(0, 0));
    let result = result.and_then(|_| {
        let principal = globals.borrow().vars.get("principal").cloned();
        match principal {
            Some(Value::NativeClosure(c)) => interp.exec_native(&c, Vec::new(), Pos::new(0, 0)).map(|_| ()),
            _ => Ok(()),
        }
    });
    ffi::rt_set_host_call(None);
    CURRENT.with(|c| c.set(std::ptr::null_mut()));
    let _ = main_file;
    match result {
        Ok(()) => NativeRun::Ran(Ok(())),
        Err(e) => NativeRun::Ran(Err(e)),
    }
}
