use crate::error::{NebError, Pos};

#[derive(Debug, Clone, PartialEq)]
pub enum TokKind {
    Int(i64),
    Float(f64),
    Str(String),
    InterpStr(String),
    Ident(String),
    Kw(String),
    Plus, Minus, Star, Slash, Percent, Caret,
    Eq, EqEq, BangEq, Lt, Gt, LtEq, GtEq,
    Arrow,
    RArrow,
    LParen, RParen, LBrace, RBrace, LBracket, RBracket,
    Comma, Colon, Dot, Question, Newline, Eof,
    PlusEq, MinusEq, StarEq, SlashEq, PercentEq, PlusPlus, MinusMinus,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokKind,
    pub pos_start: Pos,
    pub pos_end: Pos,
}

impl Token {
    pub fn new(kind: TokKind, start: Pos, end: Pos) -> Self { Self { kind, pos_start: start, pos_end: end } }
}

fn is_ident_start(c: char) -> bool { c.is_alphabetic() || c == '_' }
fn is_ident_cont(c: char) -> bool { c.is_alphanumeric() || c == '_' }

fn keyword(s: &str) -> bool {
    matches!(s,
        "declarar" | "constante" | "assim" | "também" | "como" | "ou" | "e" | "função" | "funcao"
        | "construtor" | "retornar" | "classe" | "extende" | "usando" | "verdadeiro" | "falso"
        | "nulo" | "não" | "nao" | "continuar" | "parar" | "quebrar" | "importar" | "de"
        | "tentar" | "capturar" | "caso" | "super" | "comparar" | "outro" | "privada" | "se"
        | "então" | "entao" | "senão" | "senao" | "fim" | "enquanto" | "faça" | "faca" | "para"
        | "cada" | "em" | "mudando" | "até" | "ate" | "igual" | "mas" | "conferir" | "levantar"
        | "detalhes" | "caminhando" | "enum" | "estático" | "estatico"
    )
}

