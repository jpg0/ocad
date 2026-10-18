pub(crate) mod attachments;
mod offset_sweep;
mod partitions;
mod path_sweep;
mod rounding_masks;
mod shapes2d;
pub(crate) mod shapes3d;
mod stroke;
mod tags;
mod threading;
mod transforms;
mod vnf;
mod vnf_bend;
mod vnf_cyl;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::{Env, Value};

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
            | "text3d"
            | "attach"
            | "align"
            | "position"
            | "attachable"
            | "trapezoidal_threaded_rod"
            | "threaded_rod"
            | "thread_helix"
            | "top_half"
            | "bottom_half"
            | "grid_copies"
            | "yflip_copy"
            | "path_sweep"
            | "offset_sweep"
            | "offset_stroke"
            | "stroke"
            | "tag"
            | "tag_this"
            | "default_tag"
            | "force_tag"
            | "diff"
            | "hide"
            | "show_only"
            | "show_all"
            | "show_int"
            | "edge_mask"
            | "rounding_edge_mask"
            | "chamfer_edge_mask"
            | "vnf_polyhedron"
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
        "cuboid" | "cyl" | "tube" | "wedge" | "pie_slice" | "text3d" => {
            shapes3d::call(ev, name, args, children, pos, env)
        }
        "attach" | "align" | "position" | "attachable" => {
            attachments::call(ev, name, args, children, pos, env)
        }
        "trapezoidal_threaded_rod" | "threaded_rod" | "thread_helix" => {
            threading::call(ev, name, args, children, pos, env)
        }
        "top_half" | "bottom_half" | "grid_copies" | "yflip_copy" => {
            partitions::call(ev, name, args, children, pos, env)
        }
        "path_sweep" => path_sweep::call(ev, name, args, children, pos, env),
        "offset_sweep" | "offset_stroke" => offset_sweep::call(ev, name, args, children, pos, env),
        "stroke" => stroke::call(ev, args, children, pos, env),
        "tag" | "tag_this" | "default_tag" | "force_tag" | "diff" | "hide" | "show_only"
        | "show_all" | "show_int" => tags::call(ev, name, args, children, pos, env),
        "edge_mask" | "rounding_edge_mask" | "chamfer_edge_mask" => {
            rounding_masks::call(ev, name, args, children, pos, env)
        }
        "vnf_polyhedron" => vnf::polyhedron(args, pos),
        _ => Err(crate::builtins::unsupported_module(name, pos)),
    }
}

pub(crate) fn is_bosl2_function(name: &str) -> bool {
    matches!(
        name,
        "circle"
            | "ellipse"
            | "ring"
            | "arc"
            | "round_corners"
            | "left"
            | "right"
            | "up"
            | "down"
            | "fwd"
            | "back"
            | "zmove"
            | "sphere"
            | "os_circle"
            | "offset"
            | "top_half"
            | "bottom_half"
            | "zscale"
            | "cyl"
            | "vnf_bend"
            | "xrot"
            | "yrot"
            | "zrot"
    )
}

pub(crate) fn call_function(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    pos: Pos,
    env: &Env,
) -> Result<Value, Diag> {
    match name {
        "circle" | "ellipse" | "ring" | "arc" | "round_corners" => {
            shapes2d::call_function(ev, name, args, pos, env)
        }
        "left" | "right" | "up" | "down" | "fwd" | "back" | "zmove" | "zscale" | "xrot" | "yrot"
        | "zrot" => transforms::call_function(name, args, pos),
        "cyl" => vnf_cyl::cyl(args, pos, env),
        "vnf_bend" => vnf_bend::bend(args, pos, env),
        "top_half" | "bottom_half" => vnf::half(name, args, pos),
        "os_circle" | "offset" => offset_sweep::call_function(ev, name, args, pos, env),
        "sphere" => vnf::sphere(args, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is a BOSL2 function the importer does not implement yet"),
        )),
    }
}
