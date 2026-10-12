//! Diagnostics: a conversion that cannot continue reports *where* and *what*,
//! with a phase, so the Shell and the CLI can render it uniformly (mirroring the
//! Engine's `{ok:false, phase, message}` diagnostics).

use crate::ast::Pos;

/// Which stage produced a diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Tokenizing or parsing the `.scad` source.
    Parse,
    /// Evaluating the parsed program (including resolving `include`/`use`).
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

/// A single, positional failure. The importer stops at the first one: a
/// half-converted model would be worse than none.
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
