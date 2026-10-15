use std::sync::atomic::{AtomicU8, Ordering};

use serde::Serialize;

use crate::ast::Pos;
use crate::diag::Diag;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Text,
    Json,
}

impl Mode {
    pub fn parse(value: &str) -> Option<Mode> {
        match value {
            "text" => Some(Mode::Text),
            "json" => Some(Mode::Json),
            _ => None,
        }
    }
}

const TEXT: u8 = 0;
const JSON: u8 = 1;

static MODE: AtomicU8 = AtomicU8::new(TEXT);

pub fn set_mode(mode: Mode) {
    MODE.store(
        match mode {
            Mode::Text => TEXT,
            Mode::Json => JSON,
        },
        Ordering::Relaxed,
    );
}

pub fn mode() -> Mode {
    if MODE.load(Ordering::Relaxed) == JSON {
        Mode::Json
    } else {
        Mode::Text
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub pos: Pos,
    pub message: String,
}

impl Warning {
    pub fn new(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            pos,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Warning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.pos, self.message)
    }
}

#[derive(Serialize)]
struct Line<'a> {
    kind: &'a str,
    phase: Option<&'a str>,
    line: Option<u32>,
    col: Option<u32>,
    message: &'a str,
}

fn present(pos: Pos) -> Option<Pos> {
    if pos.is_present() {
        Some(pos)
    } else {
        None
    }
}

fn json(kind: &str, phase: Option<&str>, pos: Option<Pos>, message: &str) -> String {
    serde_json::to_string(&Line {
        kind,
        phase,
        line: pos.map(|p| p.line),
        col: pos.map(|p| p.col),
        message,
    })
    .expect("a diagnostic line is a plain JSON object")
}

pub fn emit_echo(pos: Pos, message: &str) {
    match mode() {
        Mode::Text => eprintln!("ECHO: {message}"),
        Mode::Json => eprintln!("{}", json("echo", None, present(pos), message)),
    }
}

pub fn emit_warning(warning: &Warning) {
    match mode() {
        Mode::Text => match present(warning.pos) {
            Some(pos) => eprintln!("scad-import: warning: {pos}: {}", warning.message),
            None => eprintln!("scad-import: warning: {}", warning.message),
        },
        Mode::Json => eprintln!(
            "{}",
            json("warning", None, present(warning.pos), &warning.message)
        ),
    }
}

pub fn emit_error(diag: &Diag) {
    match mode() {
        Mode::Text => eprintln!("scad-import: {diag}"),
        Mode::Json => eprintln!(
            "{}",
            json(
                "error",
                Some(diag.phase.as_str()),
                present(diag.pos),
                &diag.message
            )
        ),
    }
}
