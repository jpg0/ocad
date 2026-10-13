use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::Env;

pub(crate) fn call(
    _ev: &mut Evaluator,
    name: &str,
    _args: &EArgs,
    _children: &[Stmt],
    pos: Pos,
    _env: &Env,
) -> Result<Option<Shape>, Diag> {
    Err(needs_parent(name, pos))
}

fn needs_parent(name: &str, pos: Pos) -> Diag {
    let verb = match name {
        "attach" => "place the child at a named anchor of the parent and orient it to the anchor",
        "position" => "translate the child to a named anchor point of the parent",
        "align" => "align the child to a face or edge of the parent",
        _ => "place the child against the parent",
    };
    Diag::eval(
        pos,
        format!(
            "`{name}()` is BOSL2's parent-relative placement and needs the parent shape, which \
             BOSL2 reads from its `$parent` state, to {verb}. The OpenSCAD importer does not track \
             a parent shape, so it refuses `{name}()` rather than inventing one"
        ),
    )
}
