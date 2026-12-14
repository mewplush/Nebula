//! Operações de runtime compartilhadas (Stage 4): aritmética, membros,
//! igualdade e conversão de erros. Usadas pelo interpretador de referência,
//! pela IR e pela VM — e expostas à ABI em `ffi.rs`.

use std::rc::Rc;
use std::cell::{Cell, RefCell};
use crate::ast::*;
use crate::error::{NebError, Pos};
use crate::value::*;

pub type IResult = Result<Value, NebError>;

pub fn binop_values(op: BinOp, l: Value, r: Value, pos: Pos, file: &str) -> IResult {
        let (ta, tb) = (l.type_name_pt().to_string(), r.type_name_pt().to_string());
        let tem_colecao = matches!(l, Value::List(_) | Value::Dict(_)) || matches!(r, Value::List(_) | Value::Dict(_));
        let tem_nulo = matches!(l, Value::Null) || matches!(r, Value::Null);
        match op {
            BinOp::Add => match (l,r) {
                (Value::Int(a),Value::Int(b))=>a.checked_add(b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(pos))),
                (Value::Float(a),Value::Float(b))=>Ok(Value::Float(a+b)),
                (Value::Int(a),Value::Float(b))=>Ok(Value::Float(a as f64 + b)),
                (Value::Float(a),Value::Int(b))=>Ok(Value::Float(a + b as f64)),
                (Value::Str(a),Value::Str(b))=>Ok(Value::Str(a+&b)),
                (Value::Str(a),b)=>Ok(Value::Str(format!("{}{}",a,stringify(&b)))),
                (a,Value::Str(b))=>Ok(Value::Str(format!("{}{}",stringify(&a),b))),
                (Value::List(a),Value::List(b))=>{ let mut v=a.borrow().clone(); v.extend(b.borrow().clone()); Ok(Value::List(Rc::new(RefCell::new(v)))) }
                _=>Err(NebError::runtime(msg_op_invalida("+", &ta, &tb, tem_colecao, tem_nulo), file, Some(pos)))
            },
            BinOp::Sub => match (l,r) {
                (Value::Int(a),Value::Int(b))=>a.checked_sub(b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(pos))),
                (l,r)=>num_bin(l,r,pos,file,|a,b|a-b,|a,b|a-b),
            },
            BinOp::Mul => match (l,r) {
                (Value::Int(a),Value::Int(b))=>a.checked_mul(b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(pos))),
                (Value::Float(a),Value::Float(b))=>Ok(Value::Float(a*b)),
                (Value::Int(a),Value::Float(b))=>Ok(Value::Float(a as f64 * b)),
                (Value::Float(a),Value::Int(b))=>Ok(Value::Float(a * b as f64)),
                (Value::Str(s),Value::Int(n))=>Ok(Value::Str(s.repeat(n.max(0) as usize))),
                _=>Err(NebError::runtime(msg_op_invalida("*", &ta, &tb, tem_colecao, tem_nulo), file, Some(pos)))
            },
            BinOp::Div => match (l,r) {
                (Value::Int(a),Value::Int(b))=> if b==0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a as f64 / b as f64)) },
                (Value::Float(a),Value::Float(b))=> if b==0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a/b)) },
                (Value::Int(a),Value::Float(b))=> if b==0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a as f64 / b)) },
                (Value::Float(a),Value::Int(b))=> if b==0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a / b as f64)) },
                _=>Err(NebError::runtime(msg_op_invalida("/", &ta, &tb, tem_colecao, tem_nulo), file, Some(pos)))
            },
            BinOp::Mod => match (l, r) {
                (Value::Float(a), Value::Float(b)) => if b == 0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a % b)) },
                (Value::Int(a), Value::Float(b)) => if b == 0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a as f64 % b)) },
                (Value::Float(a), Value::Int(b)) => if b == 0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a % b as f64)) },
                (l, r) => num_bin_int(l, r, pos, file, |a, b| if b == 0 { None } else { Some(a.wrapping_rem(b)) }),
            },
            BinOp::Pow => match (l,r) {
                (Value::Int(a),Value::Int(b))=> if b>=0 {
                    u32::try_from(b).ok().and_then(|e| a.checked_pow(e)).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(pos)))
                } else { Ok(Value::Float((a as f64).powf(b as f64))) },
                (Value::Float(a),Value::Float(b))=>Ok(Value::Float(a.powf(b))),
                (Value::Int(a),Value::Float(b))=>Ok(Value::Float((a as f64).powf(b))),
                (Value::Float(a),Value::Int(b))=>Ok(Value::Float(a.powf(b as f64))),
                _=>Err(NebError::runtime(msg_op_invalida("^", &ta, &tb, tem_colecao, tem_nulo), file, Some(pos)))
            },
            BinOp::Eq => Ok(Value::Bool(eq_val(&l,&r))),
            BinOp::Ne => Ok(Value::Bool(!eq_val(&l,&r))),
            BinOp::Lt => cmp_bin(l,r,pos,file,|a,b|a<b,|a,b|a<b,|a:&str,b:&str|a<b),
            BinOp::Gt => cmp_bin(l,r,pos,file,|a,b|a>b,|a,b|a>b,|a:&str,b:&str|a>b),
            BinOp::LtEq => cmp_bin(l,r,pos,file,|a,b|a<=b,|a,b|a<=b,|a:&str,b:&str|a<=b),
            BinOp::GtEq => cmp_bin(l,r,pos,file,|a,b|a>=b,|a,b|a>=b,|a:&str,b:&str|a>=b),
            BinOp::In => {
                let result = match &r {
                    Value::List(list) => list.borrow().iter().any(|x| eq_val(x, &l)),
                    Value::Dict(dict) => dict.borrow().contains(&l)
                        .map_err(|m| NebError::runtime(m, file, Some(pos)))?,
                    Value::Str(s) => match &l { Value::Str(sub) => s.contains(sub.as_str()), _ => false },
                    _ => return Err(NebError::runtime("Operador 'em' espera lista, dicionário ou string", file, Some(pos))),
                };
                Ok(Value::Bool(result))
            }
            BinOp::And | BinOp::Or => unreachable!(),
        }
    }


