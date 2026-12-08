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
    /// Texto da linha do erro, para o trecho com marcador (Stage 7).
    pub source_line: Option<String>,
}

impl NebError {
    pub fn new(name: &str, details: impl Into<String>, file: &str, pos: Option<Pos>) -> Self {
        Self { name: name.to_string(), details: details.into(), file: file.to_string(), pos, source_line: None }
    }

    /// Anexa o texto da linha do erro (se houver posição) para exibição com marcador.
    pub fn with_snippet(mut self, source: &str) -> Self {
        if self.source_line.is_none() {
            if let Some(p) = self.pos {
                if p.line >= 1 {
                    if let Some(line) = source.lines().nth(p.line - 1) {
                        self.source_line = Some(line.to_string());
                    }
                }
            }
        }
        self
    }

    /// Comprimento do sublinhado: a palavra (identificador/número) sob a coluna, mínimo 1.
    fn underline_len(&self) -> usize {
        let Some(line) = &self.source_line else { return 1 };
        let Some(p) = self.pos else { return 1 };
        let chars: Vec<char> = line.chars().collect();
        let start = p.col.saturating_sub(1);
        let mut n = 0usize;
        let mut i = start;
        while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
            n += 1;
            i += 1;
        }
        if n == 0 { 1 } else { n }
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
            write!(f, "{}: {}\n  Arquivo {}, linha {}, coluna {}", self.name, self.details, self.file, p.line, p.col)?;
            if let Some(line) = &self.source_line {
                let indent = " ".repeat(p.col.saturating_sub(1));
                let carets = "^".repeat(self.underline_len());
                write!(f, "\n  {}\n  {}{}", line, indent, carets)?;
            }
            Ok(())
        } else {
            write!(f, "{}: {}\n  Arquivo {}", self.name, self.details, self.file)
        }
    }
}

impl std::error::Error for NebError {}
