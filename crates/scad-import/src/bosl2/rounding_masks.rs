use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::Env;

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let _ = (ev, args, children, env);
    match name {
        "diff" => Err(diff_refusal(pos)),
        "edge_mask" => Err(edge_mask_refusal(pos)),
        "rounding_edge_mask" => Err(rounding_edge_mask_refusal(pos)),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 rounding mask the importer handles"),
        )),
    }
}

fn diff_refusal(pos: Pos) -> Diag {
    Diag::eval(
        pos,
        "`diff()` is BOSL2's mask-aware `difference()`: it subtracts the children tagged `remove` \
         (the masks `edge_mask()` places on the enclosing shape) from the rest and unions the \
         `keep`-tagged ones. The importer does not track BOSL2's tags, which come from `tag()`, \
         `default_tag()`, `edge_mask()` or a `$tag` binding anywhere a child can reach, so it \
         cannot tell which children are subtracted. The tag-free case is not a difference at all: \
         `diff()` whose children carry no tag renders the plain union of its children. The importer \
         refuses `diff()` rather than union or difference the wrong children",
    )
}

fn edge_mask_refusal(pos: Pos) -> Diag {
    Diag::eval(
        pos,
        "`edge_mask()` attaches a mask to the named edges of the *enclosing* shape: BOSL2 resolves \
         the parent's size and edge anchors from `$parent_geom`, hands the mask \
         `$edge_length`/`$edge_angle`, and tags it `remove` for `diff()`. The importer tracks no \
         parent or tag state, the same reason `attach()`, `position()` and `align()` are refused. \
         Selecting which edges of a shape are rounded or chamfered also needs an edge selection the \
         Geometry tree cannot express: `Op::EdgeBlend` blends every edge of its child. The importer \
         refuses it rather than mask the wrong edges",
    )
}

fn rounding_edge_mask_refusal(pos: Pos) -> Diag {
    Diag::eval(
        pos,
        "`rounding_edge_mask()` is the mask itself: BOSL2 builds it as a VNF \
         (`vnf_vertex_array`, emitted as `polyhedron(points, faces)`) whose size comes from \
         `$edge_length` and `$edge_angle`, and the importer does not reproduce that mesh. The mask \
         is also placed only by `edge_mask()`, which needs the enclosing shape's geometry. The \
         importer refuses it rather than guess the rounding",
    )
}
