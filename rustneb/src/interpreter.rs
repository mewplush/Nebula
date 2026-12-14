use std::rc::Rc;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use crate::ast::*;
use crate::error::{NebError, Pos};
use crate::value::*;
use nebrt::ops::{binop_values, member_get_value, eq_val, error_to_value, is_pure, to_i64, find_method};
use nebrt::builtins::install_builtins_into;

pub struct Interpreter {
    pub globals: Env,
    pub file: String,
    depth: usize,
    importing: Vec<String>,
    /// módulos embutidos no .exe (nome do módulo -> código-fonte)
    pub bundle: HashMap<String, String>,
}

const MAX_DEPTH: usize = 2000;

#[derive(Debug)]
pub enum Flow { Return(Value), Break, Continue }

type IResult = Result<Value, NebError>;
type SResult = Result<(), FlowError>;

#[derive(Debug)]
enum FlowError { Err(NebError), Return(Value), Break(Pos), Continue(Pos) }

impl From<NebError> for FlowError { fn from(e: NebError) -> Self { FlowError::Err(e) } }

thread_local! {
    static CURRENT: Cell<*mut Interpreter> = const { Cell::new(std::ptr::null_mut()) };
}

/// Hook de `stringify` do nebrt: chama o método `texto(esse)` da instância
/// pelo despachante do interpretador (reentrância segura: o interpretador
/// já executa chamadas aninhadas; o CURRENT é o mesmo truque do backend
/// nativo). Retorno não-texto ou erro viram None → formato padrão.
fn texto_hook(v: &Value) -> Option<Value> {
    let p = CURRENT.with(|c| c.get());
    if p.is_null() { return None; }
    let interp = unsafe { &mut *p };
    let inst = match v { Value::Instance(i) => i.clone(), _ => return None };
    let class = inst.borrow().class.clone();
    let m = find_method(&class, "texto")?;
    let bound = Value::Func(Rc::new(m.bind(inst)));
    interp.call_value(bound, Vec::new(), Pos::new(0, 0)).ok()
}

impl Interpreter {
    pub fn new() -> Self { Self::new_with_file("<program>") }
    pub fn new_with_file(file: &str) -> Self {
        let globals = Env::new();
        let i = Self { globals, file: file.to_string(), depth: 0, importing: Vec::new(), bundle: HashMap::new() };
        i.install_builtins();
        i
    }

    fn install_builtins(&self) { install_builtins_into(&self.globals); }
}

impl Interpreter {
    pub fn run(&mut self, stmts: &[Stmt]) -> IResult {
        let prev = CURRENT.with(|c| { let p = c.get(); c.set(self as *mut Interpreter); p });
        nebrt::ops::set_texto_hook(Some(texto_hook));
        let r = self.run_inner(stmts);
        CURRENT.with(|c| c.set(prev));
        if prev.is_null() { nebrt::ops::set_texto_hook(None); }
        r
    }

    fn run_inner(&mut self, stmts: &[Stmt]) -> IResult {
        let env = self.globals.clone();
        match self.exec_block(stmts, &env) {
            Ok(()) => {
                // entrypoint: se existir função principal(), chama
                if let Some(Value::Func(f)) = env.get("principal") {
                    return self.call_func(&f, vec![], None, Pos::new(0,0));
                }
                Ok(Value::Null)
            },
            Err(FlowError::Return(v)) => Ok(v),
            Err(FlowError::Err(e)) => Err(e),
            Err(FlowError::Break(lp)) => Err(NebError::runtime("'quebrar' fora de laço", &self.file, Some(lp))),
            Err(FlowError::Continue(lp)) => Err(NebError::runtime("'continuar' fora de laço", &self.file, Some(lp))),
        }
    }

    fn exec_block(&mut self, stmts: &[Stmt], env: &Env) -> SResult {
        for s in stmts { self.exec_stmt(s, env)?; }
        Ok(())
    }