/// Ao membro (método ligado) de um objeto opaco nativo, se existir.
/// Usado por `member_get_value` e pelo nativo `janela_membro` (nebforge).
pub fn native_object_member(obj: &Rc<NativeObject>, name: &str) -> Option<Value> {
    let m = obj.methods.iter().find(|m| m.name == name)?;
    let (min_args, max_args, f) = (m.min_args, m.max_args, m.f.clone());
    let obj2 = obj.clone();
    let nome = name.to_string();
    Some(Value::Native(Rc::new(move |args| {
        if args.len() < min_args || args.len() > max_args {
            let esperado = if min_args == max_args { format!("{}", min_args) } else { format!("{}..{}", min_args, max_args) };
            return Err(NativeError::typed("Erro de Valor", format!("{}() espera {} argumento(s), recebeu {}", nome, esperado, args.len())));
        }
        f(&obj2, args)
    })))
}

pub fn member_get_value(target: Value, name: &str, pos: Pos, file: &str) -> IResult {
        match target {
            Value::SuperInst(inst, parent_class) => {
                if let Some(m) = find_method(&parent_class, name) {
                    return Ok(Value::Func(Rc::new(m.bind(inst.clone()))));
                }
                Err(NebError::runtime(format!("Método '{}' não encontrado na superclasse", name), file, Some(pos)))
            }
            Value::Module(m) => {
                if name.starts_with('_') {
                    return Err(NebError::runtime(format!("'{}' é privado no módulo '{}'", name, m.name), file, Some(pos)));
                }
                m.exports.get(name).cloned()
                    .ok_or_else(|| NebError::runtime(format!("'{}' não existe no módulo '{}'", name, m.name), file, Some(pos)))
            }
            Value::Dict(dict) => {
                let key = Value::Str(name.to_string());
                if let Ok(Some(v)) = dict.borrow().get(&key) { return Ok(v); }
                // methods on dict
                match name {
                    "chaves" => { let dict=dict.clone(); return Ok(Value::Native(Rc::new(move |_| { let ks = dict.borrow().keys(); Ok(Value::List(Rc::new(RefCell::new(ks)))) }))); }
                    "valores" => { let dict=dict.clone(); return Ok(Value::Native(Rc::new(move |_| { let vs = dict.borrow().values(); Ok(Value::List(Rc::new(RefCell::new(vs)))) }))); }
                    "tem" => { let dict=dict.clone(); return Ok(Value::Native(Rc::new(move |args| { let k=args.get(0).cloned().unwrap_or(Value::Null); Ok(Value::Bool(dict.borrow().contains(&k).map_err(|m| m)?)) }))); }
                    "apagar" | "remover" => { let dict=dict.clone(); return Ok(Value::Native(Rc::new(move |args| { let k=args.get(0).cloned().unwrap_or(Value::Null); Ok(Value::Bool(dict.borrow_mut().delete(&k)?)) }))); }
                    "limpar" => { let dict=dict.clone(); return Ok(Value::Native(Rc::new(move |_| { dict.borrow_mut().clear(); Ok(Value::Null) }))); }
                    "tamanho" => return Ok(Value::Int(dict.borrow().len() as i64)),
                    _ => {}
                }
                Err(NebError::runtime(format!("Chave '{}' não encontrada", name), file, Some(pos)))
            }
            Value::Instance(inst) => {
                // field?
                if let Some(v) = inst.borrow().fields.get(name).cloned() { return Ok(v); }
                // method?
                let class = inst.borrow().class.clone();
                if let Some(m) = find_method(&class, name) {
                    return Ok(Value::Func(Rc::new(m.bind(inst.clone()))));
                }
                Err(NebError::runtime(format!("Membro '{}' não encontrado na instância de {}", name, inst.borrow().class.name), file, Some(pos)))
            }
            Value::List(l) => {
                match name {
                    "tamanho" => { let len = l.borrow().len() as i64; Ok(Value::Native(Rc::new(move |_a| Ok(Value::Int(len))))) }
                    "adicionar" | "empurrar" | "colocar" => {
                        let list = l.clone();
                        Ok(Value::Native(Rc::new(move |args| {
                            for a in args { list.borrow_mut().push(a); }
                            Ok(Value::Null)
                        })))
                    }
                    // Forma com ponto muta o receptor e o devolve (a global
                    // `ordenar(lista)`/`inverter(lista)` segue pura).
                    "ordenar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |_| { let sorted = { let items = list.borrow().clone(); sort_values(&items)? }; *list.borrow_mut() = sorted; Ok(Value::List(list.clone())) }))) }
                    "inverter" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |_| { list.borrow_mut().reverse(); Ok(Value::List(list.clone())) }))) }
                    "fatiar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let items = list.borrow(); let (s, e) = slice_range(items.len(), a_int(&args, 0)?, args.get(1).map(|_| a_int(&args, 1)).transpose()?);
                        Ok(Value::List(Rc::new(RefCell::new(items[s..e].to_vec()))))
                    }))) }
                    "estourar" | "pop" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let mut items = list.borrow_mut();
                        if items.is_empty() { return Err(NativeError::Msg("estourar() de lista vazia".to_string())); }
                        let idx = if args.is_empty() { items.len() - 1 } else {
                            let i = a_int(&args, 0)?; let n = items.len() as i64;
                            let ix = if i < 0 { i + n } else { i };
                            if ix < 0 || ix >= n { return Err(NativeError::Msg(format!("Índice {i} fora do intervalo: a lista tem {n} itens (índices válidos de 0 a {})", n - 1))); }
                            ix as usize
                        };
                        Ok(items.remove(idx))
                    }))) }
                    "inserir" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let idx = a_int(&args, 0)?; let val = args.get(1).cloned().unwrap_or(Value::Null);
                        let mut items = list.borrow_mut(); let n = items.len() as i64;
                        let ix = (if idx < 0 { idx + n } else { idx }).clamp(0, n) as usize;
                        items.insert(ix, val); Ok(Value::Null)
                    }))) }
                    "remover" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let val = args.get(0).cloned().unwrap_or(Value::Null);
                        let mut items = list.borrow_mut();
                        if let Some(i) = items.iter().position(|x| eq_val(x, &val)) { items.remove(i); Ok(Value::Bool(true)) } else { Ok(Value::Bool(false)) }
                    }))) }
                    "procurar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let val = args.get(0).cloned().unwrap_or(Value::Null);
                        let items = list.borrow();
                        Ok(Value::Int(items.iter().position(|x| eq_val(x, &val)).map(|i| i as i64).unwrap_or(-1)))
                    }))) }
                    "contem" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let val = args.get(0).cloned().unwrap_or(Value::Null);
                        Ok(Value::Bool(list.borrow().iter().any(|x| eq_val(x, &val))))
                    }))) }
                    "juntar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let sep = if args.is_empty() { String::new() } else { a_str(&args, 0)? };
                        let parts: Vec<String> = list.borrow().iter().map(stringify).collect();
                        Ok(Value::Str(parts.join(&sep)))
                    }))) }
                    _ => Err(NebError::runtime(format!("Lista não tem membro '{}'", name), file, Some(pos)))
                }
            }
            Value::Str(s) => {
                match name {
                    "tamanho" => Ok(Value::Int(s.chars().count() as i64)),
                    "maiusculo" => Ok(Value::Str(s.to_uppercase())),
                    "minusculo" => Ok(Value::Str(s.to_lowercase())),
                    "limpar" => Ok(Value::Str(s.trim().to_string())),
                    "dividir" | "picotar" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let sep = a_str(&args, 0)?;
                        let parts: Vec<Value> = if sep.is_empty() {
                            text.chars().map(|c| Value::Str(c.to_string())).collect()
                        } else { text.split(&sep).map(|p| Value::Str(p.to_string())).collect() };
                        Ok(Value::List(Rc::new(RefCell::new(parts))))
                    }))) }
                    "substituir" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| {
                        Ok(Value::Str(text.replace(&a_str(&args, 0)?, &a_str(&args, 1)?)))
                    }))) }
                    "começa_com" | "comeca_com" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| Ok(Value::Bool(text.starts_with(&a_str(&args, 0)?)))))) }
                    "termina_com" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| Ok(Value::Bool(text.ends_with(&a_str(&args, 0)?)))))) }
                    "encontrar" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let sub = a_str(&args, 0)?;
                        if sub.is_empty() { return Ok(Value::Int(0)); }
                        match text.find(&sub) {
                            Some(byte_idx) => Ok(Value::Int(text[..byte_idx].chars().count() as i64)),
                            None => Ok(Value::Int(-1)),
                        }
                    }))) }
                    "subtexto" | "fatiar" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let chars: Vec<char> = text.chars().collect();
                        let (st, en) = slice_range(chars.len(), a_int(&args, 0)?, args.get(1).map(|_| a_int(&args, 1)).transpose()?);
                        Ok(Value::Str(chars[st..en].iter().collect()))
                    }))) }
                    "repetir" => { let text = s.clone(); Ok(Value::Native(Rc::new(move |args| Ok(Value::Str(text.repeat(a_int(&args, 0)?.max(0) as usize)))))) }
                    _ => Err(NebError::runtime(format!("String não tem membro '{}'", name), file, Some(pos)))
                }
            }
            Value::Class(class) => {
                // Método estático: chamado na classe (`Arquivo.ler(...)`).
                // Sem `esse` como 1º parâmetro é estático; com `esse`, é de instância.
                let mut cur: Option<Rc<Class>> = Some(class.clone());
                while let Some(c) = cur {
                    if let Some(m) = c.methods.get(name) {
                        if m.params.first().map(|s| s.as_str()) == Some("esse") {
                            return Err(NebError::runtime(format!("O método '{}' de '{}' é de instância: chame-o numa instância (método estático não declara 'esse')", name, c.name), file, Some(pos)));
                        }
                        return Ok(Value::Func(m.clone()));
                    }
                    if let Some(m) = c.ir_methods.get(name) {
                        return Ok(Value::IRClosure(Rc::new(IRClosure {
                            name: name.to_string(), module: m.module, func: m.func,
                            captures: m.captures.clone(), default_closures: m.default_closures.clone(),
                            bound: None, globals: m.globals.clone(),
                        })));
                    }
                    if let Some(m) = c.native_methods.get(name) {
                        return Ok(Value::NativeClosure(m.clone()));
                    }
                    cur = c.parent.clone();
                }
                Err(NebError::runtime(format!("A classe '{}' não tem o método estático '{}'", class.name, name), file, Some(pos)))
            }
            Value::NativeObject(obj) => {
                match native_object_member(&obj, name) {
                    Some(v) => Ok(v),
                    None => Err(NebError::runtime(format!("'{}' não tem o método '{}'", obj.type_name, name), file, Some(pos))),
                }
            }
            _ => Err(NebError::runtime(format!("Valor não possui membro '{}'", name), file, Some(pos))),
        }
    }