pub struct Lexer<'a> {
    file: &'a str,
    src: Vec<char>,
    i: usize,
    line: usize,
    col: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(file: &'a str, src: &'a str) -> Self {
        Self { file, src: src.chars().collect(), i: 0, line: 1, col: 1 }
    }

    /// Lexer começando numa posição arbitrária (sub-parse de interpolações:
    /// posições dos nós internos precisam ser únicas — o resolver chaveia por Pos).
    pub fn new_at(file: &'a str, src: &'a str, line: usize, col: usize) -> Self {
        Self { file, src: src.chars().collect(), i: 0, line, col }
    }

    fn pos(&self) -> Pos { Pos::new(self.line, self.col) }
    fn peek(&self) -> Option<char> { self.src.get(self.i).copied() }
    fn peek2(&self) -> Option<char> { self.src.get(self.i + 1).copied() }
    fn peek_at(&self, n: usize) -> Option<char> { self.src.get(self.i + n).copied() }
    fn advance(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.i += 1;
        if c == '\n' { self.line += 1; self.col = 1; } else { self.col += 1; }
        Some(c)
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, NebError> {
        let mut out = Vec::new();
        if self.peek() == Some('\u{FEFF}') { self.advance(); }
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\r' => { self.advance(); }
                '\n' | ';' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Newline, p, self.pos())); }
                '#' => { while let Some(ch) = self.peek() { if ch == '\n' { break; } self.advance(); } }
                '+' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::PlusEq, p, self.pos())); } else if self.peek() == Some('+') { self.advance(); out.push(Token::new(TokKind::PlusPlus, p, self.pos())); } else { out.push(Token::new(TokKind::Plus, p, self.pos())); } }
                '-' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::MinusEq, p, self.pos())); } else if self.peek() == Some('>') { self.advance(); out.push(Token::new(TokKind::RArrow, p, self.pos())); } else if self.peek() == Some('-') { self.advance(); out.push(Token::new(TokKind::MinusMinus, p, self.pos())); } else { out.push(Token::new(TokKind::Minus, p, self.pos())); } }
                '*' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::StarEq, p, self.pos())); } else { out.push(Token::new(TokKind::Star, p, self.pos())); } }
                '/' => {
                    let p = self.pos(); self.advance();
                    if self.peek() == Some('/') { while let Some(ch) = self.peek() { if ch == '\n' { break; } self.advance(); } }
                    else if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::SlashEq, p, self.pos())); }
                    else { out.push(Token::new(TokKind::Slash, p, self.pos())); }
                }
                '%' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::PercentEq, p, self.pos())); } else { out.push(Token::new(TokKind::Percent, p, self.pos())); } }
                '^' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Caret, p, self.pos())); }
                '(' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::LParen, p, self.pos())); }
                ')' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::RParen, p, self.pos())); }
                '{' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::LBrace, p, self.pos())); }
                '}' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::RBrace, p, self.pos())); }
                '[' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::LBracket, p, self.pos())); }
                ']' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::RBracket, p, self.pos())); }
                ',' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Comma, p, self.pos())); }
                ':' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Colon, p, self.pos())); }
                '.' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Dot, p, self.pos())); }
                '?' => { let p = self.pos(); self.advance(); out.push(Token::new(TokKind::Question, p, self.pos())); }
                '=' => {
                    let p = self.pos(); self.advance();
                    match self.peek() {
                        Some('=') => { self.advance(); out.push(Token::new(TokKind::EqEq, p, self.pos())); }
                        Some('>') => { self.advance(); out.push(Token::new(TokKind::Arrow, p, self.pos())); }
                        _ => out.push(Token::new(TokKind::Eq, p, self.pos())),
                    }
                }
                '!' => {
                    let p = self.pos(); self.advance();
                    if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::BangEq, p, self.pos())); }
                    else { return Err(NebError::syntax("Esperava-se '=' depois de '!'", self.file, Some(p))); }
                }
                '<' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::LtEq, p, self.pos())); } else { out.push(Token::new(TokKind::Lt, p, self.pos())); } }
                '>' => { let p = self.pos(); self.advance(); if self.peek() == Some('=') { self.advance(); out.push(Token::new(TokKind::GtEq, p, self.pos())); } else { out.push(Token::new(TokKind::Gt, p, self.pos())); } }
                '"' => {
                    // """...""" é comentário de bloco (não emite token)
                    if self.peek2() == Some('"') && self.peek_at(2) == Some('"') {
                        self.block_comment()?;
                    } else {
                        out.push(self.string()?);
                    }
                }
                _ if c.is_ascii_digit() => out.push(self.number()?),
                _ if is_ident_start(c) => out.push(self.ident()?),
                _ => { let p = self.pos(); return Err(NebError::syntax(format!("Caractere inesperado '{}'", c), self.file, Some(p))); }
            }
        }
        out.push(Token::new(TokKind::Eof, self.pos(), self.pos()));
        Ok(out)
    }

    /// Consome um comentário de bloco `"""..."""` (sem escapes; fecha no
    /// primeiro `"""`). Erro se não fechar até o fim da entrada.
    fn block_comment(&mut self) -> Result<(), NebError> {
        let p = self.pos();
        self.advance(); self.advance(); self.advance(); // aspas de abertura
        while let Some(c) = self.peek() {
            if c == '"' && self.peek2() == Some('"') && self.peek_at(2) == Some('"') {
                self.advance(); self.advance(); self.advance();
                return Ok(());
            }
            self.advance();
        }
        Err(NebError::syntax("Comentário de bloco não fechado (esperava-se '\"\"\"')", self.file, Some(p)))
    }

    fn number(&mut self) -> Result<Token, NebError> {
        let p = self.pos(); let mut s = String::new(); let mut dot = false;
        while let Some(c) = self.peek() {
            if c == '.' {
                if dot { break; }
                if !self.peek2().map(|d| d.is_ascii_digit()).unwrap_or(false) { break; }
                dot = true; s.push(c); self.advance();
            } else if c.is_ascii_digit() { s.push(c); self.advance(); }
            else { break; }
        }
        if dot { Ok(Token::new(TokKind::Float(s.parse().unwrap_or(0.0)), p, self.pos())) }
        else { Ok(Token::new(TokKind::Int(s.parse().unwrap_or(0)), p, self.pos())) }
    }

    fn ident(&mut self) -> Result<Token, NebError> {
        let p = self.pos(); let mut s = String::new();
        while let Some(c) = self.peek() { if is_ident_cont(c) { s.push(c); self.advance(); } else { break; } }
        if keyword(&s) { Ok(Token::new(TokKind::Kw(s), p, self.pos())) }
        else { Ok(Token::new(TokKind::Ident(s), p, self.pos())) }
    }

    fn string(&mut self) -> Result<Token, NebError> {
        let p = self.pos(); self.advance();
        let mut out = String::new();
        let mut has_interp = false;
        while let Some(c) = self.peek() {
            self.advance();
            match c {
                '"' => {
                    if has_interp { return Ok(Token::new(TokKind::InterpStr(out), p, self.pos())); }
                    return Ok(Token::new(TokKind::Str(out), p, self.pos()));
                }
                '\\' => {
                    let Some(n) = self.peek() else { break; };
                    self.advance();
                    let ch = match n { 'n' => '\n', 't' => '\t', 'r' => '\r', '"' => '"', '\\' => '\\', '$' => '$', other => other };
                    out.push(ch);
                }
                '$' if self.peek() == Some('{') => {
                    has_interp = true;
                    out.push('$'); out.push('{');
                    self.advance();
                    let mut depth = 1i32;
                    while let Some(ch) = self.peek() {
                        self.advance();
                        out.push(ch);
                        if ch == '{' { depth += 1; }
                        else if ch == '}' { depth -= 1; if depth == 0 { break; } }
                    }
                    if depth != 0 { return Err(NebError::syntax("Interpolação não fechada", self.file, Some(p))); }
                }
                '\n' => return Err(NebError::syntax("String não fechada", self.file, Some(p))),
                _ => out.push(c),
            }
        }
        Err(NebError::syntax("String não fechada", self.file, Some(p)))
    }
}
