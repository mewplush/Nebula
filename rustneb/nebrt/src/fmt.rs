//! Formatador (Stage 7): imprime a AST de forma canônica e idempotente.
//! `neb fmt <arquivo>` mostra o resultado; `-w` regrava o arquivo.

use crate::ast::*;

pub fn format_program(stmts: &[Stmt]) -> String {
    if stmts.is_empty() {
        return String::new();
    }
    let mut out = fmt_stmts(stmts, 0);
    out.push('\n');
    out
}

fn pad(n: usize) -> String { "  ".repeat(n) }

fn fmt_stmts(stmts: &[Stmt], indent: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < stmts.len() {
        if let Some((text, consumed)) = fmt_unpack_fold(stmts, i, indent) {
            parts.push(text);
            i += consumed;
            continue;
        }
        parts.push(fmt_stmt(&stmts[i], indent));
        i += 1;
    }
    parts.join("\n")
}

/// Reconhece o padrão do desempacotamento (`declarar _tupla_desempacotar_N
/// = rhs` seguido de `alvo = _tupla_desempacotar_N[i]` em sequência) e
/// emite a forma curta `a, b = rhs` — o temporário é só do açúcar do parser.
fn fmt_unpack_fold(stmts: &[Stmt], i: usize, indent: usize) -> Option<(String, usize)> {
    let (tmp, rhs) = match &stmts[i] {
        Stmt::Decl { name, ty, value, constant, .. }
            if ty.is_none() && !constant && name.starts_with("_tupla_desempacotar_") => (name.clone(), value),
        _ => return None,
    };
    let mut alvos: Vec<String> = Vec::new();
    let mut k: i64 = 0;
    let mut j = i + 1;
    while j < stmts.len() {
        let (alvo, val): (String, &Expr) = match &stmts[j] {
            // alvo anotado do desempacotamento vira Decl no açúcar
            Stmt::Decl { name, ty, value, .. } => {
                let mut s = name.clone();
                if let Some(t) = ty { s.push_str(&format!(": {}", t)); }
                (s, value)
            }
            Stmt::Assign { name, value, .. } => (name.clone(), value),
            Stmt::MemberAssign { target, name, value, .. } => (format!("{}.{}", fmt_prec(target, 9, indent), name), value),
            Stmt::IndexAssign { target, index, value, .. } => (format!("{}[{}]", fmt_prec(target, 9, indent), fmt_expr(index, indent)), value),
            _ => break,
        };
        let ok = matches!(val, Expr::Index { target: t, index: ix, .. }
            if matches!(&**t, Expr::Var(n, _) if *n == tmp)
            && matches!(&**ix, Expr::Int(v, _) if *v == k));
        if !ok { break; }
        alvos.push(alvo);
        k += 1;
        j += 1;
    }
    if alvos.len() >= 2 {
        Some((format!("{}{} = {}", pad(indent), alvos.join(", "), fmt_expr(rhs, indent)), j - i))
    } else {
        None
    }
}

fn fmt_params(params: &[String], types: &[Option<String>], defaults: &[Option<Expr>]) -> String {
    let parts: Vec<String> = params.iter().enumerate().map(|(i, p)| {
        let mut s = p.clone();
        if let Some(Some(t)) = types.get(i) {
            s.push_str(&format!(": {}", t));
        }
        if let Some(Some(d)) = defaults.get(i) {
            s.push_str(&format!(" = {}", fmt_expr(d, 0)));
        }
        s
    }).collect();
    parts.join(", ")
}

fn fmt_if(stmt: &Stmt, indent: usize, prefix: &str) -> String {
    // prefix é "se" ou "senão se"
    if let Stmt::If { cond, then_body, else_body, .. } = stmt {
        let mut out = format!("{}{} {} então\n", pad(indent), prefix, fmt_expr(cond, indent));
        out.push_str(&fmt_stmts(then_body, indent + 1));
        if else_body.len() == 1 {
            if let Stmt::If { .. } = &else_body[0] {
                out.push('\n');
                out.push_str(&fmt_if(&else_body[0], indent, "senão se"));
                return out;
            }
        }
        if !else_body.is_empty() {
            out.push_str(&format!("\n{}senão\n", pad(indent)));
            out.push_str(&fmt_stmts(else_body, indent + 1));
        }
        out.push_str(&format!("\n{}fim", pad(indent)));
        out
    } else {
        String::new()
    }
}

