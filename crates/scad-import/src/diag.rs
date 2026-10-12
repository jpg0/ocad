use crate::ast::Pos;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Parse,
    Eval,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Parse => "parse",
            Phase::Eval => "eval",
        }
    }
}

impl std::fmt::Display for Phase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    pub phase: Phase,
    pub pos: Pos,
    pub message: String,
}

impl Diag {
    pub fn parse(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            phase: Phase::Parse,
            pos,
            message: message.into(),
        }
    }

    pub fn eval(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            phase: Phase::Eval,
            pos,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Diag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} error at {}: {}", self.phase, self.pos, self.message)
    }
}

impl std::error::Error for Diag {}
