use std::rc::Rc;
use std::cell::RefCell;
use std::collections::HashMap;
use crate::ast::*;
use crate::error::{NebError, Pos};
use crate::value::*;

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

pub(crate) fn install_builtins_into(g: &Env) {
        g.define("falar", Value::Native(Rc::new(|args| {
            let out: Vec<String> = args.iter().map(|v| format!("{}", v)).collect();
            println!("{}", out.join(" "));
            Ok(Value::Null)
        })));
        g.define("tipo", Value::Native(Rc::new(|args| {
            let t = match args.get(0).unwrap_or(&Value::Null) {
                Value::Null=>"nulo", Value::Int(_)|Value::Float(_)=>"número", Value::Bool(_)=>"booleano",
                Value::Str(_)=>"string", Value::List(_)=>"lista", Value::Dict(_)=>"dicionário",
                Value::Func(_)|Value::Native(_)|Value::IRClosure(_)=>"função",
                Value::Class(_)=>"classe", Value::SuperInst(_,_)=>"super", Value::Module(_)=>"módulo",
                Value::Instance(inst)=>{ return Ok(Value::Str(inst.borrow().class.name.clone())); }
            };
            Ok(Value::Str(t.to_string()))
        })));
        g.define("tamanho", Value::Native(Rc::new(|args| {
            match args.get(0) {
                Some(Value::Str(s)) => Ok(Value::Int(s.chars().count() as i64)),
                Some(Value::List(l)) => Ok(Value::Int(l.borrow().len() as i64)),
                Some(Value::Dict(d)) => Ok(Value::Int(d.borrow().len() as i64)),
                _ => Err("tamanho() espera string, lista ou dicionário".to_string())
            }
        })));
        g.define("len", Value::Native(Rc::new(|args| {
            match args.get(0) {
                Some(Value::Str(s)) => Ok(Value::Int(s.chars().count() as i64)),
                Some(Value::List(l)) => Ok(Value::Int(l.borrow().len() as i64)),
                Some(Value::Dict(d)) => Ok(Value::Int(d.borrow().len() as i64)),
                _ => Err("len() espera string, lista ou dicionário".to_string())
            }
        })));
        g.define("inteiro", Value::Native(Rc::new(|args| {
            match args.get(0) {
                Some(Value::Int(n))=>Ok(Value::Int(*n)),
                Some(Value::Float(n))=>Ok(Value::Int(*n as i64)),
                Some(Value::Str(s))=> s.trim().parse::<i64>().map(Value::Int).map_err(|_| format!("não é possível converter '{}' para inteiro", s)),
                Some(Value::Bool(b))=>Ok(Value::Int(if *b {1} else {0})),
                _=>Err("inteiro() argumento inválido".to_string())
            }
        })));
        g.define("texto", Value::Native(Rc::new(|args| { Ok(Value::Str(format!("{}", args.get(0).unwrap_or(&Value::Null)))) })));
        g.define("str", Value::Native(Rc::new(|args| { Ok(Value::Str(format!("{}", args.get(0).unwrap_or(&Value::Null)))) })));
        g.define("mostrar", Value::Native(Rc::new(|args| {
            let out: Vec<String> = args.iter().map(|v| format!("{}", v)).collect();
            println!("{}", out.join(" "));
            Ok(Value::Null)
        })));
        g.define("entrada", Value::Native(Rc::new(|_args| {
            use std::io::Write;
            std::io::stdout().flush().ok();
            let mut s = String::new();
            std::io::stdin().read_line(&mut s).map_err(|e| e.to_string())?;
            if s.ends_with('\n') { s.pop(); if s.ends_with('\r') { s.pop(); } }
            Ok(Value::Str(s))
        })));
        g.define("faixa", Value::Native(Rc::new(|args| {
            let (start,end,step) = match args.len() {
                1 => (0i64, as_int(args.get(0))?, 1i64),
                2 => (as_int(args.get(0))?, as_int(args.get(1))?, 1i64),
                _ => (as_int(args.get(0))?, as_int(args.get(1))?, as_int(args.get(2))?),
            };
            let mut v=Vec::new(); let mut cur=start;
            if step == 0 { return Err("faixa() passo não pode ser 0".to_string()); }
            if step > 0 { while cur < end { v.push(Value::Int(cur)); cur+=step; } }
            else { while cur > end { v.push(Value::Int(cur)); cur+=step; } }
            Ok(Value::List(Rc::new(RefCell::new(v))))
        })));
        install_stdlib_into(g);
    }