pub fn find_method(class: &Rc<Class>, name: &str) -> Option<Rc<Func>> {
    if let Some(m) = class.methods.get(name) { return Some(m.clone()); }
    if let Some(p) = &class.parent { return find_method(p, name); }
    None
}

pub fn eq_val(a: &Value, b: &Value) -> bool {
    eq_val_inner(a, b, 0)
}

fn eq_val_inner(a: &Value, b: &Value, depth: usize) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Float(x), Value::Float(y)) => x == y,
        (Value::Int(x), Value::Float(y)) => (*x as f64) == *y,
        (Value::Float(x), Value::Int(y)) => *x == (*y as f64),
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        // listas comparam elemento a elemento (como no PyNeb); o limite de
        // profundidade protege contra listas cíclicas (a si mesmas).
        (Value::List(x), Value::List(y)) => {
            if Rc::ptr_eq(x, y) { return true; }
            if depth >= 100 { return false; }
            let xb = x.borrow();
            let yb = y.borrow();
            xb.len() == yb.len() && xb.iter().zip(yb.iter()).all(|(u, v)| eq_val_inner(u, v, depth + 1))
        }
        // objetos comparam por identidade
        (Value::Dict(x), Value::Dict(y)) => Rc::ptr_eq(x, y),
        (Value::Instance(x), Value::Instance(y)) => Rc::ptr_eq(x, y),
        (Value::Class(x), Value::Class(y)) => Rc::ptr_eq(x, y),
        (Value::Func(x), Value::Func(y)) => Rc::ptr_eq(x, y),
        (Value::IRClosure(x), Value::IRClosure(y)) => Rc::ptr_eq(x, y),
        (Value::NativeClosure(x), Value::NativeClosure(y)) => Rc::ptr_eq(x, y),
        (Value::Module(x), Value::Module(y)) => Rc::ptr_eq(x, y),
        (Value::SuperInst(x, _), Value::SuperInst(y, _)) => Rc::ptr_eq(x, y),
        (Value::NativeObject(x), Value::NativeObject(y)) => Rc::ptr_eq(x, y),
        _ => false,
    }
}

