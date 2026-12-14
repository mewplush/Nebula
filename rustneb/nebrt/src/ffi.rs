//! Tabela C-ABI do runtime (Stage 4).
//!
//! Este módulo é o único lugar (fora do loader do Stage 5) onde `unsafe`
//! aparece no workspace, e cada bloco `unsafe` documenta o invariante do
//! qual depende.
//!
//! # Valor compacto (`TValue`, 16 bytes)
//!
//! ```text
//! #[repr(C)] struct TValue { tag: u32, _pad: u32, bits: u64 }
//! ```
//!
//! Tags: 0=nulo, 1=inteiro (`bits` = i64), 2=real (`bits` = f64),
//! 3=booleano (`bits` = 0/1), 4=string, 5=lista, 6=dicionário,
//! 7=função, 8=classe, 9=instância, 10=módulo, 11=super.
//! Para os tags inline (0–3) o valor vive em `bits`; para os tags de heap
//! (4+) `bits` é um ponteiro para um `Box<Value>` alocado por esta ABI.
//!
//! # Propriedade (ownership)
//!
//! - Toda `TValue` de heap **devolvida** por uma função `rt_*` pertence a
//!   quem chama: deve ser liberada exatamente uma vez com [`rt_release`]
//!   (ou entregue a uma função que documenta tomar posse — nenhuma das
//!   atuais toma posse).
//! - Toda `TValue` de heap **recebida** é apenas emprestada (*borrowed*):
//!   a função não a libera nem a invalida, e o ponteiro deve continuar
//!   válido durante a chamada.
//! - [`rt_retain`] produz uma nova `TValue` de heap independente (uma cópia
//!   do `Value` em uma nova caixa); liberar o original não invalida a cópia.
//!   Os contêineres internos (`Rc`) são compartilhados, como na linguagem.
//!
//! # Erros
//!
//! Funções que podem falhar retornam um código: `0` = ok, `1` = erro de
//! runtime (mensagem em [`rt_last_error`]), `2` = argumento inválido
//! (ponteiro nulo). A posição pode ser informada com [`rt_set_position`]
//! para as mensagens carregarem arquivo/linha/coluna.
//!
//! # Invariantes dos blocos `unsafe`
//!
//! 1. Ponteiros de heap só são lidos depois de validados como não-nulos
//!    e só são_assumidos como `Box<Value>` criados por `heap_box` desta ABI.
//! 2. Fatias (`*const TValue` + comprimento) são assumidas válidas durante a
//!    chamada — quem chama garante, como em qualquer ABI C.
//! 3. Strings C (`*const c_char`) são lidas até o terminador ou até o
//!    comprimento informado, conforme a assinatura de cada função.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use crate::ast::BinOp;
use crate::error::{NebError, Pos};
use crate::ops::{binop_values, member_get_value, stringify};
use crate::value::Value;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TValue {
    pub tag: u32,
    pub _pad: u32,
    pub bits: u64,
}

pub const TAG_NULL: u32 = 0;
pub const TAG_INT: u32 = 1;
pub const TAG_FLOAT: u32 = 2;
pub const TAG_BOOL: u32 = 3;
pub const TAG_STR: u32 = 4;
pub const TAG_LIST: u32 = 5;
pub const TAG_DICT: u32 = 6;
pub const TAG_FUNC: u32 = 7;
pub const TAG_CLASS: u32 = 8;
pub const TAG_INSTANCE: u32 = 9;
pub const TAG_MODULE: u32 = 10;
pub const TAG_SUPER: u32 = 11;
pub const TAG_NATIVE_OBJECT: u32 = 12;

pub const RT_OK: i32 = 0;
pub const RT_ERR: i32 = 1;
pub const RT_ARG: i32 = 2;

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap());
    static LAST_PARTS: RefCell<(String, String, String, i64, i64)> =
        RefCell::new((String::new(), String::new(), "<native>".to_string(), 0, 0));
    static CUR_FILE: RefCell<String> = RefCell::new("<native>".to_string());
    static CUR_POS: Cell<(i64, i64)> = Cell::new((0, 0));
    static HOST_CALL: Cell<Option<HostCallFn>> = const { Cell::new(None) };
}

/// Registra as partes estruturadas do último erro (nome, detalhes, arquivo, linha, coluna).
pub fn set_last_error_parts(name: &str, details: &str, file: &str, line: i64, col: i64) {
    LAST_PARTS.with(|p| *p.borrow_mut() = (name.to_string(), details.to_string(), file.to_string(), line, col));
    set_error(format!("{}: {}\n  Arquivo {}, linha {}, coluna {}", name, details, file, line, col));
}

/// Partes estruturadas do último erro: (nome, detalhes, arquivo, linha, coluna).
pub fn last_error_parts() -> (String, String, String, i64, i64) {
    LAST_PARTS.with(|p| p.borrow().clone())
}

