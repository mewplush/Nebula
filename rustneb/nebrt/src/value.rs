use std::fmt;
use std::rc::Rc;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use crate::ast::{Expr, Stmt};
use crate::error::{NebError, Pos};

/// Erro devolvido por funções nativas: simples (`Msg`, vira o erro de
/// runtime genérico de sempre) ou nomeado (`Typed`, o campo `tipo` do
/// dict do `capturar` recebe o nome — ex.: "Erro de Arquivo").
#[derive(Debug, Clone)]
pub enum NativeError {
    Msg(String),
    Typed { name: String, details: String },
}

impl NativeError {
    pub fn msg(e: impl Into<String>) -> Self { NativeError::Msg(e.into()) }
    pub fn typed(name: &str, details: impl Into<String>) -> Self {
        NativeError::Typed { name: name.to_string(), details: details.into() }
    }
    /// (nome, detalhes) para a ABI/FFI.
    pub fn parts(&self) -> (String, String) {
        match self {
            NativeError::Msg(m) => ("Erro em Tempo de Execução".to_string(), m.clone()),
            NativeError::Typed { name, details } => (name.clone(), details.clone()),
        }
    }
    pub fn to_neb_error(&self, file: &str, pos: Option<Pos>) -> NebError {
        match self {
            NativeError::Msg(m) => NebError::runtime(m.clone(), file, pos),
            NativeError::Typed { name, details } => NebError::new(name, details.clone(), file, pos),
        }
    }
}

impl From<String> for NativeError {
    fn from(s: String) -> Self { NativeError::Msg(s) }
}

pub type NativeResult = Result<Value, NativeError>;

/// Método de um objeto opaco nativo (ver `NativeObject`).
pub struct NativeMethod {
    pub name: &'static str,
    pub min_args: usize,
    pub max_args: usize,
    pub f: Rc<dyn Fn(&NativeObject, Vec<Value>) -> NativeResult>,
}

