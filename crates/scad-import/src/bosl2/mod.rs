mod attachments;
mod partitions;
mod shapes2d;
mod shapes3d;
mod transforms;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::Env;

pub(crate) fn is_bosl2(name: &str) -> bool {
    matches!(
        name,
        "up" | "down"
            | "left"
            | "right"
            | "fwd"
            | "back"
            | "xrot"
            | "yrot"
            | "zrot"
            | "rot"
            | "zmove"
            | "zscale"
            | "skew"
            | "rect"
            | "ring"
            | "ellipse"
            | "arc"
            | "round_corners"
            | "os_circle"
            | "cuboid"
            | "cyl"
            | "tube"
            | "wedge"
            | "pie_slice"
            | "attach"
            | "align"
            | "position"
            | "top_half"
            | "bottom_half"
            | "grid_copies"
            | "yflip_copy"
    )
}

pub(crate) fn call_module(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "up" | "down" | "left" | "right" | "fwd" | "back" | "xrot" | "yrot" | "zrot" | "rot"
        | "zmove" | "zscale" | "skew" => transforms::call(ev, name, args, children, pos, env),
        "rect" | "ring" | "ellipse" | "arc" | "round_corners" | "os_circle" => {
            shapes2d::call(ev, name, args, children, pos, env)
        }
        "cuboid" | "cyl" | "tube" | "wedge" | "pie_slice" => {
            shapes3d::call(ev, name, args, children, pos, env)
        }
        "attach" | "align" | "position" => attachments::call(ev, name, args, children, pos, env),
        "top_half" | "bottom_half" | "grid_copies" | "yflip_copy" => {
            partitions::call(ev, name, args, children, pos, env)
        }
        _ => Err(crate::builtins::unsupported_module(name, pos)),
    }
}