    fn exec_stmt(&mut self, stmt: &Stmt, env: &Env) -> SResult {
        match stmt {
            Stmt::Expr(e) => { self.eval(e, env)?; Ok(()) }
            Stmt::Decl { name, value, constant, .. } => {
                let v = self.eval(value, env)?;
                if *constant { env.define_const(name, v); } else { env.define(name, v); }
                Ok(())
            }
            Stmt::Assign { name, value, pos } => {
                let v = self.eval(value, env)?;
                env.set(name, v).map_err(|m| FlowError::Err(NebError::runtime(m, &self.file, Some(*pos))))?;
                Ok(())
            }
            Stmt::MemberAssign { target, name, value, pos } => {
                let t = self.eval(target, env)?;
                let v = self.eval(value, env)?;
                match t {
                    Value::Instance(inst) => { inst.borrow_mut().fields.insert(name.clone(), v); Ok(()) }
                    Value::Dict(dict) => {
                        dict.borrow_mut().set(Value::Str(name.clone()), v)
                            .map_err(|m| FlowError::Err(NebError::runtime(m, &self.file, Some(*pos))))?;
                        Ok(())
                    }
                    _ => Err(FlowError::Err(NebError::runtime("Atribuição de membro só é suportada em instâncias", &self.file, Some(*pos))))
                }
            }
            Stmt::IndexAssign { target, index, value, pos } => {
                let t = self.eval(target, env)?; let idx = self.eval(index, env)?; let v = self.eval(value, env)?;
                let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
                match (t, idx) {
                    (Value::List(list), Value::Int(i)) => {
                        let mut l = list.borrow_mut();
                        let ix = if i<0 { (l.len() as i64 + i) as usize } else { i as usize };
                        if ix >= l.len() { return Err(FlowError::Err(NebError::runtime(if l.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", l.len(), l.len() as i64 - 1) }, &self.file, Some(*pos)))); }
                        l[ix] = v; Ok(())
                    }
                    (Value::Dict(dict), key) => {
                        dict.borrow_mut().set(key, v)
                            .map_err(|m| FlowError::Err(NebError::runtime(m, &self.file, Some(*pos))))?;
                        Ok(())
                    }
                    _ => Err(FlowError::Err(NebError::runtime(format!("Atribuição por índice inválida: não dá para atribuir em {ta} com índice {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), &self.file, Some(*pos))))
                }
            }
            Stmt::If { cond, then_body, else_body, .. } => {
                let c = self.eval(cond, env)?;
                if c.truthy() { self.exec_block(then_body, &Env::child(env))?; }
                else { self.exec_block(else_body, &Env::child(env))?; }
                Ok(())
            }
            Stmt::While { cond, body, .. } => {
                loop {
                    let c = self.eval(cond, env)?;
                    if !c.truthy() { break; }
                    match self.exec_block(body, &Env::child(env)) {
                        Ok(()) => {}
                        Err(FlowError::Break(_)) => break,
                        Err(FlowError::Continue(_)) => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            Stmt::ForEach { var, iter, body, .. } => {
                let it = self.eval(iter, env)?;
                let items: Vec<Value> = match it {
                    Value::List(l) => l.borrow().clone(),
                    Value::Str(s) => s.chars().map(|c| Value::Str(c.to_string())).collect(),
                    Value::Dict(d) => d.borrow().keys(),
                    _ => return Err(FlowError::Err(NebError::runtime("Valor não é iterável no 'para cada'", &self.file, None))),
                };
                for item in items {
                    let local = Env::child(env);
                    local.define(var, item);
                    match self.exec_block(body, &local) {
                        Ok(()) => {}
                        Err(FlowError::Break(_)) => break,
                        Err(FlowError::Continue(_)) => continue,
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            Stmt::FuncDef { name, params, defaults, param_types, body, .. } => {
                let f = self.make_func(name, params, defaults, param_types, body, env)?;
                env.define(name, Value::Func(Rc::new(f)));
                Ok(())
            }
            Stmt::Return(expr, _) => {
                let v = match expr { Some(e)=>self.eval(e, env)?, None=>Value::Null };
                Err(FlowError::Return(v))
            }
            Stmt::Block(stmts) => self.exec_block(stmts, &Env::child(env)),
            Stmt::EnumDecl { name, variants, .. } => {
                let class = Rc::new(Class { name: name.clone(), parent: None, methods: HashMap::new(), ir_methods: HashMap::new(), native_methods: HashMap::new() });
                let inst = Rc::new(RefCell::new(Instance { class: class.clone(), fields: HashMap::new() }));
                for vname in variants {
                    let variant = Rc::new(RefCell::new(Instance { class: class.clone(), fields: HashMap::new() }));
                    variant.borrow_mut().fields.insert("nome".to_string(), Value::Str(vname.clone()));
                    inst.borrow_mut().fields.insert(vname.clone(), Value::Instance(variant));
                }
                env.define(name, Value::Instance(inst));
                Ok(())
            }
            Stmt::ClassDef { name, parent, methods, .. } => {
                let parent_class = if let Some(pname) = parent {
                    match env.get(pname) {
                        Some(Value::Class(c)) => Some(c),
                        _ => return Err(FlowError::Err(NebError::name_err(format!("Superclasse '{}' não encontrada", pname), &self.file, None))),
                    }
                } else { None };
                let mut m = HashMap::new();
                let mut defaults: Vec<(String, Expr)> = Vec::new();
                for meth in methods {
                    match meth {
                        Stmt::FuncDef { name: mn, params, defaults: pdefs, param_types: ptypes, body, .. } => {
                            let f = self.make_func(mn, params, pdefs, ptypes, body, env)?;
                            m.insert(mn.clone(), Rc::new(f));
                        }
                        Stmt::Decl { name: dn, value, .. } => {
                            defaults.push((dn.clone(), value.clone()));
                        }
                        _ => {}
                    }
                }
                // store defaults as a special __init_defaults__ method? simpler: attach by using closure trick not available.
                // Instead encode defaults in class by generating a synthetic constructor wrapper at instantiation time.
                // We'll store defaults in a global side map via a hidden field name convention on env: not clean.
                // Easiest: bake defaults into a Native-like init marker by storing on a thread-local? no.
                // Pragmatic: keep defaults in a special method name "__defaults__" that returns nothing but we can't.
                // We'll instead just register the class and also store defaults by defining a hidden function.
                let class = Rc::new(Class { name: name.clone(), parent: parent_class, methods: m, ir_methods: HashMap::new(), native_methods: HashMap::new() });
                // stash defaults on globals with mangled name
                if !defaults.is_empty() {
                    // build a synthetic Func that sets fields
                    let body: Vec<Stmt> = defaults.into_iter().map(|(dn, dv)| {
                        Stmt::MemberAssign { target: Expr::Var("esse".to_string(), Pos::new(0,0)), name: dn, value: dv, pos: Pos::new(0,0) }
                    }).collect();
                    let f = Rc::new(Func::simple("__defaults__", vec!["esse".to_string()], body, env.clone()));
                    // store as a method by recreating class
                    let mut methods2 = class.methods.clone();
                    methods2.insert("__defaults__".to_string(), f);
                    let class2 = Rc::new(Class { name: name.clone(), parent: class.parent.clone(), methods: methods2, ir_methods: HashMap::new(), native_methods: HashMap::new() });
                    env.define(name, Value::Class(class2));
                } else {
                    env.define(name, Value::Class(class));
                }
                Ok(())
            }
            Stmt::ForRange { var, start, end, step, body, pos } => {
                let s = self.eval(start, env)?; let e = self.eval(end, env)?;
                let st = if let Some(stp) = step { self.eval(stp, env)? } else { Value::Int(1) };
                let (mut cur, end_i, step_i) = (to_i64(&s, *pos, &self.file)?, to_i64(&e, *pos, &self.file)?, to_i64(&st, *pos, &self.file)?);
                if step_i == 0 { return Err(FlowError::Err(NebError::runtime("passo não pode ser 0", &self.file, Some(*pos)))); }
                while (step_i > 0 && cur <= end_i) || (step_i < 0 && cur >= end_i) {
                    let local = Env::child(env);
                    local.define(var, Value::Int(cur));
                    match self.exec_block(body, &local) {
                        Ok(()) => {}
                        Err(FlowError::Break(_)) => break,
                        Err(FlowError::Continue(_)) => { cur += step_i; continue; }
                        Err(e) => return Err(e),
                    }
                    cur += step_i;
                }
                Ok(())
            }
            Stmt::TryCatch { try_body, err_name, catch_body, .. } => {
                match self.exec_block(try_body, &Env::child(env)) {
                    Ok(()) => Ok(()),
                    Err(FlowError::Err(e)) => {
                        let local = Env::child(env);
                        if let Some(n) = err_name { local.define(n, error_to_value(&e)); }
                        self.exec_block(catch_body, &local)
                    }
                    Err(other) => Err(other),
                }
            }
            Stmt::Switch { expr, cases, default, .. } => {
                let val = self.eval(expr, env)?;
                for (cv, body) in cases {
                    let case_v = self.eval(cv, env)?;
                    if eq_val(&val, &case_v) { return self.exec_block(body, &Env::child(env)); }
                }
                if let Some(body) = default { return self.exec_block(body, &Env::child(env)); }
                Ok(())
            }
            Stmt::Import { names, module, alias, pos } => {
                self.exec_import(names, module, alias.as_deref(), env, *pos).map_err(FlowError::Err)?;
                Ok(())
            }
            Stmt::Conferir { cond, msg, name, pos } => {
                let c = self.eval(cond, env)?;
                if !c.truthy() {
                    let m = if let Some(e) = msg { format!("{}", self.eval(e, env)?) } else { "Conferência falhou".to_string() };
                    let err = match name {
                        Some(n) => { let n = format!("{}", self.eval(n, env)?); NebError::new(&n, m, &self.file, Some(*pos)) }
                        None => NebError::runtime(m, &self.file, Some(*pos)),
                    };
                    return Err(FlowError::Err(err));
                }
                Ok(())
            }
            Stmt::Raise { name, details, pos } => {
                let n = format!("{}", self.eval(name, env)?);
                let d = format!("{}", self.eval(details, env)?);
                Err(FlowError::Err(NebError::new(&n, d, &self.file, Some(*pos))))
            }
            Stmt::Break(lp) => Err(FlowError::Break(*lp)),
            Stmt::Continue(lp) => Err(FlowError::Continue(*lp)),
            Stmt::Error { details, pos, .. } => Err(FlowError::Err(NebError::syntax(details.clone(), &self.file, Some(*pos)))),
        }
    }

    fn eval(&mut self, expr: &Expr, env: &Env) -> IResult {
        match expr {
            Expr::Int(n,_) => Ok(Value::Int(*n)),
            Expr::Float(n,_) => Ok(Value::Float(*n)),
            Expr::Str(s,_) => Ok(Value::Str(s.clone())),
            Expr::Bool(b,_) => Ok(Value::Bool(*b)),
            Expr::Nulo(_) => Ok(Value::Null),
            Expr::Error { pos, .. } => Err(NebError::syntax("Expressão inválida", &self.file, Some(*pos))),
            Expr::Var(name, pos) => env.get(name).ok_or_else(|| NebError::name_err(format!("Nome '{}' não está definido: declare a variável antes de usar (ex.: declarar {} = ...)", name, name), &self.file, Some(*pos))),
            Expr::Super(pos) => {
                let inst = env.get("esse").or_else(|| env.get("self"));
                match inst {
                    Some(Value::Instance(inst_rc)) => {
                        let parent = inst_rc.borrow().class.parent.clone().ok_or_else(|| NebError::runtime("'super' usado fora de classe com herança", &self.file, Some(*pos)))?;
                        Ok(Value::SuperInst(inst_rc.clone(), parent))
                    }
                    _ => Err(NebError::runtime("'super' só pode ser usado em método de instância", &self.file, Some(*pos)))
                }
            }
            Expr::List(items, _) => {
                let mut out=Vec::new(); for it in items { out.push(self.eval(it, env)?); }
                Ok(Value::List(Rc::new(RefCell::new(out))))
            }
            Expr::Dict(pairs, pos) => {
                let dict = DictVal::new();
                let dict = Rc::new(RefCell::new(dict));
                for (k,v) in pairs {
                    let key = self.eval(k, env)?;
                    let val = self.eval(v, env)?;
                    dict.borrow_mut().set(key, val)
                        .map_err(|m| NebError::runtime(m, &self.file, Some(*pos)))?;
                }
                Ok(Value::Dict(dict))
            }
            Expr::Unary { op, expr, pos } => {
                let v = self.eval(expr, env)?;
                match op {
                    UnOp::Neg => match v { Value::Int(n)=>n.checked_neg().map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", &self.file, Some(*pos))), Value::Float(n)=>Ok(Value::Float(-n)), _=>Err(NebError::runtime("Negação numérica inválida", &self.file, Some(*pos))) },
                    UnOp::Not => Ok(Value::Bool(!v.truthy())),
                }
            }
            Expr::Binary { op, left, right, pos } => {
                if matches!(op, BinOp::And) { let l=self.eval(left,env)?; return if !l.truthy() { Ok(l) } else { self.eval(right,env) }; }
                if matches!(op, BinOp::Or) { let l=self.eval(left,env)?; return if l.truthy() { Ok(l) } else { self.eval(right,env) }; }
                let l=self.eval(left,env)?; let r=self.eval(right,env)?;
                self.binop(*op, l, r, *pos).map_err(|mut e| { if e.file == "<input>" { e.file = self.file.clone(); } e })
            }
            Expr::Assign { name, value, pos } => {
                let v = self.eval(value, env)?;
                env.set(name, v.clone()).map_err(|m| NebError::runtime(m, &self.file, Some(*pos)))?;
                Ok(v)
            }
            Expr::Call { callee, args, pos } => {
                let cal = if let Expr::Member { target, name, pos: mpos } = &**callee {
                    let t = self.eval(target, env)?;
                    let is_map = matches!(name.as_str(), "map" | "mapear");
                    let is_filter = matches!(name.as_str(), "filtrar" | "filter");
                    if let (Value::List(list), true) = (&t, is_map || is_filter) {
                        let list = list.clone();
                        let first = args.get(0).ok_or_else(|| NebError::runtime(format!("'{}' espera uma função como argumento", name), &self.file, Some(*pos)))?;
                        let func_val = self.eval(first, env)?;
                        let items: Vec<Value> = list.borrow().iter().cloned().collect();
                        let mut out = Vec::new();
                        for item in items {
                            let r = self.call_value(func_val.clone(), vec![item.clone()], *pos)?;
                            if is_filter { if r.truthy() { out.push(item); } } else { out.push(r); }
                        }
                        // Forma com ponto MUTA o receptor e o devolve (como
                        // `l.filtrar(f)` comando); a forma estática
                        // (Colecoes.filtrar) segue pura — cai no member_get.
                        *list.borrow_mut() = out;
                        return Ok(Value::List(list));
                    }
                    self.member_get(t, name, *mpos)?
                } else {
                    self.eval(callee, env)?
                };
                let mut argv = Vec::new(); for a in args { argv.push(self.eval(a, env)?); }
                self.call_value(cal, argv, *pos)
            }
            Expr::Member { target, name, pos } => {
                let t = self.eval(target, env)?;
                self.member_get(t, name, *pos)
            }
            Expr::Index { target, index, pos } => {
                let t = self.eval(target, env)?; let idx = self.eval(index, env)?;
                let (ta, tb) = (t.type_name_pt().to_string(), idx.type_name_pt().to_string());
                match (t, idx) {
                    (Value::List(l), Value::Int(i)) => {
                        let list=l.borrow(); let ix = if i<0 { (list.len() as i64 + i) as usize } else { i as usize };
                        list.get(ix).cloned().ok_or_else(|| NebError::runtime(if list.is_empty() { "Índice fora do intervalo: a lista está vazia".to_string() } else { format!("Índice {i} fora do intervalo: a lista tem {} itens (índices válidos de 0 a {})", list.len(), list.len() as i64 - 1) }, &self.file, Some(*pos)))
                    }
                    (Value::Str(s), Value::Int(i)) => {
                        let chars: Vec<char>=s.chars().collect(); let ix = if i<0 { (chars.len() as i64 + i) as usize } else { i as usize };
                        chars.get(ix).map(|c| Value::Str(c.to_string())).ok_or_else(|| NebError::runtime(if chars.is_empty() { "Índice fora do intervalo: o texto está vazio".to_string() } else { format!("Índice {i} fora do intervalo: o texto tem {} caracteres (índices válidos de 0 a {})", chars.len(), chars.len() as i64 - 1) }, &self.file, Some(*pos)))
                    }
                    (Value::Dict(d), key) => {
                        let dict = d.borrow();
                        match dict.get(&key) {
                            Ok(Some(v)) => Ok(v),
                            Ok(None) => Err(NebError::runtime(format!("Chave '{}' não encontrada neste dicionário: confira a grafia da chave", key), &self.file, Some(*pos))),
                            Err(m) => Err(NebError::runtime(m, &self.file, Some(*pos))),
                        }
                    }
                    _ => Err(NebError::runtime(format!("Índice inválido: não dá para indexar {ta} com {tb}. Use lista[inteiro], texto[inteiro] ou dicionário[chave]"), &self.file, Some(*pos)))
                }
            }
            Expr::Lambda { params, defaults, param_types, body, .. } => {
                let mut dv = defaults.clone();
                while dv.len() < params.len() { dv.push(None); }
                let param_is_int: Vec<bool> = params.iter().enumerate().map(|(i, _)| param_types.get(i).and_then(|t| t.as_deref()) == Some("inteiro")).collect();
                Ok(Value::Func(Rc::new(Func {
                    name: "<lambda>".to_string(),
                    params: params.clone(),
                    param_is_int,
                    defaults: dv,
                    body: match &**body { Stmt::Block(stmts)=>stmts.clone(), other=>vec![other.clone()] },
                    closure: env.clone(),
                    variadic_at: variadic_index_of(param_types),
                })))
            }
            Expr::IfExpr { cond, then_b, else_b, .. } => {
                let c=self.eval(cond, env)?; if c.truthy() { self.eval(then_b, env) } else { self.eval(else_b, env) }
            }
        }
    }

    fn binop(&self, op: BinOp, l: Value, r: Value, pos: Pos) -> IResult {
        binop_values(op, l, r, pos, &self.file)
    }
}

impl Interpreter {
    fn call_value(&mut self, cal: Value, argv: Vec<Value>, pos: Pos) -> IResult {
        match cal {
            Value::Func(func) => self.call_func(&func, argv, None, pos),
            Value::Native(f) => f(argv).map_err(|e| e.to_neb_error(&self.file, Some(pos))),
            Value::Class(class) => {
                let inst = Rc::new(RefCell::new(Instance { class: class.clone(), fields: HashMap::new() }));
                // valores padrão dos campos: da classe mais antiga para a mais nova
                let mut chain: Vec<Rc<Class>> = Vec::new();
                let mut cur = Some(class.clone());
                while let Some(c) = cur { cur = c.parent.clone(); chain.push(c); }
                for c in chain.iter().rev() {
                    if let Some(defs) = c.methods.get("__defaults__") {
                        let wrapper = defs.bind(inst.clone());
                        self.call_func(&wrapper, vec![], Some(inst.clone()), pos)?;
                    }
                }
                // construtor
                if let Some(ctor) = find_method(&class, "construtor").or_else(|| find_method(&class, "principal")) {
                    let wrapper = ctor.bind(inst.clone());
                    self.call_func(&wrapper, argv, Some(inst.clone()), pos)?;
                } else if !argv.is_empty() {
                    return Err(NebError::runtime(format!("A classe '{}' não aceita argumentos no construtor", class.name), &self.file, Some(pos)));
                }
                Ok(Value::Instance(inst))
            }
            _ => Err(NebError::runtime("Tentativa de chamar um valor que não é função", &self.file, Some(pos))),
        }
    }

    fn make_func(&mut self, name: &str, params: &[String], defaults: &[Option<Expr>], param_types: &[Option<String>], body: &[Stmt], env: &Env) -> Result<Func, NebError> {
        // Os valores padrão são expressões guardadas e avaliadas a cada chamada
        // (proposta aprovada no Stage 1) — nada é avaliado na definição.
        let mut dv: Vec<Option<Expr>> = defaults.to_vec();
        while dv.len() < params.len() { dv.push(None); }
        let param_is_int: Vec<bool> = params.iter().enumerate().map(|(i, _)| param_types.get(i).and_then(|t| t.as_deref()) == Some("inteiro")).collect();
        Ok(Func { name: name.to_string(), params: params.to_vec(), param_is_int, defaults: dv, body: body.to_vec(), closure: env.clone(), variadic_at: variadic_index_of(param_types) })
    }

    fn call_func(&mut self, func: &Func, mut argv: Vec<Value>, _bound: Option<Rc<RefCell<Instance>>>, pos: Pos) -> IResult {
        let n = func.params.len();
        if let Some(k) = func.variadic_at {
            // Variadic: exige só os parâmetros antes dele (sem padrão);
            // o restante vira a lista do parâmetro variadic.
            let required = (0..k).rposition(|i| func.defaults.get(i).and_then(|d| d.as_ref()).is_none()).map_or(0, |i| i + 1);
            if argv.len() < required {
                return Err(NebError::runtime(format!("Função '{}' esperava {} ou mais argumento(s), recebeu {}", func.name, required, argv.len()), &self.file, Some(pos)));
            }
            let rest: Vec<Value> = argv.drain(k..).collect();
            argv.push(Value::List(Rc::new(RefCell::new(rest))));
        } else {
            let required = func.defaults.iter().rposition(|d| d.is_none()).map_or(0, |i| i + 1);
            if argv.len() > n || argv.len() < required {
                let esperado = if required == n { format!("{}", n) } else { format!("entre {} e {}", required, n) };
                return Err(NebError::runtime(format!("Função '{}' esperava {} argumento(s), recebeu {}", func.name, esperado, argv.len()), &self.file, Some(pos)));
            }
        }
        if self.depth >= MAX_DEPTH {
            return Err(NebError::runtime("Limite de recursão excedido", &self.file, Some(pos)));
        }
        let local = Env::child(&func.closure);
        let given = argv.len();
        let mut it = argv.into_iter();
        for (i, p) in func.params.iter().enumerate() {
            let v = if i < given {
                it.next().unwrap()
            } else if let Some(def) = &func.defaults[i] {
                self.eval(def, &func.closure)?
            } else {
                Value::Null
            };
            if func.param_is_int.get(i) == Some(&true) && !matches!(v, Value::Int(_)) {
                return Err(NebError::runtime(format!("argumento {} de '{}' esperado inteiro", i + 1, func.name), &self.file, Some(pos)));
            }
            local.define(p, v);
        }
        self.depth += 1;
        let r = self.exec_block(&func.body, &local);
        self.depth -= 1;
        match r {
            Ok(()) => Ok(Value::Null),
            Err(FlowError::Return(v)) => Ok(v),
            Err(FlowError::Err(e)) => Err(e),
            Err(FlowError::Break(lp)) => Err(NebError::runtime("'quebrar' fora de laço", &self.file, Some(lp))),
            Err(FlowError::Continue(lp)) => Err(NebError::runtime("'continuar' fora de laço", &self.file, Some(lp))),
        }
    }

    fn exec_import(&mut self, names: &[String], module: &str, alias: Option<&str>, env: &Env, pos: Pos) -> Result<(), NebError> {
        let (path_str, src) = if let Some(src) = self.bundle.get(module) {
            (format!("{}.neb", module), src.clone())
        } else {
            locate_module(&self.file, module)
                .ok_or_else(|| NebError::runtime(format!("Módulo '{}' não encontrado", module), &self.file, Some(pos)))?
        };
        let toks = crate::lexer::Lexer::new(&path_str, &src).tokenize()?;
        let ast = crate::parser::Parser::new_with_file(toks, &path_str).parse()?;
        if self.importing.contains(&path_str) {
            return Err(NebError::runtime(format!("Importação circular do módulo '{}'", module), &self.file, Some(pos)));
        }
        // Importar NÃO executa o módulo: só carrega definições (funções, classes,
        // imports e constantes literais). Código solto (falar(...), etc.) é ignorado.
        let ast: Vec<Stmt> = ast.into_iter().filter(|st| match st {
            Stmt::FuncDef { .. } | Stmt::ClassDef { .. } | Stmt::EnumDecl { .. } | Stmt::Import { .. } => true,
            Stmt::Decl { value, .. } => is_pure(value),
            _ => false,
        }).collect();
        let mod_env = Env::child(&self.globals);
        self.importing.push(path_str.clone());
        let prev_file = std::mem::replace(&mut self.file, path_str);
        let res = self.exec_block(&ast, &mod_env);
        self.file = prev_file;
        self.importing.pop();
        match res {
            Ok(()) => {}
            Err(FlowError::Err(e)) => return Err(e),
            Err(FlowError::Return(_)) => {}
            _ => {}
        }
        let vars = mod_env.0.borrow().vars.clone();
        if let Some(alias) = alias {
            // `importar mod como m`: nomes com '_' ficam privados, fora do módulo
            let exports: HashMap<String, Value> = vars.into_iter()
                .filter(|(k, _)| !k.starts_with('_'))
                .collect();
            env.define(alias, Value::Module(Rc::new(Module { name: module.to_string(), exports })));
        } else if names.is_empty() {
            // importar o módulo inteiro: só nomes públicos entram no ambiente
            for (k, v) in vars { if !k.starts_with('_') { env.define(&k, v); } }
        } else {
            for n in names {
                if n.starts_with('_') {
                    return Err(NebError::runtime(format!("'{}' é privado no módulo '{}'", n, module), &self.file, Some(pos)));
                }
                if let Some(v) = mod_env.get(n) { env.define(n, v); }
                else { return Err(NebError::runtime(format!("'{}' não existe no módulo '{}'", n, module), &self.file, Some(pos))); }
            }
        }
        Ok(())
    }

    fn member_get(&mut self, target: Value, name: &str, pos: Pos) -> IResult {
        member_get_value(target, name, pos, &self.file)
    }
}

pub fn locate_module(current_file: &str, module: &str) -> Option<(String, String)> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(parent) = std::path::Path::new(current_file).parent() {
        dirs.push(parent.to_path_buf());
        if let Some(grand) = parent.parent() { dirs.push(grand.to_path_buf()); }
    }
    dirs.push(std::path::PathBuf::from("."));
    if let Ok(val) = std::env::var("NEB_STDLIB") {
        for d in std::env::split_paths(&val) { dirs.push(d); }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() { dirs.push(dir.join("stdlib")); }
    }
    // Subpastas de organizacao do nebforge (compilador/nativo/ferramentas)
    // tambem sao procuradas em cada base (espelhado em nebforge/loader.neb).
    let mut expandidos: Vec<std::path::PathBuf> = Vec::new();
    for base in &dirs {
        expandidos.push(base.clone());
        for sub in ["compilador", "nativo", "ferramentas"] {
            expandidos.push(base.join(sub));
        }
    }
    for base in &expandidos {
        for ext in ["neb", "modneb"] {
            let cand = base.join(format!("{}.{}", module, ext));
            if cand.exists() {
                let src = std::fs::read_to_string(&cand).ok()?;
                return Some((cand.to_string_lossy().to_string(), src));
            }
        }
    }
    None
}