fn msg_cmp_invalida(l: &Value, r: &Value) -> String {
    let (a, b) = (l.type_name_pt(), r.type_name_pt());
    let mistura = (matches!(l, Value::Str(_)) && matches!(r, Value::Int(_) | Value::Float(_)))
        || (matches!(r, Value::Str(_)) && matches!(l, Value::Int(_) | Value::Float(_)));
    let mut msg = if mistura {
        format!("Comparação inválida entre {a} e {b}: tipos diferentes não se comparam com <, >, <= ou >=. Se um lado veio de entrada(), ele é texto: use inteiro(...) ou real(...) para converter antes de comparar")
    } else {
        format!("Comparação inválida entre {a} e {b}: só números com números e textos com textos podem ser comparados com <, >, <= ou >=")
    };
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        msg += ". Se um lado é nulo, ele pode vir de entrada() sem linha para ler: preencha o campo Entrada com mais linhas";
    }
    msg
}
fn msg_num_invalida(l: &Value, r: &Value) -> String {
    let (a, b) = (l.type_name_pt(), r.type_name_pt());
    let mistura = (matches!(l, Value::Str(_)) && matches!(r, Value::Int(_) | Value::Float(_)))
        || (matches!(r, Value::Str(_)) && matches!(l, Value::Int(_) | Value::Float(_)));
    let colecao = matches!(l, Value::List(_) | Value::Dict(_)) || matches!(r, Value::List(_) | Value::Dict(_));
    let mut msg = if mistura {
        format!("Operação numérica inválida entre {a} e {b}: os dois lados precisam ser números. Se um lado veio de entrada(), ele é texto: use inteiro(...) ou real(...) para converter antes de operar")
    } else {
        format!("Operação numérica inválida entre {a} e {b}: os dois lados precisam ser números")
    };
    if colecao {
        msg += ". Se um lado é a lista inteira e você está num laço para cada, opere sobre a variável do laço (ex.: l), não sobre a lista";
    }
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        msg += ". Se um lado é nulo, ele pode vir de entrada() sem linha para ler: preencha o campo Entrada com mais linhas";
    }
    msg
}
fn msg_op_invalida(simbolo: &str, a: &str, b: &str, tem_colecao: bool, tem_nulo: bool) -> String {
    let mut msg = format!("Operação '{simbolo}' inválida entre {a} e {b}: tipos incompatíveis para este operador");
    if tem_colecao {
        msg += ". Se um lado é a lista inteira e você está num laço para cada, opere sobre a variável do laço (ex.: l), não sobre a lista";
    }
    if tem_nulo {
        msg += ". Se um lado é nulo, ele pode vir de entrada() sem linha para ler: preencha o campo Entrada com mais linhas";
    }
    msg
}
fn msg_resto_invalido(l: &Value, r: &Value) -> String {
    let (a, b) = (l.type_name_pt(), r.type_name_pt());
    let mut msg = format!("Operação inteira inválida entre {a} e {b}: o resto (%) só aceita números inteiros dos dois lados");
    if matches!(l, Value::List(_) | Value::Dict(_)) || matches!(r, Value::List(_) | Value::Dict(_)) {
        msg += ". Se um lado é a lista inteira e você está num laço para cada, teste a variável do laço (ex.: l % 2 == 0), não a lista";
    }
    if matches!(l, Value::Null) || matches!(r, Value::Null) {
        msg += ". Se um lado é nulo, ele pode vir de entrada() sem linha para ler: preencha o campo Entrada com mais linhas";
    }
    msg
}
fn num_bin(l:Value,r:Value,pos:Pos,file:&str,fi:fn(i64,i64)->i64,ff:fn(f64,f64)->f64)->IResult{
    let msg = msg_num_invalida(&l, &r);
    match (l,r){ (Value::Int(a),Value::Int(b))=>Ok(Value::Int(fi(a,b))), (Value::Float(a),Value::Float(b))=>Ok(Value::Float(ff(a,b))), (Value::Int(a),Value::Float(b))=>Ok(Value::Float(ff(a as f64,b))), (Value::Float(a),Value::Int(b))=>Ok(Value::Float(ff(a,b as f64))), _=>Err(NebError::runtime(msg,file,Some(pos))) }
}
fn num_bin_int(l:Value,r:Value,pos:Pos,file:&str,f:fn(i64,i64)->Option<i64>)->IResult{
    let msg = msg_resto_invalido(&l, &r);
    match (l,r){ (Value::Int(a),Value::Int(b))=> f(a,b).map(Value::Int).ok_or_else(|| NebError::runtime("Divisão por zero",file,Some(pos))), _=>Err(NebError::runtime(msg,file,Some(pos))) }
}
fn cmp_bin(l:Value,r:Value,pos:Pos,file:&str,fi:fn(i64,i64)->bool,ff:fn(f64,f64)->bool,fs:fn(&str,&str)->bool)->IResult{
    let msg = msg_cmp_invalida(&l, &r);
    match (l,r){ (Value::Int(a),Value::Int(b))=>Ok(Value::Bool(fi(a,b))), (Value::Float(a),Value::Float(b))=>Ok(Value::Bool(ff(a,b))), (Value::Int(a),Value::Float(b))=>Ok(Value::Bool(ff(a as f64,b))), (Value::Float(a),Value::Int(b))=>Ok(Value::Bool(ff(a,b as f64))), (Value::Str(a),Value::Str(b))=>Ok(Value::Bool(fs(&a,&b))), _=>Err(NebError::runtime(msg,file,Some(pos))) }
}
pub(crate) fn as_int(v: Option<&Value>) -> Result<i64, String> { match v { Some(Value::Int(n))=>Ok(*n), _=>Err("esperava número inteiro".to_string()) } }
pub(crate) fn a_str(args: &[Value], i: usize) -> Result<String, String> {
    match args.get(i) { Some(Value::Str(s)) => Ok(s.clone()), _ => Err(format!("esperava string no argumento {}", i + 1)) }
}
pub(crate) fn a_int(args: &[Value], i: usize) -> Result<i64, String> {
    match args.get(i) { Some(Value::Int(n)) => Ok(*n), Some(Value::Float(n)) => Ok(*n as i64), _ => Err(format!("esperava número no argumento {}", i + 1)) }
}
pub(crate) fn a_float(args: &[Value], i: usize) -> Result<f64, String> {
    match args.get(i) { Some(Value::Int(n)) => Ok(*n as f64), Some(Value::Float(n)) => Ok(*n), _ => Err(format!("esperava número no argumento {}", i + 1)) }
}
pub(crate) fn a_list(args: &[Value], i: usize) -> Result<Rc<RefCell<Vec<Value>>>, String> {
    match args.get(i) { Some(Value::List(l)) => Ok(l.clone()), _ => Err(format!("esperava lista no argumento {}", i + 1)) }
}
pub(crate) fn val_to_string(v: &Value) -> String {
    match v { Value::Str(s) => s.clone(), other => format!("{}", other) }
}

