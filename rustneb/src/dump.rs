//! Dump canônico da AST (Stage 8.2): formato S-expression único, usado
//! tanto pelo `neb dump-ast` do rustneb quanto pelo nebforge em Nebula.
//! Os testes diferenciais comparam este texto byte a byte.

use crate::ast::*;
use crate::error::Pos;

fn at(p: Pos) -> String {
    format!("@{}:{}", p.line, p.col)
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn sym(op: &BinOp) -> &'static str {
    match op {
        BinOp::Add => "+", BinOp::Sub => "-", BinOp::Mul => "*", BinOp::Div => "/",
        BinOp::Mod => "%", BinOp::Pow => "^", BinOp::Eq => "==", BinOp::Ne => "!=",
        BinOp::Lt => "<", BinOp::Gt => ">", BinOp::LtEq => "<=", BinOp::GtEq => ">=",
        BinOp::And => "e", BinOp::Or => "ou", BinOp::In => "em",
    }
}

fn opt<T>(o: &Option<T>, f: impl FnOnce(&T) -> String) -> String {
    match o {
        Some(v) => f(v),
        None => "-".to_string(),
    }
}

fn params_dump(params: &[String], types: &[Option<String>], defaults: &[Option<Expr>]) -> String {
    let parts: Vec<String> = params.iter().enumerate().map(|(i, p)| {
        let ty = types.get(i).and_then(|t| t.as_ref()).map(|t| t.as_str()).unwrap_or("-");
        let def = opt(&defaults.get(i).cloned().unwrap_or(None), |d| dump_expr(d));
        format!("({} {} {})", p, ty, def)
    }).collect();
    format!("({})", parts.join(" "))
}

fn stmts_dump(stmts: &[Stmt]) -> String {
    if stmts.is_empty() {
        "(".to_string() + "corpo)"
    } else {
        format!("(corpo {})", stmts.iter().map(dump_stmt).collect::<Vec<_>>().join(" "))
    }
}

pub fn dump_program(stmts: &[Stmt]) -> String {
    format!("(modulo {})", stmts.iter().map(dump_stmt).collect::<Vec<_>>().join(" "))
}

pub fn dump_expr(e: &Expr) -> String {
    match e {
        Expr::Int(n, p) => format!("(int {} {})", n, at(*p)),
        Expr::Float(n, p) => format!("(float {} {})", n, at(*p)),
        Expr::Str(sv, p) => format!("(str {} {})", esc(sv), at(*p)),
        Expr::Bool(b, p) => format!("(bool {} {})", if *b { "verdadeiro" } else { "falso" }, at(*p)),
        Expr::Nulo(p) => format!("(nulo {})", at(*p)),
        Expr::Var(name, p) => format!("(var {} {})", name, at(*p)),
        Expr::Super(p) => format!("(super {})", at(*p)),
        Expr::Unary { op, expr, pos } => {
            let o = match op { UnOp::Neg => "neg", UnOp::Not => "nao" };
            format!("(un {} {} {})", o, dump_expr(expr), at(*pos))
        }
        Expr::Binary { op, left, right, pos } => {
            format!("(bin {} {} {} {})", sym(op), dump_expr(left), dump_expr(right), at(*pos))
        }
        Expr::Assign { name, value, pos } => format!("(assign {} {} {})", name, dump_expr(value), at(*pos)),
        Expr::Call { callee, args, pos } => {
            let a: Vec<String> = args.iter().map(dump_expr).collect();
            if a.is_empty() {
                format!("(call {} {})", dump_expr(callee), at(*pos))
            } else {
                format!("(call {} {} {})", dump_expr(callee), a.join(" "), at(*pos))
            }
        }
        Expr::List(items, p) => {
            let a: Vec<String> = items.iter().map(dump_expr).collect();
            if a.is_empty() {
                format!("(list {})", at(*p))
            } else {
                format!("(list {} {})", a.join(" "), at(*p))
            }
        }
        Expr::Dict(pairs, p) => {
            let a: Vec<String> = pairs.iter().map(|(k, v)| format!("({} {})", dump_expr(k), dump_expr(v))).collect();
            if a.is_empty() {
                format!("(dict {})", at(*p))
            } else {
                format!("(dict {} {})", a.join(" "), at(*p))
            }
        }
        Expr::Index { target, index, pos } => format!("(index {} {} {})", dump_expr(target), dump_expr(index), at(*pos)),
        Expr::Member { target, name, pos } => format!("(member {} {} {})", dump_expr(target), name, at(*pos)),
        Expr::Lambda { params, param_types, defaults, body, is_expr, pos } => {
            format!("(lambda {} {} {} {})", params_dump(params, param_types, defaults), dump_stmt(body), if *is_expr { 1 } else { 0 }, at(*pos))
        }
        Expr::IfExpr { cond, then_b, else_b, pos } => {
            format!("(ifexpr {} {} {} {})", dump_expr(cond), dump_expr(then_b), dump_expr(else_b), at(*pos))
        }
        Expr::Error { pos, .. } => format!("(erro {})", at(*pos)),
    }
}

