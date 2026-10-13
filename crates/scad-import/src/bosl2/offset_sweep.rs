use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::{Env, Value};

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let _ = (ev, args, children, env);
    Err(crate::builtins::unsupported_module(name, pos))
}

pub(crate) fn call_function(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    pos: Pos,
    env: &Env,
) -> Result<Value, Diag> {
    let _ = (ev, args, env);
    Err(Diag::eval(
        pos,
        format!("`{name}()` is a BOSL2 function the importer does not implement yet"),
    ))
}
