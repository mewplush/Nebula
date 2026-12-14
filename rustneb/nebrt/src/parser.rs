use crate::ast::*;
use crate::error::{NebError, Pos};
use crate::lexer::{TokKind, Token};

pub struct Parser {
    toks: Vec<Token>,
    i: usize,
    file: String,
    recovering: bool,
    recovery_errors: Vec<NebError>,
    /// Declaradores extras de um `declarar a, b` (desdobrados em vários
    /// `Stmt::Decl`), drenados pelos loops que coletam statements.
    pending: Vec<Stmt>,
    /// Sequência p/ nomes temporários de desempacotamento (`_tupla_desempacotar_N`).
    unpack_seq: usize,
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        let file = "<input>".to_string();
        Self { toks, i: 0, file, recovering: false, recovery_errors: Vec::new(), pending: Vec::new(), unpack_seq: 0 }
    }
    pub fn new_with_file(toks: Vec<Token>, file: &str) -> Self { Self { toks, i: 0, file: file.to_string(), recovering: false, recovery_errors: Vec::new(), pending: Vec::new(), unpack_seq: 0 } }

    fn drain_pending(&mut self, out: &mut Vec<Stmt>) {
        out.extend(std::mem::take(&mut self.pending));
    }

    fn peek(&self) -> &TokKind { &self.toks.get(self.i).map(|t| &t.kind).unwrap_or(&TokKind::Eof) }
    fn peek_pos(&self) -> Pos { self.toks.get(self.i).map(|t| t.pos_start).unwrap_or(Pos::new(0,0)) }
    #[allow(dead_code)]
    fn at(&self, k: &TokKind) -> bool { std::mem::discriminant(self.peek()) == std::mem::discriminant(k) }
    fn at_kw(&self, s: &str) -> bool { matches!(self.peek(), TokKind::Kw(v) if v == s) }
    #[allow(dead_code)]
    fn at_kw_any(&self, names: &[&str]) -> bool { names.iter().any(|n| self.at_kw(n)) }
    fn advance(&mut self) -> Token { let t = self.toks.get(self.i).cloned().unwrap_or(Token::new(TokKind::Eof, Pos::new(0,0), Pos::new(0,0))); if self.i < self.toks.len() { self.i += 1; } t }
    fn eat_newlines(&mut self) { while matches!(self.peek(), TokKind::Newline) { self.advance(); } }
    fn expect_kw(&mut self, name: &str) -> Result<Token, NebError> {
        if self.at_kw(name) { Ok(self.advance()) } else { Err(self.err(format!("Esperava-se '{}'", name))) }
    }
    fn err(&self, msg: impl Into<String>) -> NebError { NebError::syntax(msg, &self.file, Some(self.peek_pos())) }

    pub fn parse(&mut self) -> Result<Vec<Stmt>, NebError> {
        let mut stmts = Vec::new();
        self.eat_newlines();
        while !matches!(self.peek(), TokKind::Eof) {
            stmts.push(self.statement()?);
            self.drain_pending(&mut stmts);
            self.eat_newlines();
        }
        Ok(stmts)
    }

    /// Parse com recuperação (Stage 9.1): em erro, pula até a próxima
    /// linha ou `fim`, emite um nó `Stmt::Error` e continua. Nunca entra
    /// em loop: cada erro consome pelo menos um token (começando em
    /// `Parser::i`). Programas válidos produzem a mesma AST de `parse`.
    pub fn parse_recovering(&mut self) -> (Vec<Stmt>, Vec<NebError>) {
        self.recovering = true;
        let mut stmts = Vec::new();
        let mut errors = Vec::new();
        self.eat_newlines();
        while !matches!(self.peek(), TokKind::Eof) {
            let antes = self.i;
            match self.statement() {
                Ok(st) => { stmts.push(st); self.drain_pending(&mut stmts); }
                Err(e) => {
                    self.pending.clear();
                    let start = match e.pos { Some(p) => p, None => self.peek_pos() };
                    self.synchronize();
                    let end = self.peek_pos();
                    errors.push(e);
                    stmts.push(Stmt::Error { details: String::new(), pos: start, end });
                    // garante progresso mesmo se synchronize não andou
                    if self.i == antes {
                        self.advance();
                    }
                }
            }
            self.eat_newlines();
        }
        errors.extend(std::mem::take(&mut self.recovery_errors));
        errors.sort_by_key(|e| match e.pos { Some(p) => (p.line, p.col), None => (0, 0) });
        (stmts, errors)
    }

    /// Avança até depois do próximo Newline ou até um `fim`/EOF.
    /// Não consome o `fim` (para não desbalancear blocos externos).
    fn synchronize(&mut self) {
        let mut depth = 0i32;
        while !matches!(self.peek(), TokKind::Eof) {
            match self.peek().clone() {
                TokKind::Newline => { self.advance(); return; }
                TokKind::Kw(k) if k == "fim" => {
                    if depth == 0 { return; }
                    depth -= 1;
                    self.advance();
                }
                TokKind::Kw(k) if ["se", "enquanto", "para", "função", "funcao", "estático", "estatico", "construtor", "classe", "enum", "tentar", "comparar", "caminhando"].contains(&k.as_str()) => {
                    depth += 1;
                    self.advance();
                }
                _ => { self.advance(); }
            }
        }
    }

    fn statement(&mut self) -> Result<Stmt, NebError> {
        self.eat_newlines();
        match self.peek().clone() {
            TokKind::Kw(k) if k == "declarar" => self.decl(),
            TokKind::Kw(k) if k == "se" => self.if_stmt(),
            TokKind::Kw(k) if k == "enquanto" => self.while_stmt(),
            TokKind::Kw(k) if k == "estático" || k == "estatico" => self.static_func_def(false),
            TokKind::Kw(k) if k == "função" || k == "funcao" => self.func_def(false, false),
            TokKind::Kw(k) if k == "construtor" => self.constructor_def(),
            TokKind::Kw(k) if k == "retornar" => { let p=self.peek_pos(); self.advance(); let e = if self.is_stmt_end() { None } else { Some(self.expr()?) }; Ok(Stmt::Return(e,p)) }
            TokKind::Kw(k) if k == "classe" => self.class_def(),
            TokKind::Kw(k) if k == "enum" => self.enum_def(),
            TokKind::Kw(k) if k == "para" => self.for_each(),
            TokKind::Kw(k) if k == "caminhando" => self.for_range(),
            TokKind::Kw(k) if k == "tentar" => self.try_catch(),
            TokKind::Kw(k) if k == "comparar" => self.switch_stmt(),
            TokKind::Kw(k) if k == "quebrar" || k == "parar" => { let p=self.peek_pos(); self.advance(); Ok(Stmt::Break(p)) }
            TokKind::Kw(k) if k == "continuar" => { let p=self.peek_pos(); self.advance(); Ok(Stmt::Continue(p)) }
            TokKind::Kw(k) if k == "importar" => self.import_stmt(),
            TokKind::Kw(k) if k == "de" => self.import_stmt_invertido(),
            TokKind::Kw(k) if k == "conferir" => {
                let p=self.peek_pos(); self.advance();
                let cond = self.expr()?;
                let mut msg = None;
                let mut name = None;
                if self.at_kw("usando") { self.advance(); name = Some(self.expr()?); }
                if self.at_kw("detalhes") { self.advance(); msg = Some(self.expr()?); }
                Ok(Stmt::Conferir { cond, msg, name, pos: p })
            }
            TokKind::Kw(k) if k == "levantar" => {
                // levantar "mensagem"
                // levantar "Nome", "mensagem"   (ou: levantar "Nome" detalhes "mensagem")
                let p=self.peek_pos(); self.advance();
                let first = self.expr()?;
                if matches!(self.peek(), TokKind::Comma) || self.at_kw("detalhes") {
                    self.advance();
                    let details = self.expr()?;
                    Ok(Stmt::Raise { name: first, details, pos: p })
                } else {
                    Ok(Stmt::Raise { name: Expr::Str("Erro".to_string(), p), details: first, pos: p })
                }
            }
            _ => {
                // prefixado `++alvo` / `--alvo` como comando (açúcar de += 1)
                if matches!(self.peek(), TokKind::PlusPlus | TokKind::MinusMinus) {
                    let op = if matches!(self.peek(), TokKind::PlusPlus) { BinOp::Add } else { BinOp::Sub };
                    let p = self.peek_pos(); self.advance();
                    let target = self.expr()?;
                    return self.inc_dec_stmt(target, op, p);
                }
                let expr = self.expr()?;
                // desempacotamento `a, b = expr` (rhs avaliado uma vez, via temporário);
                // alvos podem ter anotação: `prc: Process, i: número = f()`
                let mut first_ty: Option<String> = None;
                let save0 = self.i;
                if matches!(self.peek(), TokKind::Colon) {
                    first_ty = self.parse_type_annotation();
                    if !matches!(self.peek(), TokKind::Comma) {
                        // anotação sem desempacotamento: não é unpack — devolve
                        self.i = save0;
                        first_ty = None;
                    }
                }
                if first_ty.is_some() || matches!(self.peek(), TokKind::Comma) {
                    let p = self.peek_pos();
                    let mut alvos: Vec<(Expr, Option<String>)> = vec![(expr, first_ty)];
                    while matches!(self.peek(), TokKind::Comma) {
                        self.advance();
                        let t = self.expr()?;
                        let ty = if matches!(self.peek(), TokKind::Colon) { self.parse_type_annotation() } else { None };
                        alvos.push((t, ty));
                    }
                    if !matches!(self.peek(), TokKind::Eq) { return Err(self.err("Esperava-se '=' no desempacotamento")); }
                    self.advance();
                    let rhs = self.expr()?;
                    return self.unpack_stmt(alvos, rhs, p);
                }
                // assignment
                if matches!(self.peek(), TokKind::Eq) {
                    let _p = self.peek_pos();
                    self.advance();
                    let value = self.expr()?;
                    return match expr {
                        Expr::Var(name, pos) => Ok(Stmt::Assign { name, value, pos }),
                        Expr::Member { target, name, pos } => Ok(Stmt::MemberAssign { target: *target, name, value, pos }),
                        Expr::Index { target, index, pos } => Ok(Stmt::IndexAssign { target: *target, index: *index, value, pos }),
                        _ => Err(self.err("Alvo de atribuição inválido")),
                    };
                }
                // compound += -= *= /= %=
                if matches!(self.peek(), TokKind::PlusEq | TokKind::MinusEq | TokKind::StarEq | TokKind::SlashEq | TokKind::PercentEq) {
                    let op = match self.peek() { TokKind::PlusEq => BinOp::Add, TokKind::MinusEq => BinOp::Sub, TokKind::StarEq => BinOp::Mul, TokKind::SlashEq => BinOp::Div, _ => BinOp::Mod };
                    let p = self.peek_pos();
                    self.advance();
                    let rhs = self.expr()?;
                    return match expr {
                        Expr::Var(name, pos) => Ok(Stmt::Assign { name: name.clone(), value: Expr::Binary { op, left: Box::new(Expr::Var(name, pos)), right: Box::new(rhs), pos: p }, pos }),
                        Expr::Member { target, name, pos } => {
                            let left = Expr::Member { target: target.clone(), name: name.clone(), pos };
                            Ok(Stmt::MemberAssign { target: *target, name, value: Expr::Binary { op, left: Box::new(left), right: Box::new(rhs), pos: p }, pos })
                        }
                        Expr::Index { target, index, pos } => {
                            let left = Expr::Index { target: target.clone(), index: index.clone(), pos };
                            Ok(Stmt::IndexAssign { target: *target, index: *index, value: Expr::Binary { op, left: Box::new(left), right: Box::new(rhs), pos: p }, pos })
                        }
                        _ => Err(self.err("Alvo de atribuição inválido")),
                    };
                }
                // pós-fixado `alvo++` / `alvo--` como comando
                if matches!(self.peek(), TokKind::PlusPlus | TokKind::MinusMinus) {
                    let op = if matches!(self.peek(), TokKind::PlusPlus) { BinOp::Add } else { BinOp::Sub };
                    let p = self.peek_pos(); self.advance();
                    return self.inc_dec_stmt(expr, op, p);
                }
                Ok(Stmt::Expr(expr))
            }
        }
    }

    /// Açúcar de `alvo++`/`alvo--`/`++alvo`/`--alvo` como comando:
    /// `alvo = alvo +/- 1` (atribuição é statement-level na Nebula;
    /// como sub-expressão não há forma — mesmo limite de `x = (i = 1)`).
    fn inc_dec_stmt(&mut self, target: Expr, op: BinOp, p: Pos) -> Result<Stmt, NebError> {
        let mk = |left: Expr| Expr::Binary { op, left: Box::new(left), right: Box::new(Expr::Int(1, p)), pos: p };
        match target {
            Expr::Var(name, pos) => Ok(Stmt::Assign { name: name.clone(), value: mk(Expr::Var(name, pos)), pos }),
            Expr::Member { target, name, pos } => {
                let left = Expr::Member { target: target.clone(), name: name.clone(), pos };
                Ok(Stmt::MemberAssign { target: *target, name, value: mk(left), pos })
            }
            Expr::Index { target, index, pos } => {
                let left = Expr::Index { target: target.clone(), index: index.clone(), pos };
                Ok(Stmt::IndexAssign { target: *target, index: *index, value: mk(left), pos })
            }
            _ => Err(self.err("Alvo de incremento inválido")),
        }
    }

    /// Açúcar do desempacotamento `a, b = expr`: declara um temporário com
    /// o valor (avaliado UMA vez) e atribui cada alvo de `temp[i]`.
    /// Os extras vão para `pending`; o `neb fmt` reconhece o padrão e
    /// volta a emitir a forma `a, b = expr`.
    fn unpack_stmt(&mut self, targets: Vec<(Expr, Option<String>)>, rhs: Expr, p: Pos) -> Result<Stmt, NebError> {
        self.unpack_seq += 1;
        let tmp = format!("_tupla_desempacotar_{}", self.unpack_seq);
        let first = Stmt::Decl { name: tmp.clone(), ty: None, value: rhs, pos: p, constant: false };
        for (idx, (t, ty_alvo)) in targets.into_iter().enumerate() {
            let v = Expr::Index { target: Box::new(Expr::Var(tmp.clone(), p)), index: Box::new(Expr::Int(idx as i64, p)), pos: p };
            let st = match t {
                // alvo com anotação (`prc: Process`) vira declaração com tipo
                Expr::Var(name, pos) if ty_alvo.is_some() => Stmt::Decl { name, ty: ty_alvo, value: v, pos, constant: false },
                Expr::Var(name, pos) => Stmt::Assign { name, value: v, pos },
                Expr::Member { target, name, pos } => Stmt::MemberAssign { target: *target, name, value: v, pos },
                Expr::Index { target, index, pos } => Stmt::IndexAssign { target: *target, index: *index, value: v, pos },
                _ => return Err(self.err("Alvo de atribuição inválido")),
            };
            self.pending.push(st);
        }
        Ok(first)
    }

    fn is_stmt_end(&self) -> bool { matches!(self.peek(), TokKind::Newline | TokKind::Eof | TokKind::Kw(_)) && !matches!(self.peek(), TokKind::Kw(k) if k=="verdadeiro"||k=="falso"||k=="nulo"||k=="super"||k=="e"||k=="ou"||k=="não"||k=="nao") }

    fn decl(&mut self) -> Result<Stmt, NebError> {
        let p = self.peek_pos(); self.advance(); // declarar
        // optional 'constante'
        let mut constant = false;
        if self.at_kw("constante") { self.advance(); constant = true; }
        // Lista de declaradores separados por vírgula, cada um com tipo e
        // inicializador opcionais: `declarar x, y: inteiro = 2, z`. Sem
        // inicializador, o valor é nulo. Desdobra em vários Stmt::Decl
        // (extras vão para `pending`, drenados pelo loop chamador).
        // Coleta declaradores primeiro: com >1 nomes e inicializador ÚNICO
        // no último (`declarar a, b = f()`), é desempacotamento (temp[i]);
        // nos demais casos vale a semântica atual (sem inicializador = nulo).
        let mut entradas: Vec<(String, Option<String>, Expr, Pos, bool)> = Vec::new();
        loop {
            // Posição do NOME (não do `declarar`): cada declarador tem Pos
            // única — compartilhar a do `declarar` fazia o mapa de decls do
            // resolver (chaveado por Pos) sobrescrever slots de locais.
            let npos = self.peek_pos();
            let name = match self.advance().kind { TokKind::Ident(s) => s, TokKind::Kw(s) => s, _ => return Err(self.err("Esperava-se nome da variável após 'declarar'")) };
            // optional type annotation : Type (guardada no AST, ignorada na execução)
            let ty = if matches!(self.peek(), TokKind::Colon) { self.parse_type_annotation() } else { None };
            // aceita '=' / '=>' / 'como'; sem inicializador, vale nulo
            let (value, has_init) = if matches!(self.peek(), TokKind::Eq | TokKind::Arrow) { self.advance(); (self.expr()?, true) }
                else if self.at_kw("como") { self.advance(); (self.expr()?, true) }
                else { (Expr::Nulo(self.peek_pos()), false) };
            entradas.push((name, ty, value, npos, has_init));
            if matches!(self.peek(), TokKind::Comma) { self.advance(); continue; }
            break;
        }
        let ultimo_init = entradas.len() > 1
            && entradas.last().map_or(false, |e| e.4)
            && entradas[..entradas.len() - 1].iter().all(|e| !e.4);
        if ultimo_init {
            self.unpack_seq += 1;
            let tmp = format!("_tupla_desempacotar_{}", self.unpack_seq);
            let rhs = entradas.last().unwrap().2.clone();
            let first = Stmt::Decl { name: tmp.clone(), ty: None, value: rhs, pos: p, constant: false };
            for (idx, (name, ty, _, npos, _)) in entradas.into_iter().enumerate() {
                let v = Expr::Index { target: Box::new(Expr::Var(tmp.clone(), npos)), index: Box::new(Expr::Int(idx as i64, npos)), pos: npos };
                self.pending.push(Stmt::Decl { name, ty, value: v, pos: npos, constant });
            }
            return Ok(first);
        }
        let mut it = entradas.into_iter();
        let (name, ty, value, npos, _) = it.next().unwrap();
        let first = Stmt::Decl { name, ty, value, pos: npos, constant };
        for (name, ty, value, npos, _) in it {
            self.pending.push(Stmt::Decl { name, ty, value, pos: npos, constant });
        }
        Ok(first)
    }

    /// Lê uma anotação `: Tipo` e devolve o tipo como texto (ex.: "lista[inteiro]").
    fn parse_type_annotation(&mut self) -> Option<String> {
        if matches!(self.peek(), TokKind::Colon) { self.advance(); }
        let s = self.collect_type();
        if s.is_empty() { None } else { Some(s) }
    }

    /// Consome os tokens de um tipo (identificadores, '[', ']', ',', '.')
    /// até um delimitador no nível 0, e os junta num texto.
    fn collect_type(&mut self) -> String {
        let mut out = String::new();
        let mut depth = 0i32;
        loop {
            match self.peek().clone() {
                TokKind::LBracket => { depth += 1; out.push('['); self.advance(); }
                TokKind::RBracket => { if depth == 0 { break; } depth -= 1; out.push(']'); self.advance(); }
                TokKind::Kw(s) if s == "ou" => { out.push_str(" ou "); self.advance(); }
                TokKind::Ident(s) | TokKind::Kw(s) => { out.push_str(&s); self.advance(); }
                TokKind::Dot => { out.push('.'); self.advance(); }
                TokKind::Question => { out.push('?'); self.advance(); }
                TokKind::Comma if depth > 0 => { out.push(','); self.advance(); }
                TokKind::Star => { out.push('*'); self.advance(); }
                _ => break,
            }
        }
        out
    }

    #[allow(dead_code)]
    fn expect_eq(&mut self) -> Result<(), NebError> {
        match self.peek() { TokKind::Eq | TokKind::Arrow => { self.advance(); Ok(()) } _ => Err(self.err("Esperava-se '=' na declaração")) }
    }

    fn if_stmt(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // se
        let cond = self.expr()?;
        // optional 'então' / 'entao' / 'faça'
        if self.at_kw("então") || self.at_kw("entao") || self.at_kw("faça") || self.at_kw("faca") { self.advance(); }
        let then_body = self.block_body(&["senão","senao","fim"])?;
        let mut else_body = Vec::new();
        if self.at_kw("senão") || self.at_kw("senao") {
            self.advance();
            if self.at_kw("se") {
                else_body.push(self.if_stmt()?);
                return Ok(Stmt::If { cond, then_body, else_body, pos: p });
            } else {
                else_body = self.block_body(&["fim"])?;
            }
        }
        self.expect_kw_fim_at("se", p)?;
        Ok(Stmt::If { cond, then_body, else_body, pos: p })
    }

    fn while_stmt(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // enquanto
        let cond = self.expr()?;
        if self.at_kw("faça") || self.at_kw("faca") { self.advance(); }
        let body = self.block_body(&["fim"])?;
        self.expect_kw_fim_at("enquanto", p)?;
        Ok(Stmt::While { cond, body, pos: p })
    }

    fn for_each(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // para
        self.expect_kw("cada")?;
        let var = match self.advance().kind { TokKind::Ident(s)=>s, _=>return Err(self.err("Esperava-se variável no 'para cada'")) };
        if self.at_kw("em") { self.advance(); } else { return Err(self.err("Esperava-se 'em' no 'para cada'")); }
        let iter = self.expr()?;
        if self.at_kw("faça") || self.at_kw("faca") { self.advance(); }
        let body = self.block_body(&["fim"])?;
        self.expect_kw_fim_at("para", p)?;
        Ok(Stmt::ForEach { var, iter, body, pos: p })
    }

    fn for_range(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // caminhando
        // form: caminhando i de 1 até 10 [mudando 2] faça ... fim
        // or:   caminhando i = 1 até 10 [mudando 2] faça ... fim
        let var = match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); s }, _=>return Err(self.err("Esperava-se identificador no 'caminhando'")) };
        if self.at_kw("de") || matches!(self.peek(), TokKind::Eq | TokKind::Arrow) { self.advance(); }
        let start = self.expr()?;
        if self.at_kw("até") || self.at_kw("ate") { self.advance(); } else { return Err(self.err("Esperava-se 'até' no caminhando")); }
        let end = self.expr()?;
        let mut step = None;
        if self.at_kw("mudando") || self.at_kw("passo") { self.advance(); step = Some(self.expr()?); }
        if self.at_kw("faça") || self.at_kw("faca") { self.advance(); }
        let body = self.block_body(&["fim"])?;
        self.expect_kw_fim_at("caminhando", p)?;
        Ok(Stmt::ForRange { var, start, end, step, body, pos: p })
    }

    fn try_catch(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // tentar
        let try_body = self.block_body(&["capturar","fim"])?;
        let mut err_name = None;
        let mut catch_body = Vec::new();
        if self.at_kw("capturar") {
            self.advance();
            if matches!(self.peek(), TokKind::Ident(_)) {
                if let TokKind::Ident(s)=self.advance().kind { err_name = Some(s); }
            }
            catch_body = self.block_body(&["fim"])?;
        }
        self.expect_kw_fim_at("tentar", p)?;
        Ok(Stmt::TryCatch { try_body, err_name, catch_body, pos: p })
    }

    fn switch_stmt(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // comparar
        let expr = self.expr()?;
        self.eat_newlines();
        let mut cases: Vec<(Expr, Vec<Stmt>)> = Vec::new();
        let mut default = None;
        while self.at_kw("caso") {
            self.advance();
            let val = self.expr()?;
            if self.at_kw("então") || self.at_kw("entao") || self.at_kw("faça") || self.at_kw("faca") { self.advance(); }
            let body = self.block_body(&["caso","senão","senao","outro","fim"])?;
            cases.push((val, body));
            self.eat_newlines();
        }
        if self.at_kw("senão") || self.at_kw("senao") || self.at_kw("outro") {
            self.advance();
            default = Some(self.block_body(&["fim"])?);
        }
        self.expect_kw_fim_at("comparar", p)?;
        Ok(Stmt::Switch { expr, cases, default, pos: p })
    }

    fn block_body(&mut self, enders: &[&str]) -> Result<Vec<Stmt>, NebError> {
        let mut body = Vec::new();
        self.eat_newlines();
        while !matches!(self.peek(), TokKind::Eof) && !enders.iter().any(|e| self.at_kw(e)) {
            if self.recovering {
                let antes = self.i;
                match self.statement() {
                    Ok(st) => { body.push(st); self.drain_pending(&mut body); }
                    Err(e) => {
                        self.pending.clear();
                        let start = match e.pos { Some(p) => p, None => self.peek_pos() };
                        self.synchronize_block();
                        let end = self.peek_pos();
                        self.recovery_errors.push(e);
                        body.push(Stmt::Error { details: String::new(), pos: start, end });
                        if self.i == antes {
                            self.advance();
                        }
                    }
                }
            } else {
                body.push(self.statement()?);
                self.drain_pending(&mut body);
            }
            self.eat_newlines();
        }
        Ok(body)
    }

    /// Como `synchronize`, mas para dentro de blocos: para no `fim` do
    /// bloco atual também quando ele fecha um bloco aninhado aberto
    /// depois do erro (profundidade volta a 0).
    fn synchronize_block(&mut self) {
        let mut depth = 0i32;
        while !matches!(self.peek(), TokKind::Eof) {
            match self.peek().clone() {
                TokKind::Newline => {
                    if depth == 0 { self.advance(); return; }
                    self.advance();
                }
                TokKind::Kw(k) if k == "fim" => {
                    if depth == 0 { return; }
                    depth -= 1;
                    self.advance();
                }
                TokKind::Kw(k) if ["se", "enquanto", "para", "função", "funcao", "estático", "estatico", "construtor", "classe", "enum", "tentar", "comparar", "caminhando"].contains(&k.as_str()) => {
                    depth += 1;
                    self.advance();
                }
                _ => { self.advance(); }
            }
        }
    }

    fn expect_kw_fim(&mut self, _ctx: &str) -> Result<(), NebError> {
        self.expect_kw_fim_at(_ctx, self.peek_pos())
    }

    fn expect_kw_fim_at(&mut self, ctx: &str, start: Pos) -> Result<(), NebError> {
        if self.at_kw("fim") {
            self.advance();
            Ok(())
        } else {
            Err(self.err(format!("Esperava-se 'fim' para fechar '{}' (iniciado na linha {})", ctx, start.line)))
        }
    }

    /// `estático função ...`: açúcar sintático sobre a convenção (método
    /// sem `esse` é estático). Valida contexto e ausência de `esse`.
    fn static_func_def(&mut self, is_method_context: bool) -> Result<Stmt, NebError> {
        self.advance(); // estático/estatico
        if !(self.at_kw("função") || self.at_kw("funcao")) {
            return Err(self.err("Esperava-se 'função' após 'estático'"));
        }
        self.func_def(is_method_context, true)
    }

    fn func_def(&mut self, is_method: bool, is_static: bool) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // função
        let name = match self.peek().clone() {
            TokKind::Ident(s) => { self.advance(); s }
            _ => "<anon>".to_string(),
        };
        // optional 'usando'
        if self.at_kw("usando") { self.advance(); }
        let (params, defaults, param_types, return_type) = self.param_list()?;
        if is_static {
            if !is_method {
                return Err(NebError::syntax("'estático' só pode ser usado em métodos dentro de classe", &self.file, Some(p)));
            }
            if params.first().map(|s| s.as_str()) == Some("esse") {
                return Err(NebError::syntax("'estático' não pode declarar 'esse' como primeiro parâmetro", &self.file, Some(p)));
            }
        }
        // body: '=>' expr OR newline ... fim
        if matches!(self.peek(), TokKind::Arrow) {
            self.advance();
            let e = self.expr()?;
            return Ok(Stmt::FuncDef { name, params, param_types, return_type, defaults, body: vec![Stmt::Return(Some(e), p)], pos: p });
        }
        let body = self.block_body(&["fim"])?;
        self.expect_kw_fim_at("função", p)?;
        Ok(Stmt::FuncDef { name, params, param_types, return_type, defaults, body, pos: p })
    }

    fn constructor_def(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // construtor
        let (params, defaults, param_types, return_type) = self.param_list()?;
        let body = self.block_body(&["fim"])?;
        self.expect_kw_fim_at("construtor", p)?;
        Ok(Stmt::FuncDef { name: "construtor".to_string(), params, param_types, return_type, defaults, body, pos: p })
    }

    fn param_list(&mut self) -> Result<(Vec<String>, Vec<Option<Expr>>, Vec<Option<String>>, Option<String>), NebError> {
        if !matches!(self.peek(), TokKind::LParen) { return Err(self.err("Esperava-se '('")); }
        self.advance();
        let mut params = Vec::new();
        let mut defaults = Vec::new();
        let mut types = Vec::new();
        if !matches!(self.peek(), TokKind::RParen) {
            loop {
                // variadic: `...nome[: Tipo]` (último parâmetro; o tipo
                // guardado ganha prefixo "..." como marcador p/ os motores)
                let mut variadic = false;
                if matches!(self.peek(), TokKind::Dot) {
                    let save = self.i;
                    self.advance();
                    if matches!(self.peek(), TokKind::Dot) {
                        self.advance();
                        if matches!(self.peek(), TokKind::Dot) { self.advance(); variadic = true; }
                    }
                    if !variadic { self.i = save; }
                }
                let name = match self.advance().kind { TokKind::Ident(s)=>s, TokKind::Kw(s)=>s, _=>return Err(self.err("Esperava-se nome do parâmetro")) };
                // type annotation (guardada, ignorada na execução)
                let ty = if matches!(self.peek(), TokKind::Colon) { self.parse_type_annotation() } else { None };
                // forma alternativa: marcador no tipo (`nome: ...Tipo`)
                let variadic = variadic || ty.as_deref().map_or(false, |t| t.starts_with("..."));
                let ty = if variadic { Some(format!("...{}", ty.as_deref().unwrap_or("qualquer").trim_start_matches("..."))) } else { ty };
                let mut def = None;
                if matches!(self.peek(), TokKind::Eq) {
                    // padrão em variadic é aceito e ignorado (a coleta sempre vence)
                    self.advance(); def = Some(self.expr()?);
                }
                params.push(name);
                defaults.push(def);
                types.push(ty);
                if variadic && matches!(self.peek(), TokKind::Comma) {
                    return Err(self.err("parâmetro variadic ('...') deve ser o último"));
                }
                if matches!(self.peek(), TokKind::Comma) { self.advance(); self.eat_newlines(); continue; }
                break;
            }
        }
        if !matches!(self.peek(), TokKind::RParen) { return Err(self.err("Esperava-se ')'")); }
        self.advance();
        // optional return type: -> tipo
        let return_type = if matches!(self.peek(), TokKind::RArrow) {
            self.advance();
            let t = self.collect_type();
            if t.is_empty() { None } else { Some(t) }
        } else { None };
        Ok((params, defaults, types, return_type))
    }

    // Forma invertida (canônica): de <modulo> importar <nomes...>
    // Equivale a `importar <nomes...> de <modulo>`; existe para o LSP
    // poder completar o módulo primeiro e filtrar os exports depois.
    fn import_stmt_invertido(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // de
        let module = match self.advance().kind { TokKind::Ident(s)=>s, TokKind::Kw(s)=>s, _=>return Err(self.err("Esperava-se nome do módulo após 'de'")) };
        if !self.at_kw("importar") { return Err(self.err("Esperava-se 'importar' após o módulo")); }
        self.advance();
        let mut names: Vec<String> = Vec::new();
        match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); names.push(s); }, TokKind::Kw(s)=>{ self.advance(); names.push(s); }, _=>return Err(self.err("Esperava-se nome para importar")) }
        while matches!(self.peek(), TokKind::Comma) {
            self.advance();
            match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); names.push(s); }, TokKind::Kw(s)=>{ self.advance(); names.push(s); }, _=>return Err(self.err("Esperava-se nome após ','")) }
        }
        Ok(Stmt::Import { names, module, alias: None, pos: p })
    }

    fn import_stmt(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // importar
        // forms: importar modulo
        //        importar a, b de modulo
        //        importar nome de modulo  (single)
        //        de modulo importar a, b  (invertida: ver import_stmt_invertido)
        let mut names: Vec<String> = Vec::new();
        // collect first ident
        let first = match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); s }, TokKind::Kw(s)=>{ self.advance(); s }, _=>return Err(self.err("Esperava-se nome do módulo")) };
        names.push(first);
        while matches!(self.peek(), TokKind::Comma) {
            self.advance();
            match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); names.push(s); }, TokKind::Kw(s)=>{ self.advance(); names.push(s); }, _=>return Err(self.err("Esperava-se nome após ','")) }
        }
        if self.at_kw("de") {
            self.advance();
            let module = match self.advance().kind { TokKind::Ident(s)=>s, TokKind::Kw(s)=>s, _=>return Err(self.err("Esperava-se nome do módulo após 'de'")) };
            return Ok(Stmt::Import { names, module, alias: None, pos: p });
        }
        // single name = module name, import whole module (optionally `como alias`)
        if names.len() == 1 {
            let module = names.remove(0);
            let alias = if self.at_kw("como") {
                self.advance();
                match self.peek().clone() { TokKind::Ident(s)=>{ self.advance(); Some(s) }, TokKind::Kw(s)=>{ self.advance(); Some(s) }, _=>return Err(self.err("Esperava-se apelido após 'como'")) }
            } else { None };
            return Ok(Stmt::Import { names: vec![], module, alias, pos: p });
        }
        Err(self.err("Esperava-se 'de' no importar"))
    }

    fn enum_def(&mut self) -> Result<Stmt, NebError> {
        let p = self.peek_pos(); self.advance(); // enum
        let name = match self.advance().kind { TokKind::Ident(s) => s, _ => return Err(self.err("Esperava-se nome do enum")) };
        let mut variants: Vec<String> = Vec::new();
        loop {
            self.eat_newlines();
            if self.at_kw("fim") { break; }
            if matches!(self.peek(), TokKind::Eof) { break; }
            if matches!(self.peek(), TokKind::Comma) { self.advance(); continue; }
            match self.peek().clone() {
                TokKind::Ident(s) => { variants.push(s); self.advance(); }
                _ => return Err(self.err("Esperava-se nome de variante ou 'fim' no enum")),
            }
            if matches!(self.peek(), TokKind::Comma) { self.advance(); }
        }
        self.expect_kw_fim_at("enum", p)?;
        Ok(Stmt::EnumDecl { name, variants, pos: p })
    }

    fn class_def(&mut self) -> Result<Stmt, NebError> {
        let p=self.peek_pos(); self.advance(); // classe
        let name = match self.advance().kind { TokKind::Ident(s)=>s, _=>return Err(self.err("Esperava-se nome da classe")) };
        let mut parent = None;
        if self.at_kw("extende") { self.advance(); if let TokKind::Ident(s)=self.advance().kind { parent = Some(s); } }
        self.eat_newlines();
        let mut methods = Vec::new();
        while !self.at_kw("fim") && !matches!(self.peek(), TokKind::Eof) {
            self.eat_newlines();
            if self.at_kw("fim") { break; }
            if self.at_kw("construtor") { methods.push(self.constructor_def()?); }
            else if self.at_kw("estático") || self.at_kw("estatico") { methods.push(self.static_func_def(true)?); }
            else if self.at_kw("função") || self.at_kw("funcao") { methods.push(self.func_def(true, false)?); }
            else if self.at_kw("declarar") {
                // field declaration inside class - skip for now (store as decl)
                methods.push(self.decl()?);
                self.drain_pending(&mut methods);
            }
            else { return Err(self.err("Esperava-se 'função', 'construtor' ou 'fim' dentro da classe")); }
            self.eat_newlines();
        }
        self.expect_kw_fim_at("classe", p)?;
        Ok(Stmt::ClassDef { name, parent, methods, pos: p })
    }

    fn expr(&mut self) -> Result<Expr, NebError> { self.or_expr() }

    fn or_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.and_expr()?;
        while self.at_kw("ou") { let p=self.peek_pos(); self.advance(); let right=self.and_expr()?; left=Expr::Binary{op:BinOp::Or,left:Box::new(left),right:Box::new(right),pos:p}; }
        Ok(left)
    }
    fn and_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.eq_expr()?;
        while self.at_kw("e") { let p=self.peek_pos(); self.advance(); let right=self.eq_expr()?; left=Expr::Binary{op:BinOp::And,left:Box::new(left),right:Box::new(right),pos:p}; }
        Ok(left)
    }
    fn eq_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.cmp_expr()?;
        loop {
            let op = match self.peek() { TokKind::EqEq=>BinOp::Eq, TokKind::BangEq=>BinOp::Ne, _=>break };
            let p=self.peek_pos(); self.advance(); let right=self.cmp_expr()?;
            left=Expr::Binary{op,left:Box::new(left),right:Box::new(right),pos:p};
        }
        Ok(left)
    }
    fn cmp_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.add_expr()?;
        loop {
            let op = match self.peek() {
                TokKind::Lt=>BinOp::Lt, TokKind::Gt=>BinOp::Gt, TokKind::LtEq=>BinOp::LtEq, TokKind::GtEq=>BinOp::GtEq,
                TokKind::Kw(k) if k == "em" => BinOp::In,
                _=>break
            };
            let p=self.peek_pos(); self.advance(); let right=self.add_expr()?;
            left=Expr::Binary{op,left:Box::new(left),right:Box::new(right),pos:p};
        }
        Ok(left)
    }
    fn add_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.mul_expr()?;
        loop {
            let op = match self.peek() { TokKind::Plus=>BinOp::Add, TokKind::Minus=>BinOp::Sub, _=>break };
            let p=self.peek_pos(); self.advance(); let right=self.mul_expr()?;
            left=Expr::Binary{op,left:Box::new(left),right:Box::new(right),pos:p};
        }
        Ok(left)
    }
    fn pow_expr(&mut self) -> Result<Expr, NebError> {
        let left = self.unary()?;
        if matches!(self.peek(), TokKind::Caret) {
            let p=self.peek_pos(); self.advance();
            let right = self.pow_expr()?; // right-associative
            return Ok(Expr::Binary { op: BinOp::Pow, left: Box::new(left), right: Box::new(right), pos: p });
        }
        Ok(left)
    }
    fn mul_expr(&mut self) -> Result<Expr, NebError> {
        let mut left = self.pow_expr()?;
        loop {
            let op = match self.peek() { TokKind::Star=>BinOp::Mul, TokKind::Slash=>BinOp::Div, TokKind::Percent=>BinOp::Mod, _=>break };
            let p=self.peek_pos(); self.advance(); let right=self.pow_expr()?;
            left=Expr::Binary{op,left:Box::new(left),right:Box::new(right),pos:p};
        }
        Ok(left)
    }
    fn unary(&mut self) -> Result<Expr, NebError> {
        match self.peek() {
            TokKind::Minus => { let p=self.peek_pos(); self.advance(); let e=self.unary()?; Ok(Expr::Unary{op:UnOp::Neg, expr:Box::new(e), pos:p}) }
            TokKind::Kw(k) if k=="não" || k=="nao" => { let p=self.peek_pos(); self.advance(); let e=self.unary()?; Ok(Expr::Unary{op:UnOp::Not, expr:Box::new(e), pos:p}) }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> Result<Expr, NebError> {
        let mut expr = self.primary()?;
        loop {
            match self.peek() {
                TokKind::LParen => {
                    let p=self.peek_pos(); self.advance(); self.eat_newlines();
                    let mut args=Vec::new();
                    loop {
                        self.eat_newlines();
                        if matches!(self.peek(), TokKind::RParen) { break; }
                        args.push(self.expr()?);
                        self.eat_newlines();
                        if matches!(self.peek(), TokKind::Comma) { self.advance(); continue; }
                        break;
                    }
                    if !matches!(self.peek(), TokKind::RParen) {
                        return Err(self.err(if matches!(self.peek(), TokKind::Ident(_) | TokKind::Str(_) | TokKind::InterpStr(_) | TokKind::Int(_) | TokKind::Float(_) | TokKind::LParen | TokKind::LBracket) {
                            "Esperava-se ')' ou ',' entre os argumentos: faltou um operador (ex.: +) ou uma vírgula entre os valores"
                        } else { "Esperava-se ')'" }));
                    }
                    self.advance();
                    expr = Expr::Call { callee: Box::new(expr), args, pos: p };
                }
                TokKind::Dot => {
                    let p=self.peek_pos(); self.advance();
                    let name = match self.advance().kind { TokKind::Ident(s)=>s, TokKind::Kw(s)=>s, _=>return Err(self.err("Esperava-se nome do membro após '.'")) };
                    expr = Expr::Member { target: Box::new(expr), name, pos: p };
                }
                TokKind::LBracket => {
                    let p=self.peek_pos(); self.advance(); self.eat_newlines();
                    let idx = self.expr()?;
                    self.eat_newlines();
                    if !matches!(self.peek(), TokKind::RBracket) {
                        return Err(self.err(if matches!(self.peek(), TokKind::Ident(_) | TokKind::Str(_) | TokKind::InterpStr(_) | TokKind::Int(_) | TokKind::Float(_) | TokKind::LParen | TokKind::LBracket) {
                            "Esperava-se ']' aqui: feche o índice ou use um operador entre os valores"
                        } else { "Esperava-se ']'" }));
                    }
                    self.advance();
                    expr = Expr::Index { target: Box::new(expr), index: Box::new(idx), pos: p };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn primary(&mut self) -> Result<Expr, NebError> {
        let p = self.peek_pos();
        match self.peek().clone() {
            TokKind::Int(n) => { self.advance(); Ok(Expr::Int(n,p)) }
            TokKind::Float(n) => { self.advance(); Ok(Expr::Float(n,p)) }
            TokKind::Str(s) => { self.advance(); Ok(Expr::Str(s,p)) }
            TokKind::InterpStr(s) => { self.advance(); self.parse_interp_string(&s, p) }
            TokKind::Kw(k) if k=="verdadeiro" => { self.advance(); Ok(Expr::Bool(true,p)) }
            TokKind::Kw(k) if k=="falso" => { self.advance(); Ok(Expr::Bool(false,p)) }
            TokKind::Kw(k) if k=="nulo" => { self.advance(); Ok(Expr::Nulo(p)) }
            TokKind::Ident(name) => { self.advance(); Ok(Expr::Var(name,p)) }
            TokKind::Kw(k) if k == "super" => { self.advance(); Ok(Expr::Super(p)) }
            TokKind::Kw(k) if k == "função" || k == "funcao" => {
                self.advance();
                let (params, defaults, param_types, _return_type) = self.param_list()?;
                if matches!(self.peek(), TokKind::Arrow) {
                    self.advance();
                    if matches!(self.peek(), TokKind::LBrace) {
                        self.advance(); // {
                        let mut body = Vec::new();
                        self.eat_newlines();
                        while !matches!(self.peek(), TokKind::RBrace | TokKind::Eof) {
                            body.push(self.statement()?);
                            self.eat_newlines();
                        }
                        if !matches!(self.peek(), TokKind::RBrace) { return Err(self.err("Esperava-se '}' na lambda")); }
                        self.advance();
                        return Ok(Expr::Lambda { params, param_types, defaults, body: Box::new(Stmt::Block(body)), is_expr: false, pos: p });
                    }
                    let e = self.expr()?;
                    return Ok(Expr::Lambda { params, param_types, defaults, body: Box::new(Stmt::Return(Some(e), p)), is_expr: true, pos: p });
                }
                let body = self.block_body(&["fim"])?;
                self.expect_kw_fim_at("função", p)?;
                Ok(Expr::Lambda { params, param_types, defaults, body: Box::new(Stmt::Block(body)), is_expr: false, pos: p })
            }
            TokKind::LBracket => self.list_expr(),
            TokKind::LBrace => self.dict_expr(),
            TokKind::LParen => self.paren_or_lambda(),
            _ => Err(self.err(format!("Expressão inesperada: {:?}", self.peek()))),
        }
    }

    fn list_expr(&mut self) -> Result<Expr, NebError> {
        let p=self.peek_pos(); self.advance(); // [
        let mut items=Vec::new(); self.eat_newlines();
        if !matches!(self.peek(), TokKind::RBracket) {
            loop {
                self.eat_newlines();
                if matches!(self.peek(), TokKind::RBracket) { break; }
                items.push(self.expr()?);
                self.eat_newlines();
                if matches!(self.peek(), TokKind::Comma) { self.advance(); continue; }
                break;
            }
        }
        self.eat_newlines();
        if !matches!(self.peek(), TokKind::RBracket) { return Err(self.err("Esperava-se ']'")); }
        self.advance();
        Ok(Expr::List(items,p))
    }

    fn dict_expr(&mut self) -> Result<Expr, NebError> {
        let p=self.peek_pos(); self.advance(); // {
        let mut pairs: Vec<(Expr, Expr)> = Vec::new();
        self.eat_newlines();
        if !matches!(self.peek(), TokKind::RBrace) {
            loop {
                self.eat_newlines();
                if matches!(self.peek(), TokKind::RBrace) { break; }
                // key: ident becomes string key, or expression
                let key = match self.peek().clone() {
                    TokKind::Ident(name) => { let kp=self.peek_pos(); self.advance(); Expr::Str(name, kp) }
                    TokKind::Str(s) => { let kp=self.peek_pos(); self.advance(); Expr::Str(s, kp) }
                    _ => self.expr()?,
                };
                if !matches!(self.peek(), TokKind::Colon) { return Err(self.err("Esperava-se ':' no dicionário")); }
                self.advance();
                let val = self.expr()?;
                pairs.push((key, val));
                self.eat_newlines();
                if matches!(self.peek(), TokKind::Comma) { self.advance(); self.eat_newlines(); continue; }
                break;
            }
        }
        if !matches!(self.peek(), TokKind::RBrace) { return Err(self.err("Esperava-se '}'")); }
        self.advance();
        Ok(Expr::Dict(pairs, p))
    }

    fn parse_interp_string(&mut self, s: &str, pos: Pos) -> Result<Expr, NebError> {
        // split into parts: literal and 
        let mut parts: Vec<Expr> = Vec::new();
        let mut chars = s.chars().peekable();
        let mut buf = String::new();
        let mut idx = 0usize; // índice (em chars) dentro de s, para deslocar as posições do sub-parse
        while let Some(c) = chars.next() {
            let cur = idx;
            idx += 1;
            if c == '$' && chars.peek() == Some(&'{') {
                chars.next(); // consume {
                idx += 1;
                if !buf.is_empty() { parts.push(Expr::Str(std::mem::take(&mut buf), pos)); }
                let mut expr_src = String::new();
                let mut depth = 1i32;
                while let Some(ch) = chars.next() {
                    idx += 1;
                    if ch == '{' { depth += 1; expr_src.push(ch); }
                    else if ch == '}' { depth -= 1; if depth == 0 { break; } expr_src.push(ch); }
                    else { expr_src.push(ch); }
                }
                // parse the inner expression (posições deslocadas: únicas por token)
                let mut lex = crate::lexer::Lexer::new_at(&self.file, &expr_src, pos.line, pos.col + cur + 3);
                let toks = lex.tokenize().map_err(|e| NebError::syntax(format!("Erro na interpolação: {}", e.details), &self.file, Some(pos)))?;
                let mut sub = Parser::new_with_file(toks, &self.file);
                let e = sub.expr().map_err(|e| NebError::syntax(format!("Erro na interpolação: {}", e.details), &self.file, Some(pos)))?;
                parts.push(e);
            } else {
                buf.push(c);
            }
        }
        if !buf.is_empty() { parts.push(Expr::Str(buf, pos)); }
        if parts.is_empty() { return Ok(Expr::Str(String::new(), pos)); }
        let mut it = parts.into_iter();
        let mut acc = it.next().unwrap();
        for p in it {
            acc = Expr::Binary { op: BinOp::Add, left: Box::new(acc), right: Box::new(p), pos };
        }
        Ok(acc)
    }

    fn paren_or_lambda(&mut self) -> Result<Expr, NebError> {
        // try lambda: (params) => body
        if let Some(lam) = self.try_parse_lambda()? { return Ok(lam); }
        // grouping / tupla: `(a, b, ...)` vira lista (representação única)
        let p=self.peek_pos(); self.advance(); // (
        self.eat_newlines();
        let first = self.expr()?;
        self.eat_newlines();
        if matches!(self.peek(), TokKind::Comma) {
            let mut itens = vec![first];
            while matches!(self.peek(), TokKind::Comma) {
                self.advance();
                self.eat_newlines();
                if matches!(self.peek(), TokKind::RParen) { break; }
                itens.push(self.expr()?);
                self.eat_newlines();
            }
            if !matches!(self.peek(), TokKind::RParen) { return Err(self.err("Esperava-se ')'")); }
            self.advance();
            return Ok(Expr::List(itens, p));
        }
        if !matches!(self.peek(), TokKind::RParen) { return Err(self.err("Esperava-se ')'")); }
        self.advance();
        Ok(first)
    }

    fn try_parse_lambda(&mut self) -> Result<Option<Expr>, NebError> {
        // lookahead: ( [ident (, ident)*] ) =>
        let save = self.i;
        if !matches!(self.peek(), TokKind::LParen) { return Ok(None); }
        let p = self.peek_pos();
        self.advance(); // (
        self.eat_newlines();
        let mut params: Vec<String> = Vec::new();
        let mut param_types: Vec<Option<String>> = Vec::new();
        let mut defaults: Vec<Option<Expr>> = Vec::new();
        let mut ok = true;
        if matches!(self.peek(), TokKind::RParen) {
            self.advance();
        } else {
            loop {
                self.eat_newlines();
                let mut variadic = false;
                if matches!(self.peek(), TokKind::Dot) {
                    let sv = self.i;
                    self.advance();
                    if matches!(self.peek(), TokKind::Dot) {
                        self.advance();
                        if matches!(self.peek(), TokKind::Dot) { self.advance(); variadic = true; }
                    }
                    if !variadic { self.i = sv; }
                }
                match self.peek().clone() {
                    TokKind::Ident(s) => { params.push(s); self.advance(); }
                    _ => { ok=false; break; }
                }
                let ty = if matches!(self.peek(), TokKind::Colon) { self.parse_type_annotation() } else { None };
                let variadic = variadic || ty.as_deref().map_or(false, |t| t.starts_with("..."));
                let ty = if variadic { Some(format!("...{}", ty.as_deref().unwrap_or("qualquer").trim_start_matches("..."))) } else { ty };
                let mut def = None;
                if matches!(self.peek(), TokKind::Eq) {
                    self.advance();
                    def = self.expr().ok();
                }
                param_types.push(ty);
                defaults.push(def);
                self.eat_newlines();
                if variadic && matches!(self.peek(), TokKind::Comma) { ok=false; break; }
                if matches!(self.peek(), TokKind::Comma) { self.advance(); self.eat_newlines(); continue; }
                if matches!(self.peek(), TokKind::RParen) { self.advance(); break; }
                ok=false; break;
            }
        }
        // optional return type -> tipo before =>
        if ok && matches!(self.peek(), TokKind::RArrow) {
            self.advance();
            let _ = self.collect_type();
        }
        if !ok || !matches!(self.peek(), TokKind::Arrow) {
            self.i = save;
            return Ok(None);
        }
        // it's a lambda
        self.advance(); // =>
        if matches!(self.peek(), TokKind::LBrace) {
            self.advance(); // {
            let mut body = Vec::new();
            self.eat_newlines();
            while !matches!(self.peek(), TokKind::RBrace | TokKind::Eof) {
                body.push(self.statement()?);
                self.eat_newlines();
            }
            if !matches!(self.peek(), TokKind::RBrace) { return Err(self.err("Esperava-se '}' na lambda")); }
            self.advance();
            return Ok(Some(Expr::Lambda { params, param_types, defaults, body: Box::new(Stmt::Block(body)), is_expr: false, pos: p }));
        } else {
            let e = self.expr()?;
            return Ok(Some(Expr::Lambda { params, param_types, defaults, body: Box::new(Stmt::Return(Some(e), p)), is_expr: true, pos: p }));
        }
    }
}
