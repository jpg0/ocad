use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use kernel_host::geometry::SpineCurve;

use crate::ast::{Expr, Param};
use crate::shape::Shape;

const MAX_RANGE_LEN: f64 = 5_000_000.0;

#[derive(Clone)]
pub enum Value {
    Undef,
    Num(f64),
    Bool(bool),
    Str(Rc<str>),
    List(Rc<Vec<Value>>),
    Range { start: f64, step: f64, end: f64 },
    Function(Rc<Closure>),
    Vnf(Rc<VnfValue>),
    Path(Rc<PathValue>),
}

pub struct VnfValue {
    pub list: Value,
    pub shape: Option<Shape>,
}

pub struct PathValue {
    pub list: Value,
    pub shape: Option<Shape>,
    pub curve: Option<SpineCurve>,
}

pub struct Closure {
    pub params: Vec<Param>,
    pub body: Expr,
    pub env: Env,
}

impl std::fmt::Debug for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display())
    }
}

impl Value {
    pub fn list(items: Vec<Value>) -> Value {
        Value::List(Rc::new(items))
    }

    pub fn num(n: f64) -> Value {
        Value::Num(n)
    }

    pub fn vnf(list: Value, shape: Option<Shape>) -> Value {
        Value::Vnf(Rc::new(VnfValue { list, shape }))
    }

    pub fn as_vnf(&self) -> Option<&VnfValue> {
        match self {
            Value::Vnf(v) => Some(v),
            _ => None,
        }
    }

    pub fn path(list: Value, shape: Option<Shape>, curve: Option<SpineCurve>) -> Value {
        Value::Path(Rc::new(PathValue { list, shape, curve }))
    }

    pub fn as_path(&self) -> Option<&PathValue> {
        match self {
            Value::Path(p) => Some(p),
            _ => None,
        }
    }

    pub fn truthy(&self) -> bool {
        match self {
            Value::Undef => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0,
            _ => true,
        }
    }

    pub fn is_undef(&self) -> bool {
        matches!(self, Value::Undef)
    }

    pub fn as_num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn strict_num(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn len(&self) -> Option<usize> {
        match self {
            Value::List(items) => Some(items.len()),
            Value::Str(s) => Some(s.chars().count()),
            Value::Range { .. } => self.as_list().map(|l| l.len()),
            Value::Vnf(_) => Some(2),
            Value::Path(p) => p.list.len(),
            _ => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len().is_none_or(|n| n == 0)
    }

    pub fn as_list(&self) -> Option<Vec<Value>> {
        match self {
            Value::List(items) => Some((**items).clone()),
            Value::Range { start, step, end } => Some(range_values(*start, *step, *end)),
            Value::Vnf(v) => v.list.as_list(),
            Value::Path(p) => p.list.as_list(),
            Value::Num(_) | Value::Bool(_) | Value::Str(_) | Value::Undef | Value::Function(_) => {
                None
            }
        }
    }

    pub fn as_vec3(&self, allow_scalar: bool) -> Result<[f64; 3], String> {
        match self {
            Value::List(items) if items.len() == 3 => {
                let mut out = [0.0; 3];
                for (i, it) in items.iter().enumerate() {
                    out[i] = it
                        .as_num()
                        .ok_or_else(|| format!("vector component {i} is not a number"))?;
                }
                Ok(out)
            }
            Value::Num(n) if allow_scalar => Ok([*n, *n, *n]),
            Value::Bool(_) if allow_scalar => {
                let n = self.as_num().unwrap();
                Ok([n, n, n])
            }
            Value::List(items) => Err(format!("expected a 3-vector, got {} elements", items.len())),
            other => Err(format!("expected a 3-vector, got {}", other.type_name())),
        }
    }

    pub fn as_vec2(&self, allow_scalar: bool) -> Result<[f64; 2], String> {
        match self {
            Value::List(items) if items.len() == 2 => {
                let mut out = [0.0; 2];
                for (i, it) in items.iter().enumerate() {
                    out[i] = it
                        .as_num()
                        .ok_or_else(|| format!("vector component {i} is not a number"))?;
                }
                Ok(out)
            }
            Value::Num(n) if allow_scalar => Ok([*n, *n]),
            Value::Bool(_) if allow_scalar => {
                let n = self.as_num().unwrap();
                Ok([n, n])
            }
            Value::List(items) => Err(format!("expected a 2-vector, got {} elements", items.len())),
            other => Err(format!("expected a 2-vector, got {}", other.type_name())),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Undef => "undef",
            Value::Num(_) => "number",
            Value::Bool(_) => "boolean",
            Value::Str(_) => "string",
            Value::List(_) => "list",
            Value::Range { .. } => "range",
            Value::Function(_) => "function",
            Value::Vnf(_) => "list",
            Value::Path(_) => "list",
        }
    }

    pub fn display(&self) -> String {
        match self {
            Value::Undef => "undef".to_string(),
            Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Value::Num(n) => num_str(*n),
            Value::Str(s) => (**s).to_string(),
            Value::Function(_) => "function".to_string(),
            Value::List(items) => {
                let inner: Vec<String> = items.iter().map(Value::display).collect();
                format!("[{}]", inner.join(", "))
            }
            Value::Range { start, step, end } => {
                let items = range_values(*start, *step, *end);
                let inner: Vec<String> = items.iter().map(Value::display).collect();
                format!("[{}]", inner.join(", "))
            }
            Value::Vnf(v) => v.list.display(),
            Value::Path(p) => p.list.display(),
        }
    }

    pub fn str_form(&self) -> String {
        match self {
            Value::Str(s) => (**s).to_string(),
            other => other.display(),
        }
    }
}

fn num_str(n: f64) -> String {
    if n == n.trunc() && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

pub fn range_values(start: f64, step: f64, end: f64) -> Vec<Value> {
    let mut out = Vec::new();
    if step == 0.0 {
        return out;
    }
    let count = ((end - start) / step).floor() + 1.0;
    let count = if count.is_finite() && count > 0.0 {
        count.min(MAX_RANGE_LEN) as usize
    } else {
        0
    };
    out.reserve(count.min(4096));
    for i in 0..count {
        out.push(Value::Num(start + step * i as f64));
    }
    out
}

#[derive(Clone)]
pub struct Env(Rc<EnvNode>);

struct EnvNode {
    vars: RefCell<HashMap<String, Value>>,
    parent: Option<Env>,
}

impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("<env>")
    }
}

impl Env {
    pub fn root() -> Env {
        Env(Rc::new(EnvNode {
            vars: RefCell::new(HashMap::new()),
            parent: None,
        }))
    }

    pub fn child(&self) -> Env {
        Env(Rc::new(EnvNode {
            vars: RefCell::new(HashMap::new()),
            parent: Some(self.clone()),
        }))
    }

    pub fn get(&self, name: &str) -> Option<Value> {
        if let Some(v) = self.0.vars.borrow().get(name) {
            return Some(v.clone());
        }
        self.0.parent.as_ref().and_then(|p| p.get(name))
    }

    pub fn set(&self, name: &str, value: Value) {
        self.0.vars.borrow_mut().insert(name.to_string(), value);
    }
}