/// Converte uma TValue (invariantes da ABI) para `Value`.
/// SAFETY: `t` deve satisfazer as invariantes documentadas no cabeçalho do módulo.
pub unsafe fn tvalue_to_value(t: &TValue) -> Value {
    unsafe { value_from(t) }
}

/// Converte um `Value` para `TValue`; valores de heap vêm numa caixa que o
/// chamador deve liberar com [`release_tvalue`] exatamente uma vez.
pub fn value_to_tvalue(v: Value) -> TValue {
    heap_box(v)
}

/// Libera a caixa de uma TValue de heap (no-op para escalares).
/// SAFETY: `t` deve ser uma TValue de heap desta ABI ainda não liberada.
pub unsafe fn release_tvalue(t: &TValue) {
    unsafe { release_heap(t) }
}

pub type HostCallFn = unsafe extern "C" fn(*const TValue, *const TValue, u32, *mut TValue) -> i32;

fn set_error(msg: String) {
    let c = CString::new(msg).unwrap_or_else(|_| CString::new("erro").unwrap());
    LAST_ERROR.with(|e| *e.borrow_mut() = c);
}

fn cur_pos() -> Pos {
    CUR_POS.with(|p| { let (l, c) = p.get(); Pos::new(if l < 0 { 0 } else { l as usize }, if c < 0 { 0 } else { c as usize }) })
}

fn with_file<T>(f: impl FnOnce(&str) -> T) -> T {
    CUR_FILE.with(|c| f(&c.borrow()))
}

fn heap_box(v: Value) -> TValue {
    let tag = match &v {
        Value::Null => TAG_NULL,
        Value::Int(_) => TAG_INT,
        Value::Float(_) => TAG_FLOAT,
        Value::Bool(_) => TAG_BOOL,
        Value::Str(_) => TAG_STR,
        Value::List(_) => TAG_LIST,
        Value::Dict(_) => TAG_DICT,
        Value::Func(_) | Value::Native(_) | Value::IRClosure(_) | Value::NativeClosure(_) => TAG_FUNC,
        Value::Class(_) => TAG_CLASS,
        Value::Instance(_) => TAG_INSTANCE,
        Value::Module(_) => TAG_MODULE,
        Value::SuperInst(_, _) => TAG_SUPER,
        Value::NativeObject(_) => TAG_NATIVE_OBJECT,
    };
    if tag < TAG_STR {
        let bits = match &v {
            Value::Int(n) => *n as u64,
            Value::Float(f) => f.to_bits(),
            Value::Bool(b) => if *b { 1 } else { 0 },
            _ => 0,
        };
        return TValue { tag, _pad: 0, bits };
    }
    // SAFETY: Box::into_raw transfere a posse para o chamador da ABI; o
    // ponteiro só é usado como Box<Value> por esta ABI (ver rt_release).
    let ptr = Box::into_raw(Box::new(v)) as *mut Value;
    TValue { tag, _pad: 0, bits: ptr as u64 }
}

/// SAFETY (invariante 1): `t` deve ser uma TValue criada por esta ABI
/// (ou um escalar inline), e ponteiros de heap devem estar vivos.
unsafe fn value_from(t: &TValue) -> Value {
    match t.tag {
        TAG_NULL => Value::Null,
        TAG_INT => Value::Int(t.bits as i64),
        TAG_FLOAT => Value::Float(f64::from_bits(t.bits)),
        TAG_BOOL => Value::Bool(t.bits != 0),
        _ => {
            if t.bits == 0 { return Value::Null; }
            // SAFETY: pela invariante 1, bits aponta para um Box<Value> vivo.
            unsafe { (*(t.bits as *const Value)).clone() }
        }
    }
}

/// SAFETY (invariante 1): idem `value_from`; chamado no máximo uma vez por caixa.
unsafe fn release_heap(t: &TValue) {
    if t.tag >= TAG_STR && t.bits != 0 {
        // SAFETY: a caixa foi criada por heap_box e ainda não foi liberada.
        unsafe { drop(Box::from_raw(t.bits as *mut Value)); }
    }
}

fn write_out(out: *mut TValue, v: Value) -> i32 {
    if out.is_null() { return RT_ARG; }
    // SAFETY: invariante 2 — `out` deve apontar para memória gravável de TValue.
    unsafe { *out = heap_box(v) };
    RT_OK
}

fn err(e: NebError) -> i32 {
    let (line, col) = match e.pos { Some(p) => (p.line as i64, p.col as i64), None => (0, 0) };
    set_last_error_parts(&e.name, &e.details, &e.file, line, col);
    RT_ERR
}

fn arith(op: BinOp, a: &TValue, b: &TValue, out: *mut TValue) -> i32 {
    if out.is_null() { return RT_ARG; }
    let (lv, rv) = unsafe { (value_from(a), value_from(b)) };
    let pos = cur_pos();
    let r = with_file(|f| binop_values(op, lv, rv, pos, f));
    match r {
        Ok(v) => write_out(out, v),
        Err(e) => err(e),
    }
}

