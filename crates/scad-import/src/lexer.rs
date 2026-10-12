//! Tokenizer for OpenSCAD source.
//!
//! The only wrinkle is `include <path>` / `use <path>`: the angle-bracketed
//! filename is not a normal token, so the lexer recognises those two keywords
//! and reads the path itself, emitting [`Tok::Include`] / [`Tok::Use`].

use crate::ast::Pos;
use crate::diag::Diag;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Num(f64),
    Str(String),
    /// `include <file>` — the payload is the file path.
    Include(String),
    /// `use <file>` — the payload is the file path.
    Use(String),

    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semi,
    Colon,
    Question,

    Assign,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    EqEq,
    BangEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Hash,
}

impl Tok {
    /// A short human name, for "expected X, found Y" messages.
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Num(n) => format!("`{n}`"),
            Tok::Str(_) => "a string".to_string(),
            Tok::Include(_) => "an `include`".to_string(),
            Tok::Use(_) => "a `use`".to_string(),
            Tok::LParen => "`(`".to_string(),
            Tok::RParen => "`)`".to_string(),
            Tok::LBracket => "`[`".to_string(),
            Tok::RBracket => "`]`".to_string(),
            Tok::LBrace => "`{`".to_string(),
            Tok::RBrace => "`}`".to_string(),
            Tok::Comma => "`,`".to_string(),
            Tok::Semi => "`;`".to_string(),
            Tok::Colon => "`:`".to_string(),
            Tok::Question => "`?`".to_string(),
            Tok::Assign => "`=`".to_string(),
            Tok::Plus => "`+`".to_string(),
            Tok::Minus => "`-`".to_string(),
            Tok::Star => "`*`".to_string(),
            Tok::Slash => "`/`".to_string(),
            Tok::Percent => "`%`".to_string(),
            Tok::Caret => "`^`".to_string(),
            Tok::EqEq => "`==`".to_string(),
            Tok::BangEq => "`!=`".to_string(),
            Tok::Lt => "`<`".to_string(),
            Tok::Le => "`<=`".to_string(),
            Tok::Gt => "`>`".to_string(),
            Tok::Ge => "`>=`".to_string(),
            Tok::AndAnd => "`&&`".to_string(),
            Tok::OrOr => "`||`".to_string(),
            Tok::Bang => "`!`".to_string(),
            Tok::Hash => "`#`".to_string(),
        }
    }
}

pub struct Lexer {
    chars: Vec<char>,
    i: usize,
    line: u32,
    col: u32,
}

impl Lexer {
    pub fn new(src: &str) -> Self {
        Self {
            chars: src.chars().collect(),
            i: 0,
            line: 1,
            col: 1,
        }
    }