fn fmt_stmt(stmt: &Stmt, indent: usize) -> String {
    let p = pad(indent);
    match stmt {
        Stmt::Expr(e) => format!("{}{}", p, fmt_expr(e, indent)),
        Stmt::Decl { name, ty, value, constant, .. } => {
            let mut s = format!("{}declarar ", p);
            if *constant { s.push_str("constante "); }
            s.push_str(name);
            if let Some(t) = ty { s.push_str(&format!(": {}", t)); }
            s.push_str(&format!(" = {}", fmt_expr(value, indent)));
            s
        }
        Stmt::Assign { name, value, .. } => format!("{}{} = {}", p, name, fmt_expr(value, indent)),
        Stmt::MemberAssign { target, name, value, .. } => {
            format!("{}{}.{} = {}", p, fmt_prec(target, 9, indent), name, fmt_expr(value, indent))
        }
        Stmt::IndexAssign { target, index, value, .. } => {
            format!("{}{}[{}] = {}", p, fmt_prec(target, 9, indent), fmt_expr(index, indent), fmt_expr(value, indent))
        }
        Stmt::If { .. } => fmt_if(stmt, indent, "se"),
        Stmt::While { cond, body, .. } => {
            format!("{}enquanto {} faça\n{}\n{}fim", p, fmt_expr(cond, indent), fmt_stmts(body, indent + 1), p)
        }
        Stmt::FuncDef { name, params, param_types, return_type, defaults, body, .. } => {
            let head = if name == "construtor" {
                format!("construtor({})", fmt_params(params, param_types, defaults))
            } else {
                format!("função {}({})", name, fmt_params(params, param_types, defaults))
            };
            let mut s = format!("{}{}", p, head);
            if let Some(rt) = return_type {
                s.push_str(&format!(" -> {}", rt));
            }
            s.push('\n');
            s.push_str(&fmt_stmts(body, indent + 1));
            s.push_str(&format!("\n{}fim", p));
            s
        }
        Stmt::Return(expr, _) => match expr {
            Some(e) => format!("{}retornar {}", p, fmt_expr(e, indent)),
            None => format!("{}retornar", p),
        },
        Stmt::Block(stmts) => fmt_stmts(stmts, indent),
        Stmt::ClassDef { name, parent, methods, .. } => {
            let mut s = format!("{}classe {}", p, name);
            if let Some(par) = parent {
                s.push_str(&format!(" extende {}", par));
            }
            s.push('\n');
            let inner: Vec<String> = methods.iter().map(|m| fmt_stmt(m, indent + 1)).collect();
            s.push_str(&inner.join("\n"));
            s.push_str(&format!("\n{}fim", p));
            s
        }
        Stmt::EnumDecl { name, variants, .. } => {
            let mut out = format!("{}enum {}\n", p, name);
            for v in variants {
                out.push_str(&format!("{}{}\n", pad(indent + 1), v));
            }
            out.push_str(&format!("{}fim", p));
            out
        }
        Stmt::ForEach { var, iter, body, .. } => {
            format!("{}para cada {} em {} faça\n{}\n{}fim", p, var, fmt_expr(iter, indent), fmt_stmts(body, indent + 1), p)
        }
        Stmt::ForRange { var, start, end, step, body, .. } => {
            let mut s = format!("{}caminhando {} de {} até {}", p, var, fmt_expr(start, indent), fmt_expr(end, indent));
            if let Some(st) = step {
                s.push_str(&format!(" mudando {}", fmt_expr(st, indent)));
            }
            s.push_str(" faça\n");
            s.push_str(&fmt_stmts(body, indent + 1));
            s.push_str(&format!("\n{}fim", p));
            s
        }
        Stmt::Import { names, module, alias, .. } => {
            if let Some(a) = alias {
                format!("{}importar {} como {}", p, module, a)
            } else if names.is_empty() {
                format!("{}importar {}", p, module)
            } else {
                format!("{}de {} importar {}", p, module, names.join(", "))
            }
        }
        Stmt::Conferir { cond, msg, name, .. } => {
            let mut s = format!("{}conferir {}", p, fmt_expr(cond, indent));
            if let Some(n) = name {
                s.push_str(&format!(" usando {}", fmt_expr(n, indent)));
            }
            if let Some(m) = msg {
                s.push_str(&format!(" detalhes {}", fmt_expr(m, indent)));
            }
            s
        }
        Stmt::Raise { name, details, .. } => {
            if let Expr::Str(s, _) = name {
                if s == "Erro" {
                    return format!("{}levantar {}", p, fmt_expr(details, indent));
                }
            }
            format!("{}levantar {}, {}", p, fmt_expr(name, indent), fmt_expr(details, indent))
        }
        Stmt::TryCatch { try_body, err_name, catch_body, .. } => {
            let mut s = format!("{}tentar\n{}", p, fmt_stmts(try_body, indent + 1));
            s.push_str(&format!("\n{}capturar", p));
            if let Some(en) = err_name {
                s.push_str(&format!(" {}", en));
            }
            s.push('\n');
            s.push_str(&fmt_stmts(catch_body, indent + 1));
            s.push_str(&format!("\n{}fim", p));
            s
        }
        Stmt::Switch { expr, cases, default, .. } => {
            let mut s = format!("{}comparar {}\n", p, fmt_expr(expr, indent));
            let mut blocks: Vec<String> = Vec::new();
            for (v, body) in cases {
                let mut b = format!("{}caso {} então\n", pad(indent + 1), fmt_expr(v, indent + 1));
                b.push_str(&fmt_stmts(body, indent + 2));
                blocks.push(b);
            }
            if let Some(body) = default {
                let mut b = format!("{}senão\n", pad(indent + 1));
                b.push_str(&fmt_stmts(body, indent + 2));
                blocks.push(b);
            }
            s.push_str(&blocks.join("\n"));
            s.push_str(&format!("\n{}fim", p));
            s
        }
        Stmt::Break(_) => format!("{}quebrar", p),
        Stmt::Continue(_) => format!("{}continuar", p),
        Stmt::Error { .. } => format!("{}# erro de sintaxe", p),
    }
}

