use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pos {
    pub line: usize, // 1-based
    pub col: usize,  // 1-based
}

impl Pos {
    pub fn new(line: usize, col: usize) -> Self { Self { line, col } }
}

#[derive(Debug, Clone)]
pub struct NebError {
    pub name: String,
    pub details: String,
    pub file: String,
    pub pos: Option<Pos>,
}

impl NebError {
    pub fn new(name: &str, details: impl Into<String>, file: &str, pos: Option<Pos>) -> Self {
        Self { name: name.to_string(), details: details.into(), file: file.to_string(), pos }
    }
    pub fn syntax(details: impl Into<String>, file: &str, pos: Option<Pos>) -> Self {
        Self::new("Erro de Sintaxe", details, file, pos)
    }
    pub fn runtime(details: impl Into<String>, file: &str, pos: Option<Pos>) -> Self {
        Self::new("Erro em Tempo de Execução", details, file, pos)
    }
    pub fn name_err(details: impl Into<String>, file: &str, pos: Option<Pos>) -> Self {
        Self::new("Erro de Nome", details, file, pos)
    }
}

impl fmt::Display for NebError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(p) = self.pos {
            write!(f, "{}: {}\n  Arquivo {}, linha {}, coluna {}", self.name, self.details, self.file, p.line, p.col)
        } else {
            write!(f, "{}: {}\n  Arquivo {}", self.name, self.details, self.file)
        }
    }
}

impl std::error::Error for NebError {}