pub(crate) fn install_stdlib_into(g: &Env) {
        let def = |name: &str, f: Rc<dyn Fn(Vec<Value>) -> Result<Value, String>>| g.define(name, Value::Native(f));

        // ---- arquivos ----
        def("ler_arquivo", Rc::new(|args| {
            let path = a_str(&args, 0)?;
            std::fs::read_to_string(&path).map(Value::Str).map_err(|e| format!("não consegui ler '{}': {}", path, e))
        }));
        def("escrever_arquivo", Rc::new(|args| {
            let path = a_str(&args, 0)?;
            let texto = a_str(&args, 1)?;
            std::fs::write(&path, &texto).map(|_| Value::Null).map_err(|e| format!("não consegui escrever '{}': {}", path, e))
        }));
        def("arquivo_existe", Rc::new(|args| Ok(Value::Bool(std::path::Path::new(&a_str(&args, 0)?).exists()))));
        def("listar_diretorio", Rc::new(|args| {
            let path = a_str(&args, 0)?;
            let rd = std::fs::read_dir(&path).map_err(|e| format!("não consegui listar '{}': {}", path, e))?;
            let mut names: Vec<String> = Vec::new();
            for ent in rd { let ent = ent.map_err(|e| e.to_string())?; names.push(ent.file_name().to_string_lossy().to_string()); }
            names.sort();
            Ok(Value::List(Rc::new(RefCell::new(names.into_iter().map(Value::Str).collect()))))
        }));

        // ---- processo ----
        def("argumentos", Rc::new(|_| {
            Ok(Value::List(Rc::new(RefCell::new(std::env::args().skip(1).map(Value::Str).collect()))))
        }));
        def("variavel_ambiente", Rc::new(|args| {
            match std::env::var(a_str(&args, 0)?) { Ok(v) => Ok(Value::Str(v)), Err(_) => Ok(Value::Null) }
        }));
        def("diretorio_atual", Rc::new(|_| {
            std::env::current_dir().map(|p| Value::Str(p.to_string_lossy().to_string()))
                .map_err(|e| format!("não consegui obter o diretório atual: {}", e))
        }));
        def("sair", Rc::new(|args| {
            let code = if args.is_empty() { 0 } else { a_int(&args, 0)? as i32 };
            std::process::exit(code);
        }));

        // ---- strings ----
        def("dividir", Rc::new(|args| {
            let text = a_str(&args, 0)?; let sep = a_str(&args, 1)?;
            let parts: Vec<Value> = if sep.is_empty() { text.chars().map(|c| Value::Str(c.to_string())).collect() }
                else { text.split(&sep).map(|p| Value::Str(p.to_string())).collect() };
            Ok(Value::List(Rc::new(RefCell::new(parts))))
        }));
        def("juntar", Rc::new(|args| {
            let list = a_list(&args, 0)?; let sep = a_str(&args, 1)?;
            let parts: Vec<String> = list.borrow().iter().map(val_to_string).collect();
            Ok(Value::Str(parts.join(&sep)))
        }));
        def("limpar", Rc::new(|args| Ok(Value::Str(a_str(&args, 0)?.trim().to_string()))));
        def("substituir", Rc::new(|args| Ok(Value::Str(a_str(&args, 0)?.replace(&a_str(&args, 1)?, &a_str(&args, 2)?)))));
        def("começa_com", Rc::new(|args| Ok(Value::Bool(a_str(&args, 0)?.starts_with(&a_str(&args, 1)?)))));
        def("termina_com", Rc::new(|args| Ok(Value::Bool(a_str(&args, 0)?.ends_with(&a_str(&args, 1)?)))));
        def("encontrar", Rc::new(|args| {
            let text = a_str(&args, 0)?; let sub = a_str(&args, 1)?;
            if sub.is_empty() { return Ok(Value::Int(0)); }
            match text.find(&sub) {
                Some(i) => Ok(Value::Int(text[..i].chars().count() as i64)),
                None => Ok(Value::Int(-1)),
            }
        }));
        def("subtexto", Rc::new(|args| {
            let text = a_str(&args, 0)?;
            let chars: Vec<char> = text.chars().collect();
            let (s, e) = slice_range(chars.len(), a_int(&args, 1)?, args.get(2).map(|_| a_int(&args, 2)).transpose()?);
            Ok(Value::Str(chars[s..e].iter().collect()))
        }));
        def("codigo_char", Rc::new(|args| {
            let s = a_str(&args, 0)?;
            s.chars().next().map(|c| Value::Int(c as i64)).ok_or_else(|| "codigo_char() espera um caractere".to_string())
        }));
        def("caractere", Rc::new(|args| {
            let n = a_int(&args, 0)?;
            u32::try_from(n).ok().and_then(char::from_u32).map(|c| Value::Str(c.to_string()))
                .ok_or_else(|| format!("código de caractere inválido: {}", n))
        }));
        def("maiusculo", Rc::new(|args| Ok(Value::Str(a_str(&args, 0)?.to_uppercase()))));
        def("minusculo", Rc::new(|args| Ok(Value::Str(a_str(&args, 0)?.to_lowercase()))));
        def("formatar", Rc::new(|args| {
            let fmt = a_str(&args, 0)?;
            Ok(Value::Str(format_neb(&fmt, &args[1.min(args.len())..])))
        }));

        // ---- números ----
        def("numero", Rc::new(|args| {
            match args.get(0) {
                Some(Value::Int(n)) => Ok(Value::Int(*n)),
                Some(Value::Float(n)) => Ok(Value::Float(*n)),
                Some(Value::Str(s)) => {
                    let t = s.trim();
                    if let Ok(n) = t.parse::<i64>() { return Ok(Value::Int(n)); }
                    t.parse::<f64>().map(Value::Float).map_err(|_| format!("não é possível converter '{}' para número", s))
                }
                _ => Err("número() argumento inválido".to_string()),
            }
        }));
        def("real", Rc::new(|args| {
            match args.get(0) {
                Some(Value::Str(s)) => s.trim().parse::<f64>().map(Value::Float).map_err(|_| format!("não é possível converter '{}' para número real", s)),
                _ => a_float(&args, 0).map(Value::Float),
            }
        }));
        def("piso", Rc::new(|args| Ok(Value::Int(a_float(&args, 0)?.floor() as i64))));
        def("teto", Rc::new(|args| Ok(Value::Int(a_float(&args, 0)?.ceil() as i64))));
        def("arredondar", Rc::new(|args| Ok(Value::Int(a_float(&args, 0)?.round() as i64))));
        def("absoluto", Rc::new(|args| match args.get(0) {
            Some(Value::Int(n)) => n.checked_abs().map(Value::Int).ok_or_else(|| "Estouro de inteiro".to_string()),
            Some(Value::Float(n)) => Ok(Value::Float(n.abs())),
            _ => Err("absoluto() espera um número".to_string()),
        }));
        def("raiz_quadrada", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.sqrt()))));
        def("bit_e", Rc::new(|args| Ok(Value::Int(a_int(&args, 0)? & a_int(&args, 1)?))));
        def("bit_ou", Rc::new(|args| Ok(Value::Int(a_int(&args, 0)? | a_int(&args, 1)?))));
        def("bit_ou_exclusivo", Rc::new(|args| Ok(Value::Int(a_int(&args, 0)? ^ a_int(&args, 1)?))));
        def("deslocar_esquerda", Rc::new(|args| Ok(Value::Int(a_int(&args, 0)?.wrapping_shl(a_int(&args, 1)? as u32)))));
        def("deslocar_direita", Rc::new(|args| Ok(Value::Int(a_int(&args, 0)?.wrapping_shr(a_int(&args, 1)? as u32)))));

        // ---- listas ----
        def("ordenar", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let items = list.borrow().clone();
            let sorted = sort_values(&items)?;
            Ok(Value::List(Rc::new(RefCell::new(sorted))))
        }));
        def("fatiar", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let items = list.borrow();
            let (s, e) = slice_range(items.len(), a_int(&args, 1)?, args.get(2).map(|_| a_int(&args, 2)).transpose()?);
            Ok(Value::List(Rc::new(RefCell::new(items[s..e].to_vec()))))
        }));
        def("estourar", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let mut items = list.borrow_mut();
            if items.is_empty() { return Err("estourar() de lista vazia".to_string()); }
            let idx = if args.len() < 2 { items.len() - 1 } else {
                let i = a_int(&args, 1)?; let n = items.len() as i64;
                let ix = if i < 0 { i + n } else { i };
                if ix < 0 || ix >= n { return Err("Índice fora do intervalo".to_string()); }
                ix as usize
            };
            Ok(items.remove(idx))
        }));
        def("inserir", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let idx = a_int(&args, 1)?;
            let val = args.get(2).cloned().unwrap_or(Value::Null);
            let mut items = list.borrow_mut(); let n = items.len() as i64;
            let ix = (if idx < 0 { idx + n } else { idx }).clamp(0, n) as usize;
            items.insert(ix, val);
            Ok(Value::Null)
        }));
        def("remover", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let val = args.get(1).cloned().unwrap_or(Value::Null);
            let mut items = list.borrow_mut();
            if let Some(i) = items.iter().position(|x| eq_val(x, &val)) { items.remove(i); Ok(Value::Bool(true)) } else { Ok(Value::Bool(false)) }
        }));
        def("inverter", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let mut items = list.borrow().clone(); items.reverse();
            Ok(Value::List(Rc::new(RefCell::new(items))))
        }));
        def("contem", Rc::new(|args| {
            let list = a_list(&args, 0)?;
            let val = args.get(1).cloned().unwrap_or(Value::Null);
            let found = list.borrow().iter().any(|x| eq_val(x, &val));
            Ok(Value::Bool(found))
        }));

        // ---- dicionários ----
        def("chaves", Rc::new(|args| match args.get(0) {
            Some(Value::Dict(d)) => Ok(Value::List(Rc::new(RefCell::new(d.borrow().keys())))),
            _ => Err("chaves() espera um dicionário".to_string()),
        }));
        def("valores", Rc::new(|args| match args.get(0) {
            Some(Value::Dict(d)) => Ok(Value::List(Rc::new(RefCell::new(d.borrow().values())))),
            _ => Err("valores() espera um dicionário".to_string()),
        }));
        def("apagar", Rc::new(|args| match args.get(0) {
            Some(Value::Dict(d)) => Ok(Value::Bool(d.borrow_mut().delete(&args.get(1).cloned().unwrap_or(Value::Null))?)),
            _ => Err("apagar() espera um dicionário".to_string()),
        }));

        // aliases em inglês / nomes alternativos
        g.define("ambiente", g.get("variavel_ambiente").unwrap());
        g.define("comeca_com", g.get("começa_com").unwrap());
        g.define("ord", g.get("codigo_char").unwrap());
        g.define("chr", g.get("caractere").unwrap());
        g.define("raiz", g.get("raiz_quadrada").unwrap());
        g.define("pop", g.get("estourar").unwrap());
        g.define("picotar", g.get("dividir").unwrap());
    }