fn load_str(ptr: *const c_char, len: usize) -> Result<String, i32> {
    if ptr.is_null() { return Err(RT_ARG); }
    // SAFETY: invariante 3 — buffer válido por `len` bytes.
    let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
    String::from_utf8(bytes.to_vec()).map_err(|_| RT_ARG)
}

// ---------- construtores ----------

#[no_mangle]
pub unsafe extern "C" fn rt_make_null(out: *mut TValue) -> i32 { write_out(out, Value::Null) }

#[no_mangle]
pub unsafe extern "C" fn rt_make_int(v: i64, out: *mut TValue) -> i32 { write_out(out, Value::Int(v)) }

#[no_mangle]
pub unsafe extern "C" fn rt_make_float(v: f64, out: *mut TValue) -> i32 { write_out(out, Value::Float(v)) }

#[no_mangle]
pub unsafe extern "C" fn rt_make_bool(v: i32, out: *mut TValue) -> i32 { write_out(out, Value::Bool(v != 0)) }

/// String a partir de bytes (não precisa de terminador).
/// SAFETY: invariante 3 para `ptr`/`len`.
#[no_mangle]
pub unsafe extern "C" fn rt_make_string(ptr: *const c_char, len: u32, out: *mut TValue) -> i32 {
    match load_str(ptr, len as usize) {
        Ok(s) => write_out(out, Value::Str(s)),
        Err(c) => c,
    }
}

/// Lista a partir de um array de TValues emprestadas. Não toma posse dos itens.
#[no_mangle]
pub unsafe extern "C" fn rt_make_list(items: *const TValue, len: u32, out: *mut TValue) -> i32 {
    if items.is_null() && len > 0 { return RT_ARG; }
    let mut vals = Vec::new();
    if len > 0 {
        // SAFETY: invariante 2 — array válido por `len` elementos.
        let slice = unsafe { std::slice::from_raw_parts(items, len as usize) };
        for t in slice { vals.push(unsafe { value_from(t) }); }
    }
    write_out(out, Value::List(std::rc::Rc::new(std::cell::RefCell::new(vals))))
}

/// Dicionário a partir de arrays paralelos de chaves e valores emprestados.
#[no_mangle]
pub unsafe extern "C" fn rt_make_dict(keys: *const TValue, vals: *const TValue, len: u32, out: *mut TValue) -> i32 {
    if (keys.is_null() || vals.is_null()) && len > 0 { return RT_ARG; }
    let mut d = crate::value::DictVal::new();
    if len > 0 {
        // SAFETY: invariante 2 para ambos os arrays.
        let ks = unsafe { std::slice::from_raw_parts(keys, len as usize) };
        let vs = unsafe { std::slice::from_raw_parts(vals, len as usize) };
        for (k, v) in ks.iter().zip(vs.iter()) {
            let kv = unsafe { value_from(k) };
            let vv = unsafe { value_from(v) };
            if let Err(m) = d.set(kv, vv) { set_error(m); return RT_ERR; }
        }
    }
    write_out(out, Value::Dict(std::rc::Rc::new(std::cell::RefCell::new(d))))
}

// ---------- propriedade ----------

/// Produz uma nova TValue de heap independente. O chamador deve liberá-la.
#[no_mangle]
pub unsafe extern "C" fn rt_retain(t: *const TValue, out: *mut TValue) -> i32 {
    if t.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*t) };
    write_out(out, v)
}

/// Libera a caixa de uma TValue de heap. Exatamente uma vez por TValue.
#[no_mangle]
pub unsafe extern "C" fn rt_release(t: *const TValue) -> i32 {
    if t.is_null() { return RT_ARG; }
    // SAFETY: invariante 1 — a caixa existe e não foi liberada antes.
    unsafe { release_heap(&*t) };
    RT_OK
}

// ---------- aritmética e comparação ----------

macro_rules! arith_fn {
    ($name:ident, $op:expr) => {
        #[no_mangle]
        pub unsafe extern "C" fn $name(a: *const TValue, b: *const TValue, out: *mut TValue) -> i32 {
            if a.is_null() || b.is_null() || out.is_null() { return RT_ARG; }
            // SAFETY: invariantes 1 e 2.
            arith($op, unsafe { &*a }, unsafe { &*b }, out)
        }
    };
}