    fn pos(&self) -> Pos {
        Pos {
            line: self.line,
            col: self.col,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn peek_at(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.i + ahead).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.chars.get(self.i).copied()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(c)
    }

    /// Skip whitespace and `//` / `/* */` comments.
    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    self.bump();
                    self.bump();
                    while self.peek().is_some() {
                        if self.peek() == Some('*') && self.peek_at(1) == Some('/') {
                            self.bump();
                            self.bump();
                            break;
                        }
                        self.bump();
                    }
                }
                _ => break,
            }
        }
    }

    /// The next token, or `None` at end of input.
    pub fn next_token(&mut self) -> Result<Option<(Tok, Pos)>, Diag> {
        self.skip_trivia();
        let pos = self.pos();
        let Some(c) = self.peek() else {
            return Ok(None);
        };

        // Identifiers and keywords (special variables begin with `$`).
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let ident = self.read_ident();
            if ident == "include" || ident == "use" {
                if let Some(path) = self.try_read_include_path()? {
                    let tok = if ident == "include" {
                        Tok::Include(path)
                    } else {
                        Tok::Use(path)
                    };
                    return Ok(Some((tok, pos)));
                }
            }
            return Ok(Some((Tok::Ident(ident), pos)));
        }

        // Numbers (a leading `.` is also a number if followed by a digit).
        if c.is_ascii_digit() || (c == '.' && self.peek_at(1).is_some_and(|d| d.is_ascii_digit())) {
            let n = self.read_number(pos)?;
            return Ok(Some((Tok::Num(n), pos)));
        }

        if c == '"' {
            let s = self.read_string(pos)?;
            return Ok(Some((Tok::Str(s), pos)));
        }

        // Operators and punctuation. Two-character forms first.
        self.bump();
        let tok = match c {
            '(' => Tok::LParen,
            ')' => Tok::RParen,
            '[' => Tok::LBracket,
            ']' => Tok::RBracket,
            '{' => Tok::LBrace,
            '}' => Tok::RBrace,
            ',' => Tok::Comma,
            ';' => Tok::Semi,
            ':' => Tok::Colon,
            '?' => Tok::Question,
            '#' => Tok::Hash,
            '+' => Tok::Plus,
            '-' => Tok::Minus,
            '*' => Tok::Star,
            '/' => Tok::Slash,
            '%' => Tok::Percent,
            '^' => Tok::Caret,
            '=' => {
                if self.peek() == Some('=') {
                    self.bump();
                    Tok::EqEq
                } else {
                    Tok::Assign
                }
            }
            '!' => {
                if self.peek() == Some('=') {
                    self.bump();
                    Tok::BangEq
                } else {
                    Tok::Bang
                }
            }
            '<' => {
                if self.peek() == Some('=') {
                    self.bump();
                    Tok::Le
                } else {
                    Tok::Lt
                }
            }
            '>' => {
                if self.peek() == Some('=') {
                    self.bump();
                    Tok::Ge
                } else {
                    Tok::Gt
                }
            }
            '&' => {
                if self.peek() == Some('&') {
                    self.bump();
                    Tok::AndAnd
                } else {
                    return Err(Diag::parse(pos, "unexpected `&` (did you mean `&&`?)"));
                }
            }
            '|' => {
                if self.peek() == Some('|') {
                    self.bump();
                    Tok::OrOr
                } else {
                    return Err(Diag::parse(pos, "unexpected `|` (did you mean `||`?)"));
                }
            }
            other => {
                return Err(Diag::parse(pos, format!("unexpected character `{other}`")));
            }
        };
        Ok(Some((tok, pos)))
    }

    fn read_ident(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' || c == '$' {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        s
    }

    /// After an `include`/`use` keyword, read `<path>` or `"path"` if that is
    /// what follows; otherwise leave the stream untouched.
    fn try_read_include_path(&mut self) -> Result<Option<String>, Diag> {
        // Save state so we can backtrack when this is not actually an include.
        let (i, line, col) = (self.i, self.line, self.col);
        self.skip_trivia();
        match self.peek() {
            Some('<') => {
                self.bump();
                let mut path = String::new();
                loop {
                    match self.peek() {
                        Some('>') => {
                            self.bump();
                            return Ok(Some(path.trim().to_string()));
                        }
                        Some(c) => {
                            path.push(c);
                            self.bump();
                        }
                        None => {
                            return Err(Diag::parse(
                                self.pos(),
                                "unterminated `include`/`use` path (missing `>`)",
                            ))
                        }
                    }
                }
            }
            Some('"') => {
                let pos = self.pos();
                let path = self.read_string(pos)?;
                return Ok(Some(path));
            }
            _ => {
                self.i = i;
                self.line = line;
                self.col = col;
                Ok(None)
            }
        }
    }

    fn read_number(&mut self, pos: Pos) -> Result<f64, Diag> {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() || c == '.' {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        // Exponent.
        if matches!(self.peek(), Some('e') | Some('E')) {
            s.push(self.bump().unwrap());
            if matches!(self.peek(), Some('+') | Some('-')) {
                s.push(self.bump().unwrap());
            }
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    s.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
        }
        s.parse::<f64>()
            .map_err(|_| Diag::parse(pos, format!("invalid number `{s}`")))
    }

    fn read_string(&mut self, pos: Pos) -> Result<String, Diag> {
        // The opening quote.
        self.bump();
        let mut s = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(s),
                Some('\\') => match self.bump() {
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some('r') => s.push('\r'),
                    Some('"') => s.push('"'),
                    Some('\\') => s.push('\\'),
                    Some('u') => {
                        // \uXXXX
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(c) = self.bump() {
                                hex.push(c);
                            }
                        }
                        if let Ok(n) = u32::from_str_radix(&hex, 16) {
                            if let Some(c) = char::from_u32(n) {
                                s.push(c);
                            }
                        }
                    }
                    Some(other) => {
                        s.push('\\');
                        s.push(other);
                    }
                    None => return Err(Diag::parse(pos, "unterminated string")),
                },
                Some(c) => s.push(c),
                None => return Err(Diag::parse(pos, "unterminated string")),
            }
        }
    }
}