impl Interpreter {
    pub fn run(&mut self, stmts: &[Stmt]) -> IResult {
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
                match (t, idx) {
                    (Value::List(list), Value::Int(i)) => {
                        let mut l = list.borrow_mut();
                        let ix = if i<0 { (l.len() as i64 + i) as usize } else { i as usize };
                        if ix >= l.len() { return Err(FlowError::Err(NebError::runtime("Índice fora do intervalo", &self.file, Some(*pos)))); }
                        l[ix] = v; Ok(())
                    }
                    (Value::Dict(dict), key) => {
                        dict.borrow_mut().set(key, v)
                            .map_err(|m| FlowError::Err(NebError::runtime(m, &self.file, Some(*pos))))?;
                        Ok(())
                    }
                    _ => Err(FlowError::Err(NebError::runtime("Atribuição por índice inválida", &self.file, Some(*pos))))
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
            Stmt::FuncDef { name, params, defaults, body, .. } => {
                let f = self.make_func(name, params, defaults, body, env)?;
                env.define(name, Value::Func(Rc::new(f)));
                Ok(())
            }
            Stmt::Return(expr, _) => {
                let v = match expr { Some(e)=>self.eval(e, env)?, None=>Value::Null };
                Err(FlowError::Return(v))
            }
            Stmt::Block(stmts) => self.exec_block(stmts, &Env::child(env)),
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
                        Stmt::FuncDef { name: mn, params, defaults: pdefs, body, .. } => {
                            let f = self.make_func(mn, params, pdefs, body, env)?;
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
                let class = Rc::new(Class { name: name.clone(), parent: parent_class, methods: m, ir_methods: HashMap::new() });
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
                    let class2 = Rc::new(Class { name: name.clone(), parent: class.parent.clone(), methods: methods2, ir_methods: HashMap::new() });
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
        }
    }

    fn eval(&mut self, expr: &Expr, env: &Env) -> IResult {
        match expr {
            Expr::Int(n,_) => Ok(Value::Int(*n)),
            Expr::Float(n,_) => Ok(Value::Float(*n)),
            Expr::Str(s,_) => Ok(Value::Str(s.clone())),
            Expr::Bool(b,_) => Ok(Value::Bool(*b)),
            Expr::Nulo(_) => Ok(Value::Null),
            Expr::Var(name, pos) => env.get(name).ok_or_else(|| NebError::name_err(format!("Nome '{}' não está definido", name), &self.file, Some(*pos))),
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
                        return Ok(Value::List(Rc::new(RefCell::new(out))));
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
                match (t, idx) {
                    (Value::List(l), Value::Int(i)) => {
                        let list=l.borrow(); let ix = if i<0 { (list.len() as i64 + i) as usize } else { i as usize };
                        list.get(ix).cloned().ok_or_else(|| NebError::runtime("Índice fora do intervalo", &self.file, Some(*pos)))
                    }
                    (Value::Str(s), Value::Int(i)) => {
                        let chars: Vec<char>=s.chars().collect(); let ix = if i<0 { (chars.len() as i64 + i) as usize } else { i as usize };
                        chars.get(ix).map(|c| Value::Str(c.to_string())).ok_or_else(|| NebError::runtime("Índice fora do intervalo", &self.file, Some(*pos)))
                    }
                    (Value::Dict(d), key) => {
                        let dict = d.borrow();
                        match dict.get(&key) {
                            Ok(Some(v)) => Ok(v),
                            Ok(None) => Err(NebError::runtime(format!("Chave '{}' não encontrada", key), &self.file, Some(*pos))),
                            Err(m) => Err(NebError::runtime(m, &self.file, Some(*pos))),
                        }
                    }
                    _ => Err(NebError::runtime("Índice inválido", &self.file, Some(*pos)))
                }
            }
            Expr::Lambda { params, defaults, body, .. } => {
                let mut dv = defaults.clone();
                while dv.len() < params.len() { dv.push(None); }
                Ok(Value::Func(Rc::new(Func {
                    name: "<lambda>".to_string(),
                    params: params.clone(),
                    defaults: dv,
                    body: match &**body { Stmt::Block(stmts)=>stmts.clone(), other=>vec![other.clone()] },
                    closure: env.clone(),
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

pub(crate) fn binop_values(op: BinOp, l: Value, r: Value, pos: Pos, file: &str) -> IResult {
        match op {
            BinOp::Add => match (l,r) {
                (Value::Int(a),Value::Int(b))=>a.checked_add(b).map(Value::Int).ok_or_else(|| NebError::runtime("Estouro de inteiro", file, Some(pos))),
                (Value::Float(a),Value::Float(b))=>Ok(Value::Float(a+b)),
                (Value::Int(a),Value::Float(b))=>Ok(Value::Float(a as f64 + b)),
                (Value::Float(a),Value::Int(b))=>Ok(Value::Float(a + b as f64)),
                (Value::Str(a),Value::Str(b))=>Ok(Value::Str(a+&b)),
                (Value::Str(a),b)=>Ok(Value::Str(format!("{}{}",a,b))),
                (a,Value::Str(b))=>Ok(Value::Str(format!("{}{}",a,b))),
                (Value::List(a),Value::List(b))=>{ let mut v=a.borrow().clone(); v.extend(b.borrow().clone()); Ok(Value::List(Rc::new(RefCell::new(v)))) }
                _=>Err(NebError::runtime("Operação '+' inválida", file, Some(pos)))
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
                _=>Err(NebError::runtime("Operação '*' inválida", file, Some(pos)))
            },
            BinOp::Div => match (l,r) {
                (Value::Int(a),Value::Int(b))=> if b==0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a as f64 / b as f64)) },
                (Value::Float(a),Value::Float(b))=> if b==0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a/b)) },
                (Value::Int(a),Value::Float(b))=> if b==0.0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a as f64 / b)) },
                (Value::Float(a),Value::Int(b))=> if b==0 { Err(NebError::runtime("Divisão por zero", file, Some(pos))) } else { Ok(Value::Float(a / b as f64)) },
                _=>Err(NebError::runtime("Operação '/' inválida", file, Some(pos)))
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
                _=>Err(NebError::runtime("Operação '^' inválida", file, Some(pos)))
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

impl Interpreter {
    fn call_value(&mut self, cal: Value, argv: Vec<Value>, pos: Pos) -> IResult {
        match cal {
            Value::Func(func) => self.call_func(&func, argv, None, pos),
            Value::Native(f) => f(argv).map_err(|msg| NebError::runtime(msg, &self.file, Some(pos))),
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

    fn make_func(&mut self, name: &str, params: &[String], defaults: &[Option<Expr>], body: &[Stmt], env: &Env) -> Result<Func, NebError> {
        // Os valores padrão são expressões guardadas e avaliadas a cada chamada
        // (proposta aprovada no Stage 1) — nada é avaliado na definição.
        let mut dv: Vec<Option<Expr>> = defaults.to_vec();
        while dv.len() < params.len() { dv.push(None); }
        Ok(Func { name: name.to_string(), params: params.to_vec(), defaults: dv, body: body.to_vec(), closure: env.clone() })
    }

    fn call_func(&mut self, func: &Func, argv: Vec<Value>, _bound: Option<Rc<RefCell<Instance>>>, pos: Pos) -> IResult {
        let n = func.params.len();
        let required = func.defaults.iter().rposition(|d| d.is_none()).map_or(0, |i| i + 1);
        if argv.len() > n || argv.len() < required {
            let esperado = if required == n { format!("{}", n) } else { format!("entre {} e {}", required, n) };
            return Err(NebError::runtime(format!("Função '{}' esperava {} argumento(s), recebeu {}", func.name, esperado, argv.len()), &self.file, Some(pos)));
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
            Stmt::FuncDef { .. } | Stmt::ClassDef { .. } | Stmt::Import { .. } => true,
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

pub(crate) fn member_get_value(target: Value, name: &str, pos: Pos, file: &str) -> IResult {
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
                    "ordenar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |_| { let items = list.borrow().clone(); Ok(Value::List(Rc::new(RefCell::new(sort_values(&items)?)))) }))) }
                    "inverter" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |_| { let mut items = list.borrow().clone(); items.reverse(); Ok(Value::List(Rc::new(RefCell::new(items)))) }))) }
                    "fatiar" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let items = list.borrow(); let (s, e) = slice_range(items.len(), a_int(&args, 0)?, args.get(1).map(|_| a_int(&args, 1)).transpose()?);
                        Ok(Value::List(Rc::new(RefCell::new(items[s..e].to_vec()))))
                    }))) }
                    "estourar" | "pop" => { let list = l.clone(); Ok(Value::Native(Rc::new(move |args| {
                        let mut items = list.borrow_mut();
                        if items.is_empty() { return Err("estourar() de lista vazia".to_string()); }
                        let idx = if args.is_empty() { items.len() - 1 } else {
                            let i = a_int(&args, 0)?; let n = items.len() as i64;
                            let ix = if i < 0 { i + n } else { i };
                            if ix < 0 || ix >= n { return Err("Índice fora do intervalo".to_string()); }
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
                        let parts: Vec<String> = list.borrow().iter().map(val_to_string).collect();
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
            _ => Err(NebError::runtime(format!("Valor não possui membro '{}'", name), file, Some(pos))),
        }
    }

fn find_method(class: &Rc<Class>, name: &str) -> Option<Rc<Func>> {
    if let Some(m) = class.methods.get(name) { return Some(m.clone()); }
    if let Some(p) = &class.parent { return find_method(p, name); }
    None
}

pub(crate) fn eq_val(a: &Value, b: &Value) -> bool {
    match (a,b) {
        (Value::Null,Value::Null)=>true,
        (Value::Int(a),Value::Int(b))=>a==b,
        (Value::Float(a),Value::Float(b))=>a==b,
        (Value::Int(a),Value::Float(b))=> (*a as f64)==*b,
        (Value::Float(a),Value::Int(b))=> *a==(*b as f64),
        (Value::Bool(a),Value::Bool(b))=>a==b,
        (Value::Str(a),Value::Str(b))=>a==b,
        _=>false,
    }
}

fn num_bin(l:Value,r:Value,pos:Pos,file:&str,fi:fn(i64,i64)->i64,ff:fn(f64,f64)->f64)->IResult{
    match (l,r){ (Value::Int(a),Value::Int(b))=>Ok(Value::Int(fi(a,b))), (Value::Float(a),Value::Float(b))=>Ok(Value::Float(ff(a,b))), (Value::Int(a),Value::Float(b))=>Ok(Value::Float(ff(a as f64,b))), (Value::Float(a),Value::Int(b))=>Ok(Value::Float(ff(a,b as f64))), _=>Err(NebError::runtime("Operação numérica inválida",file,Some(pos))) }
}
fn num_bin_int(l:Value,r:Value,pos:Pos,file:&str,f:fn(i64,i64)->Option<i64>)->IResult{
    match (l,r){ (Value::Int(a),Value::Int(b))=> f(a,b).map(Value::Int).ok_or_else(|| NebError::runtime("Divisão por zero",file,Some(pos))), _=>Err(NebError::runtime("Operação inteira inválida",file,Some(pos))) }
}
fn cmp_bin(l:Value,r:Value,pos:Pos,file:&str,fi:fn(i64,i64)->bool,ff:fn(f64,f64)->bool,fs:fn(&str,&str)->bool)->IResult{
    match (l,r){ (Value::Int(a),Value::Int(b))=>Ok(Value::Bool(fi(a,b))), (Value::Float(a),Value::Float(b))=>Ok(Value::Bool(ff(a,b))), (Value::Int(a),Value::Float(b))=>Ok(Value::Bool(ff(a as f64,b))), (Value::Float(a),Value::Int(b))=>Ok(Value::Bool(ff(a,b as f64))), (Value::Str(a),Value::Str(b))=>Ok(Value::Bool(fs(&a,&b))), _=>Err(NebError::runtime("Comparação inválida",file,Some(pos))) }
}
fn as_int(v: Option<&Value>) -> Result<i64, String> { match v { Some(Value::Int(n))=>Ok(*n), _=>Err("esperava número inteiro".to_string()) } }
fn a_str(args: &[Value], i: usize) -> Result<String, String> {
    match args.get(i) { Some(Value::Str(s)) => Ok(s.clone()), _ => Err(format!("esperava string no argumento {}", i + 1)) }
}
fn a_int(args: &[Value], i: usize) -> Result<i64, String> {
    match args.get(i) { Some(Value::Int(n)) => Ok(*n), Some(Value::Float(n)) => Ok(*n as i64), _ => Err(format!("esperava número no argumento {}", i + 1)) }
}
fn a_float(args: &[Value], i: usize) -> Result<f64, String> {
    match args.get(i) { Some(Value::Int(n)) => Ok(*n as f64), Some(Value::Float(n)) => Ok(*n), _ => Err(format!("esperava número no argumento {}", i + 1)) }
}
fn a_list(args: &[Value], i: usize) -> Result<Rc<RefCell<Vec<Value>>>, String> {
    match args.get(i) { Some(Value::List(l)) => Ok(l.clone()), _ => Err(format!("esperava lista no argumento {}", i + 1)) }
}
fn val_to_string(v: &Value) -> String {
    match v { Value::Str(s) => s.clone(), other => format!("{}", other) }
}
/// Intervalo [início, fim) normalizado para len: negativos contam do fim, valores são limitados.
fn slice_range(len: usize, start: i64, end: Option<i64>) -> (usize, usize) {
    let norm = |x: i64, default: i64| -> usize {
        let v = if x < 0 { x + len as i64 } else { x };
        let _ = default;
        v.clamp(0, len as i64) as usize
    };
    let s = norm(start, 0);
    let e = end.map(|x| norm(x, len as i64)).unwrap_or(len);
    if e < s { (s, s) } else { (s, e) }
}
fn sort_values(items: &[Value]) -> Result<Vec<Value>, String> {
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
fn to_i64(v: &Value, pos: Pos, file: &str) -> Result<i64, NebError> { match v { Value::Int(n)=>Ok(*n), Value::Float(n)=>Ok(*n as i64), _=>Err(NebError::runtime("Esperava número inteiro", file, Some(pos))) } }

/// Procura o código-fonte de um módulo: relativo ao arquivo atual, cwd e
/// caminhos da biblioteca padrão ($NEB_STDLIB e `<dir do executável>/stdlib`).
/// Devolve (caminho, fonte) ou None.
pub fn locate_module(current_file: &str, module: &str) -> Option<(String, String)> {
    let mut dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Some(parent) = std::path::Path::new(current_file).parent() { dirs.push(parent.to_path_buf()); }
    dirs.push(std::path::PathBuf::from("."));
    if let Ok(val) = std::env::var("NEB_STDLIB") {
        for d in std::env::split_paths(&val) { dirs.push(d); }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() { dirs.push(dir.join("stdlib")); }
    }
    for base in &dirs {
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

/// `formatar`: `{}` consome o próximo argumento, `{n}` usa o argumento n.
/// `{{` e `}}` produzem `{` e `}` literais.
fn format_neb(fmt: &str, args: &[Value]) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    let mut next = 0usize;
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') { chars.next(); out.push('{'); continue; }
            let mut num = String::new();
            while let Some(&d) = chars.peek() {
                if d == '}' || !d.is_ascii_digit() { break; }
                num.push(d); chars.next();
            }
            if chars.peek() == Some(&'}') {
                chars.next();
                let idx = if num.is_empty() { let i = next; next += 1; Some(i) } else { num.parse::<usize>().ok() };
                match idx.and_then(|i| args.get(i)) {
                    Some(v) => out.push_str(&val_to_string(v)),
                    None => { out.push('{'); out.push_str(&num); out.push('}'); }
                }
            } else {
                out.push('{'); out.push_str(&num);
            }
        } else if c == '}' && chars.peek() == Some(&'}') {
            chars.next(); out.push('}');
        } else {
            out.push(c);
        }
    }
    out
}

/// Converte um erro interno no valor entregue ao `capturar`:
/// dicionário {mensagem, tipo, arquivo, linha, coluna} (linha/coluna nulo se não houver).
pub(crate) fn error_to_value(e: &NebError) -> Value {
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
pub(crate) fn is_pure(e: &Expr) -> bool {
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