/// Concatena duas strings sem clonar os operandos (empréstimos).
/// Erro se algum operando não for string.
#[no_mangle]
pub unsafe extern "C" fn rt_str_concat(a: *const TValue, b: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || b.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2 — lemos os Box<Value> sem cloná-los.
    let mut r = unsafe {
        let (ta, tb) = (&*a, &*b);
        if ta.tag != TAG_STR || tb.tag != TAG_STR || ta.bits == 0 || tb.bits == 0 { return RT_ERR; }
        match (&*(ta.bits as *const Value), &*(tb.bits as *const Value)) {
            (Value::Str(x), Value::Str(y)) => {
                let mut s = String::with_capacity(x.len() + y.len());
                s.push_str(x);
                s.push_str(y);
                s
            }
            _ => return RT_ERR,
        }
    };
    write_out(out, Value::Str(r))
}

arith_fn!(rt_in, BinOp::In);
arith_fn!(rt_add, BinOp::Add);
arith_fn!(rt_sub, BinOp::Sub);
arith_fn!(rt_mul, BinOp::Mul);
arith_fn!(rt_div, BinOp::Div);
arith_fn!(rt_mod, BinOp::Mod);
arith_fn!(rt_pow, BinOp::Pow);
arith_fn!(rt_eq, BinOp::Eq);
arith_fn!(rt_ne, BinOp::Ne);
arith_fn!(rt_lt, BinOp::Lt);
arith_fn!(rt_gt, BinOp::Gt);
arith_fn!(rt_le, BinOp::LtEq);
arith_fn!(rt_ge, BinOp::GtEq);

#[no_mangle]
pub unsafe extern "C" fn rt_neg(a: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*a) };
    let pos = cur_pos();
    let r = match v {
        Value::Int(n) => n.checked_neg().map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", "<native>", Some(pos))),
        Value::Float(n) => Ok(Value::Float(-n)),
        _ => with_file(|f| Err::<Value, NebError>(NebError::runtime("Negação numérica inválida", f, Some(pos)))),
    };
    match r { Ok(v) => write_out(out, v), Err(e) => err(e) }
}

#[no_mangle]
pub unsafe extern "C" fn rt_not(a: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*a) };
    write_out(out, Value::Bool(!v.truthy()))
}

/// Retorna 1 se o valor é verdadeiro, 0 caso contrário (sem código de erro).
#[no_mangle]
pub unsafe extern "C" fn rt_is_truthy(a: *const TValue) -> i32 {
    if a.is_null() { return 0; }
    // SAFETY: invariantes 1 e 2.
    if unsafe { value_from(&*a) }.truthy() { 1 } else { 0 }
}

// ---------- indexação e membros ----------