/// Hook de conversão para texto: o hospedeiro (interpretador/IR) registra
/// como chamar o método `texto(esse)` de uma instância. Sem hook, vale o
/// fallback via HOST_CALL da ABI (backend nativo/.exe standalone).
pub type TextoHook = fn(&Value) -> Option<Value>;

thread_local! {
    static TEXTO_HOOK: Cell<Option<TextoHook>> = const { Cell::new(None) };
    static IN_TEXTO: Cell<bool> = const { Cell::new(false) };
}

pub fn set_texto_hook(h: Option<TextoHook>) { TEXTO_HOOK.with(|c| c.set(h)); }

fn class_has_method(class: &Rc<Class>, name: &str) -> bool {
    if class.methods.contains_key(name) || class.ir_methods.contains_key(name) || class.native_methods.contains_key(name) { return true; }
    match &class.parent { Some(p) => class_has_method(p, name), None => false }
}

/// Conversão para texto visível ao usuário (`texto()`, `falar`,
/// interpolação, concatenação, `juntar`): se a instância declara método
/// `texto`, ele é chamado (uma vez — guarda de reentrância) e o retorno
/// vira o texto. Sem método, se a chamada falhar, ou se ela retornar a
/// própria instância, vale o formato padrão `<instância de X>`.
/// NÃO usar em mensagens de erro/diagnóstico.
pub fn stringify(v: &Value) -> String {
    let (inst_rc, class) = match v {
        Value::Instance(inst) => (inst.clone(), inst.borrow().class.clone()),
        _ => return val_to_string(v),
    };
    if !class_has_method(&class, "texto") { return val_to_string(v); }
    if IN_TEXTO.with(|c| c.get()) { return val_to_string(v); }
    IN_TEXTO.with(|c| c.set(true));
    let r = TEXTO_HOOK.with(|c| c.get()).and_then(|h| h(v)).or_else(|| crate::ffi::try_rt_texto(v));
    IN_TEXTO.with(|c| c.set(false));
    match r {
        Some(Value::Str(s)) => s,
        Some(other) => {
            if let Value::Instance(o) = &other {
                if Rc::ptr_eq(o, &inst_rc) { return val_to_string(v); }
            }
            val_to_string(&other)
        }
        None => val_to_string(v),
    }
}
/// Intervalo [início, fim) normalizado para len: negativos contam do fim, valores são limitados.
pub(crate) fn slice_range(len: usize, start: i64, end: Option<i64>) -> (usize, usize) {
    let norm = |x: i64, default: i64| -> usize {
        let v = if x < 0 { x + len as i64 } else { x };
        let _ = default;
        v.clamp(0, len as i64) as usize
    };
    let s = norm(start, 0);
    let e = end.map(|x| norm(x, len as i64)).unwrap_or(len);
    if e < s { (s, s) } else { (s, e) }
}
pub(crate) fn sort_values(items: &[Value]) -> Result<Vec<Value>, String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Cat { Num, Str, Bool, Null }
    let cat = |v: &Value| match v {
        Value::Int(_) | Value::Float(_) => Cat::Num,
        Value::Str(_) => Cat::Str,
        Value::Bool(_) => Cat::Bool,
        Value::Null => Cat::Null,
        _ => Cat::Null,
    };
    let mut cats: Vec<Cat> = Vec::new();
    for it in items {
        let c = cat(it);
        if !matches!(it, Value::Int(_) | Value::Float(_) | Value::Str(_) | Value::Bool(_) | Value::Null) {
            return Err("elementos não ordenáveis".to_string());
        }
        if c != Cat::Null && !cats.contains(&c) { cats.push(c); }
    }
    if cats.len() > 1 { return Err("elementos não ordenáveis (tipos mistos)".to_string()); }
    let mut out = items.to_vec();
    out.sort_by(|a, b| match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Bool(x), Value::Bool(y)) => x.cmp(y),
        (Value::Int(x), Value::Float(y)) => (*x as f64).partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
        (Value::Float(x), Value::Int(y)) => x.partial_cmp(&(*y as f64)).unwrap_or(std::cmp::Ordering::Equal),
        (Value::Float(x), Value::Float(y)) => x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal),
        _ => std::cmp::Ordering::Equal,
    });
    Ok(out)
}
pub fn to_i64(v: &Value, pos: Pos, file: &str) -> Result<i64, NebError> { match v { Value::Int(n)=>Ok(*n), Value::Float(n)=>Ok(*n as i64), _=>Err(NebError::runtime("Esperava número inteiro", file, Some(pos))) } }

