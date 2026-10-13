use crate::ast::Pos;
use crate::diag::Diag;
use crate::eval::EArgs;
use crate::shape::Shape;

pub(crate) fn polyhedron(args: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
    let _ = args;
    Err(Diag::eval(
        pos,
        "`polyhedron()` is not supported by the OpenSCAD importer yet",
    ))
}