fn prec(op: &BinOp) -> u8 {
    match op {
        BinOp::Or => 1,
        BinOp::And => 2,
        BinOp::Eq | BinOp::Ne => 3,
        BinOp::Lt | BinOp::Gt | BinOp::LtEq | BinOp::GtEq | BinOp::In => 4,
        BinOp::Add | BinOp::Sub => 5,
        BinOp::Mul | BinOp::Div | BinOp::Mod => 6,
        BinOp::Pow => 7,
    }
}

fn fmt_expr(e: &Expr, indent: usize) -> String {
    fmt_prec(e, 0, indent)
}

fn fmt_prec(e: &Expr, ctx: u8, indent: usize) -> String {
    let (s, my_prec): (String, u8) = match e {
        Expr::Int(n, _) => (format!("{}", n), 9),
        Expr::Float(n, _) => (fmt_float(*n), 9),
        Expr::Str(sv, _) => (quote_str(sv), 9),
        Expr::Bool(b, _) => ((if *b { "verdadeiro" } else { "falso" }).to_string(), 9),
        Expr::Nulo(_) => ("nulo".to_string(), 9),
        Expr::Var(name, _) => (name.clone(), 9),
        Expr::Super(_) => ("super".to_string(), 9),
        Expr::Error { .. } => ("nulo".to_string(), 9),
        Expr::Unary { op, expr, .. } => {
            match op {
                UnOp::Neg => (format!("-{}", fmt_prec(expr, 8, indent)), 8),
                UnOp::Not => (format!("não {}", fmt_prec(expr, 8, indent)), 8),
            }
        }
        Expr::Binary { op, left, right, .. } => {
            let p = prec(op);
            let (lc, rc) = if matches!(op, BinOp::Pow) { (p + 1, p) } else { (p, p + 1) };
            let sym = match op {
                BinOp::Add => "+", BinOp::Sub => "-", BinOp::Mul => "*", BinOp::Div => "/",
                BinOp::Mod => "%", BinOp::Pow => "^", BinOp::Eq => "==", BinOp::Ne => "!=",
                BinOp::Lt => "<", BinOp::Gt => ">", BinOp::LtEq => "<=", BinOp::GtEq => ">=",
                BinOp::And => "e", BinOp::Or => "ou", BinOp::In => "em",
            };
            (format!("{} {} {}", fmt_prec(left, lc, indent), sym, fmt_prec(right, rc, indent)), p)
        }
        Expr::Assign { name, value, .. } => (format!("{} = {}", name, fmt_expr(value, indent)), 0),
        Expr::Call { callee, args, .. } => {
            let a: Vec<String> = args.iter().map(|x| fmt_expr(x, indent)).collect();
            (format!("{}({})", fmt_prec(callee, 9, indent), a.join(", ")), 9)
        }
        Expr::List(items, _) => {
            let a: Vec<String> = items.iter().map(|x| fmt_expr(x, indent)).collect();
            (format!("[{}]", a.join(", ")), 9)
        }
        Expr::Dict(pairs, _) => {
            let a: Vec<String> = pairs.iter().map(|(k, v)| {
                let ks = match k {
                    Expr::Str(s, _) if is_bare_key(s) => s.clone(),
                    _ => fmt_expr(k, indent),
                };
                format!("{}: {}", ks, fmt_expr(v, indent))
            }).collect();
            (format!("{{{}}}", a.join(", ")), 9)
        }
        Expr::Index { target, index, .. } => {
            (format!("{}[{}]", fmt_prec(target, 9, indent), fmt_expr(index, indent)), 9)
        }
        Expr::Member { target, name, .. } => {
            (format!("{}.{}", fmt_prec(target, 9, indent), name), 9)
        }
        Expr::Lambda { params, param_types, defaults, body, is_expr, .. } => {
            let head = format!("({}) => ", fmt_params(params, param_types, defaults));
            let s = if *is_expr {
                match &**body {
                    Stmt::Return(Some(e), _) => format!("{}{}", head, fmt_expr(e, indent)),
                    Stmt::Return(None, _) => format!("{}nulo", head),
                    other => format!("{}{}", head, fmt_stmt(other, indent)),
                }
            } else {
                match &**body {
                    Stmt::Block(stmts) => {
                        format!("{}{{\n{}\n{}}}", head, fmt_stmts(stmts, indent + 1), pad(indent))
                    }
                    Stmt::Return(Some(e), _) => format!("{}{}", head, fmt_expr(e, indent)),
                    Stmt::Return(None, _) => format!("{}nulo", head),
                    other => format!("{}{}", head, fmt_stmt(other, indent)),
                }
            };
            (s, 9)
        }
        Expr::IfExpr { cond, then_b, else_b, .. } => {
            (format!("(se {} então {} senão {})", fmt_expr(cond, indent), fmt_expr(then_b, indent), fmt_expr(else_b, indent)), 9)
        }
    };
    if my_prec < ctx {
        format!("({})", s)
    } else {
        s
    }
}

fn is_bare_key(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    if !chars.all(|c| c.is_alphanumeric() || c == '_') { return false; }
    !matches!(s, "se" | "então" | "entao" | "senão" | "senao" | "fim" | "declarar" | "função" | "funcao"
        | "retornar" | "enquanto" | "para" | "classe" | "construtor" | "verdadeiro" | "falso" | "nulo"
        | "e" | "ou" | "não" | "nao" | "em" | "de" | "como" | "importar" | "tentar" | "capturar"
        | "comparar" | "caso" | "super" | "conferir" | "levantar" | "caminhando" | "quebrar" | "parar" | "continuar")
}

fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '$' => out.push_str("\\$"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn fmt_float(v: f64) -> String {
    let s = format!("{}", v);
    if s.contains('.') || s.contains('e') || s.contains("inf") || s.contains("NaN") {
        s
    } else {
        format!("{}.0", s)
    }
}