/// Procura o código-fonte de um módulo: relativo ao arquivo atual, cwd e
/// caminhos da biblioteca padrão ($NEB_STDLIB e `<dir do executável>/stdlib`).
/// Devolve (caminho, fonte) ou None.

pub fn error_to_value(e: &NebError) -> Value {
    let mut d = DictVal::new();
    let _ = d.set(Value::Str("mensagem".to_string()), Value::Str(e.details.clone()));
    let _ = d.set(Value::Str("tipo".to_string()), Value::Str(e.name.clone()));
    let _ = d.set(Value::Str("arquivo".to_string()), Value::Str(e.file.clone()));
    let (line, col) = match e.pos { Some(p) => (Value::Int(p.line as i64), Value::Int(p.col as i64)), None => (Value::Null, Value::Null) };
    let _ = d.set(Value::Str("linha".to_string()), line);
    let _ = d.set(Value::Str("coluna".to_string()), col);
    Value::Dict(Rc::new(RefCell::new(d)))
}

/// Expressão sem efeitos colaterais (sem chamadas/atribuições): segura para avaliar ao importar.

pub fn is_pure(e: &Expr) -> bool {
    match e {
        Expr::Int(..) | Expr::Float(..) | Expr::Str(..) | Expr::Bool(..) | Expr::Nulo(_) | Expr::Lambda { .. } => true,
        Expr::Var(..) => true,
        Expr::Unary { expr, .. } => is_pure(expr),
        Expr::Binary { left, right, .. } => is_pure(left) && is_pure(right),
        Expr::List(v, _) => v.iter().all(is_pure),
        Expr::Dict(v, _) => v.iter().all(|(k, x)| is_pure(k) && is_pure(x)),
        Expr::IfExpr { cond, then_b, else_b, .. } => is_pure(cond) && is_pure(then_b) && is_pure(else_b),
        _ => false,
    }
}