/// Objeto opaco criado por código nativo (ex.: janela do Stage 11.2):
/// métodos despachados por `member_get_value`, estado em `inner`
/// (single-thread, como todo o runtime `Rc`), limpeza no drop via
/// `on_drop` quando o último `Rc` morre.
pub struct NativeObject {
    pub type_name: String,
    pub inner: Rc<RefCell<dyn std::any::Any>>,
    pub methods: Rc<Vec<NativeMethod>>,
    pub on_drop: Option<Rc<dyn Fn(&mut (dyn std::any::Any + 'static))>>,
}

impl NativeObject {
    pub fn new(type_name: &str, inner: impl std::any::Any + 'static, methods: Vec<NativeMethod>) -> Rc<NativeObject> {
        Rc::new(NativeObject {
            type_name: type_name.to_string(),
            inner: Rc::new(RefCell::new(inner)),
            methods: Rc::new(methods),
            on_drop: None,
        })
    }

    pub fn with_drop(mut this: Rc<NativeObject>, on_drop: Rc<dyn Fn(&mut (dyn std::any::Any + 'static))>) -> Rc<NativeObject> {
        Rc::get_mut(&mut this).expect("NativeObject recém-criado").on_drop = Some(on_drop);
        this
    }
}

impl Drop for NativeObject {
    fn drop(&mut self) {
        if let Some(f) = &self.on_drop {
            if let Ok(mut g) = self.inner.try_borrow_mut() {
                f(&mut *g);
            }
        }
    }
}

#[derive(Clone)]
pub enum Value {
    Null,
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    List(Rc<RefCell<Vec<Value>>>),
    Dict(Rc<RefCell<DictVal>>),
    Func(Rc<Func>),
    Native(Rc<dyn Fn(Vec<Value>) -> NativeResult>),
    Instance(Rc<RefCell<Instance>>),
    Class(Rc<Class>),
    SuperInst(Rc<RefCell<Instance>>, Rc<Class>), // (instance, parent_class)
    Module(Rc<Module>),
    IRClosure(Rc<IRClosure>),
    NativeClosure(Rc<NativeClosure>),
    NativeObject(Rc<NativeObject>),
}

/// Fecha-livro de código nativo (Stage 5): guarda as células capturadas como
/// ponteiros para `TValue` na heap (alocadas pela ABI e nunca liberadas
/// enquanto o fechamento estiver vivo).
pub struct NativeClosure {
    pub name: String,
    pub func: usize,
    pub captures: Vec<*mut crate::ffi::TValue>,
    pub default_closures: Vec<Option<Value>>,
    pub bound: Option<Value>,
    pub globals: Rc<RefCell<Globals>>,
}

/// Globais de um módulo na IR: variáveis + conjunto de constantes.
pub struct Globals {
    pub vars: HashMap<String, Value>,
    pub consts: HashSet<String>,
}

impl Globals {
    pub fn new() -> Self { Self { vars: HashMap::new(), consts: HashSet::new() } }
}

/// Fecha-livro (closure) da IR: módulo/função + células capturadas (compartilhadas).
pub struct IRClosure {
    pub name: String,
    pub module: usize,
    pub func: usize,
    pub captures: Vec<Rc<RefCell<Value>>>,
    pub default_closures: Vec<Option<Rc<IRClosure>>>,
    /// Instância ligada (`esse`) quando é método acessado via instância/super.
    pub bound: Option<Value>,
    pub globals: Rc<RefCell<Globals>>,
}

/// Referência a um método compilado para IR, guardada na classe.
#[derive(Clone)]
pub struct IRMethodRef {
    pub module: usize,
    pub func: usize,
    pub captures: Vec<Rc<RefCell<Value>>>,
    pub default_closures: Vec<Option<Rc<IRClosure>>>,
    pub globals: Rc<RefCell<Globals>>,
}

/// Um módulo importado com `importar mod como m`: só expõe nomes públicos.
#[derive(Clone)]
pub struct Module {
    pub name: String,
    pub exports: HashMap<String, Value>,
}

/// Chave canônica de dicionário (hashable). Números são canonicalizados:
/// `1` e `1.0` são a mesma chave; `-0.0` vira `0`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DictKey {
    Null,
    Bool(bool),
    Int(i64),
    Float(u64),
    Str(String),
}

pub fn value_to_key(v: &Value) -> Result<DictKey, String> {
    match v {
        Value::Null => Ok(DictKey::Null),
        Value::Bool(b) => Ok(DictKey::Bool(*b)),
        Value::Int(n) => Ok(DictKey::Int(*n)),
        Value::Float(f) => {
            if f.is_nan() { Ok(DictKey::Float(u64::MAX)) }
            else if f.fract() == 0.0 && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 { Ok(DictKey::Int(*f as i64)) }
            else { Ok(DictKey::Float(f.to_bits())) }
        }
        Value::Str(s) => Ok(DictKey::Str(s.clone())),
        other => Err(format!("Tipo '{}' não pode ser chave de dicionário", other.type_name_pt())),
    }
}

/// Dicionário com ordem de inserção preservada (mapa hash sobre Vec ordenada).
#[derive(Clone, Default)]
pub struct DictVal {
    entries: Vec<(Value, Value)>,
    index: HashMap<DictKey, usize>,
}

impl DictVal {
    pub fn new() -> Self { Self::default() }

    pub fn len(&self) -> usize { self.entries.len() }
    pub fn is_empty(&self) -> bool { self.entries.is_empty() }

    /// Insere ou atualiza no lugar (a posição original é mantida).
    pub fn set(&mut self, key: Value, val: Value) -> Result<(), String> {
        let ck = value_to_key(&key)?;
        if let Some(&i) = self.index.get(&ck) {
            self.entries[i].1 = val;
        } else {
            self.index.insert(ck, self.entries.len());
            self.entries.push((key, val));
        }
        Ok(())
    }

    pub fn get(&self, key: &Value) -> Result<Option<Value>, String> {
        let ck = value_to_key(key)?;
        Ok(self.index.get(&ck).map(|&i| self.entries[i].1.clone()))
    }

    pub fn contains(&self, key: &Value) -> Result<bool, String> {
        Ok(value_to_key(key).map(|ck| self.index.contains_key(&ck))?)
    }

    /// Remove a chave, se existir. Retorna true se removeu.
    pub fn delete(&mut self, key: &Value) -> Result<bool, String> {
        let ck = value_to_key(key)?;
        let Some(i) = self.index.remove(&ck) else { return Ok(false) };
        self.entries.remove(i);
        self.rebuild_index();
        Ok(true)
    }

    fn rebuild_index(&mut self) {
        self.index.clear();
        for (i, (k, _)) in self.entries.iter().enumerate() {
            if let Ok(ck) = value_to_key(k) { self.index.insert(ck, i); }
        }
    }

    pub fn clear(&mut self) { self.entries.clear(); self.index.clear(); }

    pub fn keys(&self) -> Vec<Value> { self.entries.iter().map(|(k, _)| k.clone()).collect() }
    pub fn values(&self) -> Vec<Value> { self.entries.iter().map(|(_, v)| v.clone()).collect() }
    pub fn iter(&self) -> impl Iterator<Item = &(Value, Value)> { self.entries.iter() }
}

#[derive(Clone)]
pub struct Func {
    pub name: String,
    pub params: Vec<String>,
    pub param_is_int: Vec<bool>,
    /// Expressões de valor padrão, avaliadas a cada chamada (na env. de definição).
    pub defaults: Vec<Option<Expr>>,
    pub body: Vec<Stmt>,
    pub closure: Env,
    /// Índice do parâmetro variadic (`...nome`, último): recebe lista com
    /// os argumentos restantes. Marcado pelo prefixo `...` no tipo anotado.
    pub variadic_at: Option<usize>,
}

/// Índice do parâmetro variadic num slice de tipos anotados (prefixo `...`).
pub fn variadic_index_of(types: &[Option<String>]) -> Option<usize> {
    types.iter().position(|t| t.as_deref().map_or(false, |s| s.starts_with("...")))
}

impl Func {
    pub fn simple(name: &str, params: Vec<String>, body: Vec<Stmt>, closure: Env) -> Self {
        let defaults = vec![None; params.len()];
        let n = params.len();
        Func { name: name.to_string(), params, param_is_int: vec![false; n], defaults, body, closure, variadic_at: None }
    }
    /// Versão da função ligada a uma instância: define `esse` e remove um eventual parâmetro `esse` explícito.
    pub fn bind(&self, inst: Rc<RefCell<Instance>>) -> Func {
        let bound_env = Env::child(&self.closure);
        bound_env.define("esse", Value::Instance(inst));
        let skip = if self.params.first().map(|s| s.as_str()) == Some("esse") { 1 } else { 0 };
        Func {
            name: self.name.clone(),
            params: self.params[skip..].to_vec(),
            param_is_int: self.param_is_int.get(skip..).map(|s| s.to_vec()).unwrap_or_default(),
            defaults: self.defaults[skip..].to_vec(),
            body: self.body.clone(),
            closure: bound_env,
            variadic_at: self.variadic_at.map(|k| k.saturating_sub(skip)),
        }
    }
}

#[derive(Clone)]
pub struct Class {
    pub name: String,
    pub parent: Option<Rc<Class>>,
    pub methods: HashMap<String, Rc<Func>>,
    /// Métodos compilados pelo backend IR (vazio nas classes do interpretador de referência).
    pub ir_methods: HashMap<String, IRMethodRef>,
    /// Métodos compilados pelo backend nativo (Stage 5).
    pub native_methods: HashMap<String, Rc<NativeClosure>>,
}

#[derive(Clone)]
pub struct Instance {
    pub class: Rc<Class>,
    pub fields: HashMap<String, Value>,
}

#[derive(Clone, Default)]
pub struct Env(pub Rc<RefCell<EnvInner>>);

#[derive(Default)]
pub struct EnvInner {
    pub vars: HashMap<String, Value>,
    pub consts: HashSet<String>,
    pub parent: Option<Env>,
}

impl Env {
    pub fn new() -> Self { Self(Rc::new(RefCell::new(EnvInner::default()))) }
    pub fn child(parent: &Env) -> Self {
        Self(Rc::new(RefCell::new(EnvInner { vars: HashMap::new(), consts: HashSet::new(), parent: Some(parent.clone()) })))
    }
    pub fn get(&self, name: &str) -> Option<Value> {
        let inner = self.0.borrow();
        if let Some(v) = inner.vars.get(name) { return Some(v.clone()); }
        if let Some(p) = &inner.parent { return p.get(name); }
        None
    }
    /// Atribui a uma variável existente (subindo pelos escopos) ou cria uma local.
    /// Falha se o nome for uma constante.
    pub fn set(&self, name: &str, val: Value) -> Result<(), String> {
        if self.set_existing(name, val.clone())? { return Ok(()); }
        self.0.borrow_mut().vars.insert(name.to_string(), val);
        Ok(())
    }
    pub fn define(&self, name: &str, val: Value) {
        let mut inner = self.0.borrow_mut();
        inner.consts.remove(name);
        inner.vars.insert(name.to_string(), val);
    }
    pub fn define_const(&self, name: &str, val: Value) {
        let mut inner = self.0.borrow_mut();
        inner.vars.insert(name.to_string(), val);
        inner.consts.insert(name.to_string());
    }
    fn set_existing(&self, name: &str, val: Value) -> Result<bool, String> {
        let mut inner = self.0.borrow_mut();
        if inner.vars.contains_key(name) {
            if inner.consts.contains(name) {
                return Err(format!("Não é possível reatribuir a constante '{}'", name));
            }
            inner.vars.insert(name.to_string(), val);
            return Ok(true);
        }
        if let Some(p) = inner.parent.clone() { drop(inner); return p.set_existing(name, val); }
        Ok(false)
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}", self) }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => write!(f, "nulo"),
            Value::Int(n) => write!(f, "{}", n),
            Value::Float(n) => write!(f, "{}", n),
            Value::Bool(b) => write!(f, "{}", if *b { "verdadeiro" } else { "falso" }),
            Value::Str(s) => write!(f, "{}", s),
            Value::List(items) => {
                let items = items.borrow();
                let parts: Vec<String> = items.iter().map(|v| match v { Value::Str(s)=>format!("\"{}\"", s), other=>format!("{}", other)}).collect();
                write!(f, "[{}]", parts.join(", "))
            }
            Value::Dict(items) => {
                let items = items.borrow();
                let parts: Vec<String> = items.iter().map(|(k,v)| format!("{}: {}", k, v)).collect();
                write!(f, "{{{}}}", parts.join(", "))
            }
            Value::Module(m) => write!(f, "<modulo {}>", m.name),
            Value::IRClosure(c) => write!(f, "<função {}>", c.name),
            Value::NativeClosure(c) => write!(f, "<função {}>", c.name),
            Value::Func(fun) => write!(f, "<função {}>", fun.name),
            Value::Native(_) => write!(f, "<função nativa>"),
            Value::Instance(inst) => write!(f, "<instância de {}>", inst.borrow().class.name),
            Value::Class(c) => write!(f, "<classe {}>", c.name),
            Value::SuperInst(_, c) => write!(f, "<super de {}>", c.name),
            Value::NativeObject(o) => write!(f, "<{}>", o.type_name),
        }
    }
}

impl Value {
    /// Nome do tipo em português (o mesmo que a função `tipo` devolve).
    pub fn type_name_pt(&self) -> &str {
        match self {
            Value::Null => "nulo",
            Value::Int(_) | Value::Float(_) => "número",
            Value::Bool(_) => "booleano",
            Value::Str(_) => "string",
            Value::List(_) => "lista",
            Value::Dict(_) => "dicionário",
            Value::Func(_) | Value::Native(_) | Value::IRClosure(_) | Value::NativeClosure(_) => "função",
            Value::Class(_) => "classe",
            Value::Module(_) => "módulo",
            Value::SuperInst(_, _) => "super",
            Value::NativeObject(o) => &o.type_name,
            Value::Instance(_) => "instância",
        }
    }

    pub fn truthy(&self) -> bool {
        match self { Value::Null=>false, Value::Bool(b)=>*b, Value::Int(n)=>*n!=0, Value::Float(n)=>*n!=0.0, Value::Str(s)=>!s.is_empty(), Value::List(l)=>!l.borrow().is_empty(), Value::Dict(d)=>!d.borrow().is_empty(), _=>true }
    }
}