#[no_mangle]
pub unsafe extern "C" fn rt_index_get(target: *const TValue, index: *const TValue, out: *mut TValue) -> i32 {
    if target.is_null() || index.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let (t, idx) = unsafe { (value_from(&*target), value_from(&*index)) };
    let pos = cur_pos();
    let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
    let r: Result<Value, NebError> = (|| {
        match (t, idx) {
            (Value::List(l), Value::Int(i)) => {
                let list = l.borrow();
                let ix = if i < 0 { (list.len() as i64 + i) as usize } else { i as usize };
                list.get(ix).cloned().ok_or_else(|| with_file(|f| NebError::runtime(if list.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", list.len(), list.len() as i64 - 1) }, f, Some(pos))))
            }
            (Value::Str(s), Value::Int(i)) => {
                let chars: Vec<char> = s.chars().collect();
                let ix = if i < 0 { (chars.len() as i64 + i) as usize } else { i as usize };
                chars.get(ix).map(|c| Value::Str(c.to_string())).ok_or_else(|| with_file(|f| NebError::runtime(if chars.is_empty() { "Índice fora do intervalo: o texto está vazio".to_string() } else { format!("Índice {i} fora do intervalo: o texto tem {} caracteres (índices válidos de 0 a {})", chars.len(), chars.len() as i64 - 1) }, f, Some(pos))))
            }
            (Value::Dict(d), key) => match d.borrow().get(&key) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => with_file(|f| Err(NebError::runtime(format!("Chave '{}' não encontrada neste dicionário: confira a grafia da chave", key), f, Some(pos)))),
                Err(m) => with_file(|f| Err(NebError::runtime(m, f, Some(pos)))),
            },
            _ => with_file(|f| Err(NebError::runtime(format!("Índice inválido: não dá para indexar {ta} com {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), f, Some(pos)))),
        }
    })();
    match r { Ok(v) => write_out(out, v), Err(e) => err(e) }
}

/// Atribui por índice. Não toma posse dos valores (emprestados).
#[no_mangle]
pub unsafe extern "C" fn rt_index_set(target: *const TValue, index: *const TValue, value: *const TValue) -> i32 {
    if target.is_null() || index.is_null() || value.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2. Os contêineres são Rc compartilhados, então
    // mutar o clone superficial do valor é visível através da caixa original.
    let (t, idx, v) = unsafe { (value_from(&*target), value_from(&*index), value_from(&*value)) };
    let pos = cur_pos();
    let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
    let r: Result<(), NebError> = (|| {
        match (t, idx) {
            (Value::List(list), Value::Int(i)) => {
                let mut l = list.borrow_mut();
                let ix = if i < 0 { (l.len() as i64 + i) as usize } else { i as usize };
                if ix >= l.len() { return with_file(|f| Err(NebError::runtime(if l.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", l.len(), l.len() as i64 - 1) }, f, Some(pos)))); }
                l[ix] = v;
                Ok(())
            }
            (Value::Dict(dict), key) => dict.borrow_mut().set(key, v)
                .map_err(|m| with_file(|f| NebError::runtime(m, f, Some(pos)))),
            _ => with_file(|f| Err(NebError::runtime(format!("Atribuição por índice inválida: não dá para atribuir em {ta} com índice {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), f, Some(pos)))),
        }
    })();
    match r { Ok(()) => RT_OK, Err(e) => err(e) }
}

#[no_mangle]
pub unsafe extern "C" fn rt_member_get(target: *const TValue, name: *const c_char, out: *mut TValue) -> i32 {
    if target.is_null() || name.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1, 2 e 3 (string terminada em NUL).
    let cname = unsafe { CStr::from_ptr(name) };
    let name = cname.to_string_lossy().to_string();
    let t = unsafe { value_from(&*target) };
    let pos = cur_pos();
    let r = with_file(|f| member_get_value(t, &name, pos, f));
    match r { Ok(v) => write_out(out, v), Err(e) => err(e) }
}

/// Atribui um membro. Não toma posse do valor (emprestado).
#[no_mangle]
pub unsafe extern "C" fn rt_member_set(target: *const TValue, name: *const c_char, value: *const TValue) -> i32 {
    if target.is_null() || name.is_null() || value.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1, 2 e 3.
    let cname = unsafe { CStr::from_ptr(name) };
    let name = cname.to_string_lossy().to_string();
    let t = unsafe { value_from(&*target) };
    let v = unsafe { value_from(&*value) };
    let pos = cur_pos();
    let r: Result<(), NebError> = (|| {
        match t {
            Value::Instance(inst) => { inst.borrow_mut().fields.insert(name, v); Ok(()) }
            Value::Dict(dict) => dict.borrow_mut().set(Value::Str(name), v)
                .map_err(|m| with_file(|f| NebError::runtime(m, f, Some(pos)))),
            _ => with_file(|f| Err(NebError::runtime("Atribuição de membro só é suportada em instâncias", f, Some(pos)))),
        }
    })();
    match r { Ok(()) => RT_OK, Err(e) => err(e) }
}

// ---------- chamada ----------

/// Registra o despachante de chamadas do hospedeiro (VM/IR do crate `rustneb`).
/// Necessário para `rt_call` alcançar funções Nebula (não-nativas).
pub fn rt_set_host_call(f: Option<HostCallFn>) {
    HOST_CALL.with(|c| c.set(f));
}

/// Chama um valor. Nativas executam aqui; demais funções são delegadas ao
/// despachante do hospedeiro, se registrado. Não toma posse dos argumentos.
#[no_mangle]
pub unsafe extern "C" fn rt_call(callee: *const TValue, args: *const TValue, len: u32, out: *mut TValue) -> i32 {
    if callee.is_null() || out.is_null() || (args.is_null() && len > 0) { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let cal = unsafe { value_from(&*callee) };
    match cal {
        Value::Native(f) => {
            let mut argv: Vec<Value> = Vec::new();
            if len > 0 {
                // SAFETY: invariante 2.
                let slice = unsafe { std::slice::from_raw_parts(args, len as usize) };
                for a in slice { argv.push(unsafe { value_from(a) }); }
            }
            match f(argv) {
            Ok(v) => write_out(out, v),
            Err(e) => {
                let pos = cur_pos();
                let (ename, edetails) = e.parts();
                with_file(|fl| set_last_error_parts(&ename, &edetails, fl, pos.line as i64, pos.col as i64));
                RT_ERR
            }
            }
        },
        _ => {
            let host = HOST_CALL.with(|c| c.get());
            match host {
                Some(h) => {
                    // SAFETY: o hospedeiro recebe os mesmos ponteiros emprestados
                    // e deve respeitar as mesmas invariantes desta ABI.
                    unsafe { h(callee, args, len, out) }
                }
                None => {
                    set_error("chamada de função não suportada sem despachante do hospedeiro".to_string());
                    RT_ERR
                }
            }
        }
    }
}

/// Fallback do método `texto(esse)` para o mundo da ABI (backend nativo
/// in-process e .exe standalone): monta o método ligado (Func do
/// interpretador ou NativeClosure com `bound`) e chama via rt_call →
/// HOST_CALL. Sem HOST_CALL registrado, devolve None (o chamador usa o
/// formato padrão). Chamadas que retornam erro viram None — conversão
/// para texto nunca derruba o programa por causa do método.
pub(crate) fn try_rt_texto(v: &Value) -> Option<Value> {
    use crate::ops::find_method;
    use crate::value::NativeClosure;
    use std::rc::Rc;
    if HOST_CALL.with(|c| c.get()).is_none() { return None; }
    let inst = match v { Value::Instance(i) => i.clone(), _ => return None };
    fn find_native(class: &Rc<crate::value::Class>, name: &str) -> Option<Rc<NativeClosure>> {
        if let Some(m) = class.native_methods.get(name) { return Some(m.clone()); }
        match &class.parent { Some(p) => find_native(p, name), None => None }
    }
    let class = inst.borrow().class.clone();
    let bound: Value = if let Some(m) = find_method(&class, "texto") {
        Value::Func(Rc::new(m.bind(inst)))
    } else if let Some(t) = find_native(&class, "texto") {
        Value::NativeClosure(Rc::new(NativeClosure {
            name: t.name.clone(), func: t.func, captures: t.captures.clone(),
            default_closures: t.default_closures.clone(), bound: Some(v.clone()), globals: t.globals.clone(),
        }))
    } else { return None; };
    let cal = value_to_tvalue(bound);
    let mut out = value_to_tvalue(Value::Null);
    // SAFETY: cal/out são TValue da ABI válidas e graváveis; sem argumentos.
    let rc = unsafe { rt_call(&cal, std::ptr::null(), 0, &mut out) };
    if rc == RT_OK { Some(unsafe { value_from(&out) }) } else { None }
}

// ---------- saída, erros e utilidades ----------

/// Imprime os valores como `falar` (separados por espaço, com quebra de linha).
#[no_mangle]
pub unsafe extern "C" fn rt_print(args: *const TValue, len: u32) -> i32 {
    if args.is_null() && len > 0 { return RT_ARG; }
    let mut parts: Vec<String> = Vec::new();
    if len > 0 {
        // SAFETY: invariante 2.
        let slice = unsafe { std::slice::from_raw_parts(args, len as usize) };
        for a in slice {
            let v = unsafe { value_from(a) };
            parts.push(stringify(&v));
        }
    }
    println!("{}", parts.join(" "));
    RT_OK
}

/// Lança um erro Nebula (para código nativo): registra o erro corrente e
/// retorna RT_ERR. O formato segue o de `levantar`/`conferir`.
#[no_mangle]
pub unsafe extern "C" fn rt_throw(name: *const c_char, details: *const c_char) -> i32 {
    if name.is_null() || details.is_null() { return RT_ARG; }
    // SAFETY: invariante 3 (strings terminadas em NUL).
    let n = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    let d = unsafe { CStr::from_ptr(details) }.to_string_lossy();
    let pos = cur_pos();
    with_file(|f| set_last_error_parts(&n, &d, f, pos.line as i64, pos.col as i64));
    RT_ERR
}

/// Define arquivo/linha/coluna correntes para os erros seguintes (API Rust).
pub fn set_cur_position(file: &str, line: i64, col: i64) {
    CUR_FILE.with(|c| *c.borrow_mut() = file.to_string());
    CUR_POS.with(|p| p.set((line, col)));
}

/// Mensagem do último erro (válida até a próxima chamada rt_* nesta thread).
#[no_mangle]
pub unsafe extern "C" fn rt_last_error() -> *const c_char {
    LAST_ERROR.with(|e| {
        // SAFETY: o CString vive na TLS e só é substituído na próxima
        // chamada mutante da ABI nesta thread.
        e.borrow().as_ptr()
    })
}

/// Informa arquivo/linha/coluna para as mensagens seguintes.
#[no_mangle]
pub unsafe extern "C" fn rt_set_position(file: *const c_char, line: i32, col: i32) {
    if !file.is_null() {
        // SAFETY: invariante 3.
        let f = unsafe { CStr::from_ptr(file) }.to_string_lossy().to_string();
        CUR_FILE.with(|c| *c.borrow_mut() = f);
    }
    CUR_POS.with(|p| p.set((line as i64, col as i64)));
}

/// Nome do tipo em português (o mesmo de `tipo()`), como nova string de heap.
#[no_mangle]
pub unsafe extern "C" fn rt_type_name(a: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*a) };
    let name = match &v {
        Value::Instance(inst) => inst.borrow().class.name.clone(),
        _ => v.type_name_pt().to_string(),
    };
    write_out(out, Value::Str(name))
}

/// `tamanho`/`len`: caracteres de string, itens de lista ou chaves de dicionário.
#[no_mangle]
pub unsafe extern "C" fn rt_len(a: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*a) };
    let n = match &v {
        Value::Str(s) => s.chars().count() as i64,
        Value::List(l) => l.borrow().len() as i64,
        Value::Dict(d) => d.borrow().len() as i64,
        _ => { set_error("tamanho() espera string, lista ou dicionário".to_string()); return RT_ERR; }
    };
    write_out(out, Value::Int(n))
}

/// Converte para a representação textual de `falar`/`texto`.
#[no_mangle]
pub unsafe extern "C" fn rt_to_string(a: *const TValue, out: *mut TValue) -> i32 {
    if a.is_null() || out.is_null() { return RT_ARG; }
    // SAFETY: invariantes 1 e 2.
    let v = unsafe { value_from(&*a) };
    write_out(out, Value::Str(stringify(&v)))
}

/// Versão da ABI.
#[no_mangle]
pub unsafe extern "C" fn rt_version() -> u32 { 3 }

/// Posição corrente (arquivo, linha, coluna) definida por `rt_set_position`.
pub fn cur_position() -> (String, i64, i64) {
    let file = CUR_FILE.with(|c| c.borrow().clone());
    let (line, col) = CUR_POS.with(|p| p.get());
    (file, line, col)
}

// ---------- a tabela ----------

pub type BinFn = unsafe extern "C" fn(*const TValue, *const TValue, *mut TValue) -> i32;
pub type UnFn = unsafe extern "C" fn(*const TValue, *mut TValue) -> i32;
pub type MakeScalarFn = unsafe extern "C" fn(*mut TValue) -> i32;

/// Tabela de funções do runtime. A ordem dos campos é parte da ABI.
#[repr(C)]
pub struct RuntimeTable {
    pub version: u32,
    pub add: BinFn,
    pub sub: BinFn,
    pub mul: BinFn,
    pub div: BinFn,
    pub mod_: BinFn,
    pub pow: BinFn,
    pub neg: UnFn,
    pub eq: BinFn,
    pub ne: BinFn,
    pub lt: BinFn,
    pub gt: BinFn,
    pub le: BinFn,
    pub ge: BinFn,
    pub not_: UnFn,
    pub index_get: unsafe extern "C" fn(*const TValue, *const TValue, *mut TValue) -> i32,
    pub index_set: unsafe extern "C" fn(*const TValue, *const TValue, *const TValue) -> i32,
    pub member_get: unsafe extern "C" fn(*const TValue, *const c_char, *mut TValue) -> i32,
    pub member_set: unsafe extern "C" fn(*const TValue, *const c_char, *const TValue) -> i32,
    pub call: unsafe extern "C" fn(*const TValue, *const TValue, u32, *mut TValue) -> i32,
    pub make_list: unsafe extern "C" fn(*const TValue, u32, *mut TValue) -> i32,
    pub make_dict: unsafe extern "C" fn(*const TValue, *const TValue, u32, *mut TValue) -> i32,
    pub make_string: unsafe extern "C" fn(*const c_char, u32, *mut TValue) -> i32,
    pub make_int: unsafe extern "C" fn(i64, *mut TValue) -> i32,
    pub make_float: unsafe extern "C" fn(f64, *mut TValue) -> i32,
    pub make_bool: unsafe extern "C" fn(i32, *mut TValue) -> i32,
    pub make_null: MakeScalarFn,
    pub print: unsafe extern "C" fn(*const TValue, u32) -> i32,
    pub throw_: unsafe extern "C" fn(*const c_char, *const c_char) -> i32,
    pub retain: unsafe extern "C" fn(*const TValue, *mut TValue) -> i32,
    pub release: unsafe extern "C" fn(*const TValue) -> i32,
    pub last_error: unsafe extern "C" fn() -> *const c_char,
    pub set_position: unsafe extern "C" fn(*const c_char, i32, i32),
    pub is_truthy: unsafe extern "C" fn(*const TValue) -> i32,
    pub len: unsafe extern "C" fn(*const TValue, *mut TValue) -> i32,
    pub type_name: unsafe extern "C" fn(*const TValue, *mut TValue) -> i32,
    pub to_string: unsafe extern "C" fn(*const TValue, *mut TValue) -> i32,
    pub in_op: BinFn,
    pub str_concat: BinFn,
}

static TABLE: RuntimeTable = RuntimeTable {
    version: 3,
    add: rt_add,
    sub: rt_sub,
    mul: rt_mul,
    div: rt_div,
    mod_: rt_mod,
    pow: rt_pow,
    neg: rt_neg,
    eq: rt_eq,
    ne: rt_ne,
    lt: rt_lt,
    gt: rt_gt,
    le: rt_le,
    ge: rt_ge,
    not_: rt_not,
    index_get: rt_index_get,
    index_set: rt_index_set,
    member_get: rt_member_get,
    member_set: rt_member_set,
    call: rt_call,
    make_list: rt_make_list,
    make_dict: rt_make_dict,
    make_string: rt_make_string,
    make_int: rt_make_int,
    make_float: rt_make_float,
    make_bool: rt_make_bool,
    make_null: rt_make_null,
    print: rt_print,
    throw_: rt_throw,
    retain: rt_retain,
    release: rt_release,
    last_error: rt_last_error,
    set_position: rt_set_position,
    is_truthy: rt_is_truthy,
    len: rt_len,
    type_name: rt_type_name,
    to_string: rt_to_string,
    in_op: rt_in,
    str_concat: rt_str_concat,
};

/// Tabela completa do runtime (ponteiro estático para esta ABI).
#[no_mangle]
pub unsafe extern "C" fn rt_table() -> *const RuntimeTable { &TABLE }

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    fn read_int(t: &TValue) -> i64 {
        assert_eq!(t.tag, TAG_INT);
        t.bits as i64
    }

    #[test]
    fn table_add_and_release() {
        let tab = unsafe { &*rt_table() };
        assert_eq!(tab.version, 3);
        let mut a = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut b = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut out = TValue { tag: 0, _pad: 0, bits: 0 };
        unsafe {
            assert_eq!((tab.make_int)(40, &mut a), RT_OK);
            assert_eq!((tab.make_int)(2, &mut b), RT_OK);
            assert_eq!((tab.add)(&a, &b, &mut out), RT_OK);
            assert_eq!(read_int(&out), 42);
            assert_eq!((tab.release)(&out), RT_OK);
        }
    }

    #[test]
    fn string_list_index_and_throw() {
        let tab = unsafe { &*rt_table() };
        let mut s = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut out = TValue { tag: 0, _pad: 0, bits: 0 };
        unsafe {
            assert_eq!((tab.make_string)("abc".as_ptr() as *const c_char, 3, &mut s), RT_OK);
            let mut items = [s.clone()];
            let mut lst = TValue { tag: 0, _pad: 0, bits: 0 };
            assert_eq!((tab.make_list)(items.as_ptr(), 1, &mut lst), RT_OK);
            let mut idx = TValue { tag: 0, _pad: 0, bits: 0 };
            assert_eq!((tab.make_int)(0, &mut idx), RT_OK);
            assert_eq!((tab.index_get)(&lst, &idx, &mut out), RT_OK);
            // out é a string "abc"
            assert_eq!(out.tag, TAG_STR);
            let mut n = TValue { tag: 0, _pad: 0, bits: 0 };
            assert_eq!((tab.len)(&out, &mut n), RT_OK);
            assert_eq!(read_int(&n), 3);
            assert_eq!((tab.release)(&out), RT_OK);
            assert_eq!((tab.release)(&lst), RT_OK);
            // throw registra o erro
            let name = CString::new("MeuErro").unwrap();
            let det = CString::new("falhou").unwrap();
            assert_eq!((tab.throw_)(name.as_ptr(), det.as_ptr()), RT_ERR);
            let errp = (tab.last_error)();
            let err = CStr::from_ptr(errp).to_string_lossy().to_string();
            assert!(err.contains("MeuErro") && err.contains("falhou"), "erro: {}", err);
            let _ = &mut items;
        }
    }

    unsafe extern "C" fn host_answer(_callee: *const TValue, _args: *const TValue, _len: u32, out: *mut TValue) -> i32 {
        rt_make_int(42, out)
    }

    #[test]
    fn call_delegates_to_host() {
        let tab = unsafe { &*rt_table() };
        rt_set_host_call(Some(host_answer));
        let mut callee = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut out = TValue { tag: 0, _pad: 0, bits: 0 };
        unsafe {
            assert_eq!((tab.make_string)("x".as_ptr() as *const c_char, 1, &mut callee), RT_OK);
            assert_eq!((tab.call)(&callee, std::ptr::null(), 0, &mut out), RT_OK);
            assert_eq!(read_int(&out), 42);
            assert_eq!((tab.release)(&callee), RT_OK);
        }
        rt_set_host_call(None);
    }

    #[test]
    fn dict_member_roundtrip() {
        let tab = unsafe { &*rt_table() };
        let mut d = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut key = TValue { tag: 0, _pad: 0, bits: 0 };
        let mut val = TValue { tag: 0, _pad: 0, bits: 0 };
        let keys = CString::new("nome").unwrap();
        unsafe {
            assert_eq!((tab.make_dict)(std::ptr::null(), std::ptr::null(), 0, &mut d), RT_OK);
            assert_eq!((tab.make_string)("Ana".as_ptr() as *const c_char, 3, &mut val), RT_OK);
            assert_eq!((tab.member_set)(&d, keys.as_ptr(), &val), RT_OK);
            let mut out = TValue { tag: 0, _pad: 0, bits: 0 };
            assert_eq!((tab.member_get)(&d, CString::new("nome").unwrap().as_ptr(), &mut out), RT_OK);
            assert_eq!(out.tag, TAG_STR);
            assert_eq!((tab.release)(&out), RT_OK);
            assert_eq!((tab.release)(&d), RT_OK);
            let _ = &mut key;
        }
    }
}