pub fn dump_stmt(s: &Stmt) -> String {
    match s {
        Stmt::Expr(e) => format!("(expr {} {})", dump_expr(e), expr_at(e)),
        Stmt::Decl { name, ty, value, pos, constant } => {
            format!("(decl {} {} {} {} {})", name, opt(ty, |t| t.clone()), dump_expr(value), if *constant { "constante" } else { "-" }, at(*pos))
        }
        Stmt::Assign { name, value, pos } => format!("(assign {} {} {})", name, dump_expr(value), at(*pos)),
        Stmt::MemberAssign { target, name, value, pos } => {
            format!("(memberassign {} {} {} {})", dump_expr(target), name, dump_expr(value), at(*pos))
        }
        Stmt::IndexAssign { target, index, value, pos } => {
            format!("(indexassign {} {} {} {})", dump_expr(target), dump_expr(index), dump_expr(value), at(*pos))
        }
        Stmt::If { cond, then_body, else_body, pos } => {
            format!("(if {} (entao {}) (senao {}) {})", dump_expr(cond), stmts_inner(then_body), stmts_inner(else_body), at(*pos))
        }
        Stmt::While { cond, body, pos } => format!("(while {} {} {})", dump_expr(cond), stmts_dump(body), at(*pos)),
        Stmt::FuncDef { name, params, param_types, return_type, defaults, body, pos, .. } => {
            format!("(func {} {} {} {} {})", name, params_dump(params, param_types, defaults), opt(return_type, |t| t.clone()), stmts_dump(body), at(*pos))
        }
        Stmt::Return(e, pos) => format!("(return {} {})", opt(e, dump_expr), at(*pos)),
        Stmt::Block(stmts) => format!("(block {} @0:0)", stmts_dump(stmts)),
        Stmt::ClassDef { name, parent, methods, pos } => {
            let ms: Vec<String> = methods.iter().map(dump_stmt).collect();
            format!("(class {} {} (metodos {}) {})", name, opt(parent, |p| p.clone()), ms.join(" "), at(*pos))
        }
        Stmt::EnumDecl { name, variants, pos } => {
            format!("(enum {} ({}) {})", name, variants.join(" "), at(*pos))
        }
        Stmt::ForEach { var, iter, body, pos } => {
            format!("(for {} {} {} {})", var, dump_expr(iter), stmts_dump(body), at(*pos))
        }
        Stmt::ForRange { var, start, end, step, body, pos } => {
            format!("(forrange {} {} {} {} {} {})", var, dump_expr(start), dump_expr(end), opt(step, dump_expr), stmts_dump(body), at(*pos))
        }
        Stmt::Import { names, module, alias, pos } => {
            format!("(import ({}) {} {} {})", names.join(" "), module, opt(alias, |a| a.clone()), at(*pos))
        }
        Stmt::Conferir { cond, msg, name, pos } => {
            format!("(conferir {} {} {} {})", dump_expr(cond), opt(msg, dump_expr), opt(name, dump_expr), at(*pos))
        }
        Stmt::Raise { name, details, pos } => format!("(raise {} {} {})", dump_expr(name), dump_expr(details), at(*pos)),
        Stmt::TryCatch { try_body, err_name, catch_body, pos } => {
            format!("(try (tentar {}) {} (capturar {}) {})", stmts_inner(try_body), opt(err_name, |e| e.clone()), stmts_inner(catch_body), at(*pos))
        }
        Stmt::Switch { expr, cases, default, pos } => {
            let cs: Vec<String> = cases.iter().map(|(v, body)| format!("(caso {} {})", dump_expr(v), stmts_dump(body))).collect();
            let def = match default {
                Some(body) => format!("(padrao {})", stmts_inner(body)),
                None => "-".to_string(),
            };
            format!("(switch {} ({}) {} {})", dump_expr(expr), cs.join(" "), def, at(*pos))
        }
        Stmt::Break(p) => format!("(break {})", at(*p)),
        Stmt::Continue(p) => format!("(continue {})", at(*p)),
        Stmt::Error { pos, .. } => format!("(erro {})", at(*pos)),
    }
}

fn stmts_inner(stmts: &[Stmt]) -> String {
    stmts.iter().map(dump_stmt).collect::<Vec<_>>().join(" ")
}

fn expr_at(e: &Expr) -> String {
    match e {
        Expr::Int(_, p) | Expr::Float(_, p) | Expr::Str(_, p) | Expr::Bool(_, p)
        | Expr::Nulo(p) | Expr::Var(_, p) | Expr::Super(p) => at(*p),
        Expr::Unary { pos, .. } | Expr::Binary { pos, .. } | Expr::Assign { pos, .. }
        | Expr::Call { pos, .. } | Expr::Index { pos, .. } | Expr::Member { pos, .. }
        | Expr::Lambda { pos, .. } | Expr::IfExpr { pos, .. } => at(*pos),
        Expr::List(_, p) | Expr::Dict(_, p) => at(*p),
        Expr::Error { pos, .. } => at(*pos),
    }
}
