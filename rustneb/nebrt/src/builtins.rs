//! Funções embutidas (builtins) e biblioteca padrão como nativos Rust.

use std::rc::Rc;
use std::cell::RefCell;
use crate::value::*;
use crate::ops::{a_float, a_int, a_list, a_str, as_int, eq_val, slice_range, sort_values, val_to_string};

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

pub fn install_builtins_into(g: &Env) {
        g.define("falar", Value::Native(Rc::new(|args| {
            let out: Vec<String> = args.iter().map(|v| format!("{}", v)).collect();
            println!("{}", out.join(" "));
            Ok(Value::Null)
        })));
        g.define("tipo", Value::Native(Rc::new(|args| {
            let t = match args.get(0).unwrap_or(&Value::Null) {
                Value::Null=>"nulo", Value::Int(_)|Value::Float(_)=>"número", Value::Bool(_)=>"booleano",
                Value::Str(_)=>"string", Value::List(_)=>"lista", Value::Dict(_)=>"dicionário",
                Value::Func(_)|Value::Native(_)|Value::IRClosure(_)|Value::NativeClosure(_)=>"função",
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

pub fn install_stdlib_into(g: &Env) {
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
        def("ler_bytes", Rc::new(|args| {
            let path = a_str(&args, 0)?;
            std::fs::read(&path)
                .map(|bs| Value::List(Rc::new(RefCell::new(bs.into_iter().map(|b| Value::Int(b as i64)).collect()))))
                .map_err(|e| format!("não consegui ler '{}': {}", path, e))
        }));
        def("escrever_bytes", Rc::new(|args| {
            let path = a_str(&args, 0)?;
            let list = a_list(&args, 1)?;
            let mut bytes: Vec<u8> = Vec::new();
            for v in list.borrow().iter() {
                match v {
                    Value::Int(n) if *n >= 0 && *n <= 255 => bytes.push(*n as u8),
                    _ => return Err("escrever_bytes() espera inteiros de 0 a 255".to_string()),
                }
            }
            std::fs::write(&path, &bytes).map(|_| Value::Null).map_err(|e| format!("não consegui escrever '{}': {}", path, e))
        }));
        def("escrever_erro", Rc::new(|args| {
            eprint!("{}", val_to_string(args.get(0).unwrap_or(&Value::Null)));
            Ok(Value::Null)
        }));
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
        def("seno", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.sin()))));
        def("cosseno", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.cos()))));
        def("tangente", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.tan()))));
        def("arco_seno", Rc::new(|args| { let x = a_float(&args, 0)?; if x < -1.0 || x > 1.0 { return Err("arco_seno() espera valor entre -1 e 1".to_string()); } Ok(Value::Float(x.asin())) }));
        def("arco_cosseno", Rc::new(|args| { let x = a_float(&args, 0)?; if x < -1.0 || x > 1.0 { return Err("arco_cosseno() espera valor entre -1 e 1".to_string()); } Ok(Value::Float(x.acos())) }));
        def("arco_tangente", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.atan()))));
        def("logaritmo", Rc::new(|args| { let x = a_float(&args, 0)?; if x <= 0.0 { return Err("logaritmo() espera valor positivo".to_string()); } Ok(Value::Float(x.ln())) }));
        def("log10", Rc::new(|args| { let x = a_float(&args, 0)?; if x <= 0.0 { return Err("log10() espera valor positivo".to_string()); } Ok(Value::Float(x.log10())) }));
        def("exponencial", Rc::new(|args| Ok(Value::Float(a_float(&args, 0)?.exp()))));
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

