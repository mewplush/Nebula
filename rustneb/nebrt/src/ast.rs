use crate::error::Pos;

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64, Pos),
    Float(f64, Pos),
    Str(String, Pos),
    Bool(bool, Pos),
    Nulo(Pos),
    Var(String, Pos),
    Super(Pos),
    Unary { op: UnOp, expr: Box<Expr>, pos: Pos },
    Binary { op: BinOp, left: Box<Expr>, right: Box<Expr>, pos: Pos },
    Assign { name: String, value: Box<Expr>, pos: Pos },
    Call { callee: Box<Expr>, args: Vec<Expr>, pos: Pos },
    List(Vec<Expr>, Pos),
    Dict(Vec<(Expr, Expr)>, Pos),
    Index { target: Box<Expr>, index: Box<Expr>, pos: Pos },
    Member { target: Box<Expr>, name: String, pos: Pos },
    Lambda { params: Vec<String>, param_types: Vec<Option<String>>, defaults: Vec<Option<Expr>>, body: Box<Stmt>, is_expr: bool, pos: Pos }, // body is Block or Return(expr)
    IfExpr { cond: Box<Expr>, then_b: Box<Expr>, else_b: Box<Expr>, pos: Pos },
    /// Nó de erro da recuperação (Stage 9.1).
    Error { pos: Pos, end: Pos },
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Expr(Expr),
    Decl { name: String, ty: Option<String>, value: Expr, pos: Pos, constant: bool },
    Assign { name: String, value: Expr, pos: Pos },
    MemberAssign { target: Expr, name: String, value: Expr, pos: Pos },
    IndexAssign { target: Expr, index: Expr, value: Expr, pos: Pos },
    If { cond: Expr, then_body: Vec<Stmt>, else_body: Vec<Stmt>, pos: Pos },
    While { cond: Expr, body: Vec<Stmt>, pos: Pos },
    FuncDef { name: String, params: Vec<String>, param_types: Vec<Option<String>>, return_type: Option<String>, defaults: Vec<Option<Expr>>, body: Vec<Stmt>, pos: Pos },
    Return(Option<Expr>, Pos),
    Block(Vec<Stmt>),
    ClassDef { name: String, parent: Option<String>, methods: Vec<Stmt>, pos: Pos }, // methods are FuncDef
    EnumDecl { name: String, variants: Vec<String>, pos: Pos },
    ForEach { var: String, iter: Expr, body: Vec<Stmt>, pos: Pos },
    ForRange { var: String, start: Expr, end: Expr, step: Option<Expr>, body: Vec<Stmt>, pos: Pos },
    Import { names: Vec<String>, module: String, alias: Option<String>, pos: Pos },
    Conferir { cond: Expr, msg: Option<Expr>, name: Option<Expr>, pos: Pos },
    Raise { name: Expr, details: Expr, pos: Pos },
    TryCatch { try_body: Vec<Stmt>, err_name: Option<String>, catch_body: Vec<Stmt>, pos: Pos },
    Switch { expr: Expr, cases: Vec<(Expr, Vec<Stmt>)>, default: Option<Vec<Stmt>>, pos: Pos },
    Break(Pos),
    Continue(Pos),
    /// Nó de erro da recuperação (Stage 9.1): cobre um trecho inválido.
    Error { details: String, pos: Pos, end: Pos },
}

#[derive(Debug, Clone, Copy)]
pub enum BinOp { Add, Sub, Mul, Div, Mod, Pow, Eq, Ne, Lt, Gt, LtEq, GtEq, And, Or, In }

#[derive(Debug, Clone, Copy)]
pub enum UnOp { Neg, Not }
