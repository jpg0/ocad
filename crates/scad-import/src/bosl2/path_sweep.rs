use kernel_host::geometry::{SweepCap, SweepSpine};

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Profile, Shape};
use crate::value::{Env, Value};

const ARGS: &[&str] = &[
    "shape",
    "path",
    "method",
    "normal",
    "closed",
    "twist",
    "twist_by_length",
    "scale",
    "scale_by_length",
    "symmetry",
    "last_normal",
    "tangent",
    "uniform",
    "relaxed",
    "caps",
    "style",
    "convexity",
    "anchor",
    "cp",
    "spin",
    "orient",
    "atype",
    "profiles",
    "width",
    "texture",
    "tex_reps",
    "tex_size",
    "tex_samples",
    "tex_inset",
    "tex_rot",
    "tex_depth",
    "tex_extra",
    "tex_skip",
];

const UNSUPPORTED: &[(&str, &str)] = &[
    (
        "normal",
        "`normal` picks the reference direction the profile is framed against",
    ),
    (
        "last_normal",
        "`last_normal` aims the last section at a given direction",
    ),
    (
        "tangent",
        "`tangent` overrides the direction of travel at each point",
    ),
    ("texture", "`texture` lays a texture over the swept surface"),
    (
        "tex_reps",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_size",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_samples",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_inset",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_rot",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_depth",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_extra",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
    (
        "tex_skip",
        "`tex_*` arguments describe a texture over the swept surface",
    ),
];

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let ctx = format!("{name}()");
    known_args(args, &ctx, pos)?;
    if args.positional.len() > ARGS.len() {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx} takes at most {} positional arguments, in BOSL2's order `shape, path, method, \
normal, closed, twist, twist_by_length, scale, scale_by_length, symmetry, last_normal, tangent, \
uniform, relaxed, caps, style, convexity, anchor, cp, spin, orient, atype, profiles, width`",
                ARGS.len()
            ),
        ));
    }
    for (arg, why) in UNSUPPORTED {
        if given(args, arg, index(arg)).is_some() {
            return Err(Diag::eval(
                pos,
                format!("{ctx}: {why}, which the importer does not build"),
            ));
        }
    }
    if let Some(v) = given(args, "method", 2) {
        match v.as_str() {
            Some("incremental") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                    "{ctx}: `method` must be \"incremental\" (BOSL2's default), got {}; the other \
methods frame the profile differently and the importer does not build them",
                    other.unwrap_or(v.type_name())
                ),
                ))
            }
        }
    }
    if let Some(v) = given(args, "style", 15) {
        match v.as_str() {
            Some("min_edge") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "{ctx}: `style` must be \"min_edge\" (BOSL2's default), got {}; the other \
styles re-triangulate the swept surface, which the Geometry tree does not carry",
                        other.unwrap_or(v.type_name())
                    ),
                ))
            }
        }
    }
    if let Some(v) = given(args, "anchor", 17) {
        match v.as_str() {
            Some("origin") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                    "{ctx}: `anchor` must be \"origin\" (BOSL2's default), got {}; another anchor \
moves the finished sweep, so wrap it in `translate()` instead",
                    other.unwrap_or(v.type_name())
                ),
                ))
            }
        }
    }
    if let Some(v) = given(args, "cp", 18) {
        match v.as_str() {
            Some("centroid") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                    "{ctx}: `cp` must be \"centroid\" (BOSL2's default), got {}; another centre \
point only moves an anchor, so wrap the sweep in `translate()` instead",
                    other.unwrap_or(v.type_name())
                ),
                ))
            }
        }
    }
    if let Some(v) = given(args, "atype", 21) {
        match v.as_str() {
            Some("hull") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                    "{ctx}: `atype` must be \"hull\" (BOSL2's default), got {}; it only sizes the \
attachment bounds of the finished sweep, which the importer does not track",
                    other.unwrap_or(v.type_name())
                ),
                ))
            }
        }
    }
    if let Some(v) = given(args, "orient", 20) {
        let up = v.as_vec3(false).ok() == Some([0.0, 0.0, 1.0]);
        if !up {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `orient` must be UP, BOSL2's default, got {}; another orientation turns \
the finished sweep, so wrap it in `rotate()` instead",
                    v.type_name()
                ),
            ));
        }
    }
    refuse_number(
        args,
        &ctx,
        pos,
        "twist",
        5,
        0.0,
        "turns the profile as it travels",
    )?;
    refuse_number(
        args,
        &ctx,
        pos,
        "scale",
        7,
        1.0,
        "grows the profile as it travels",
    )?;
    refuse_number(
        args,
        &ctx,
        pos,
        "symmetry",
        9,
        1.0,
        "shapes the twist of a closed sweep",
    )?;
    refuse_number(
        args,
        &ctx,
        pos,
        "spin",
        19,
        0.0,
        "turns the finished sweep about its axis",
    )?;
    if given(args, "uniform", 12).is_some_and(|v| !v.truthy()) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `uniform=false` spaces the tangents by segment length, and the importer \
builds only BOSL2's default uniform spacing"
            ),
        ));
    }
    if given(args, "relaxed", 13).is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `relaxed=true` leaves the supplied normals unadjusted, which needs `normal` \
and a texture; the importer builds neither"
            ),
        ));
    }
    if given(args, "profiles", 22).is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `profiles=true` strokes the moving sections instead of building the swept \
solid, which the Geometry tree cannot carry"
            ),
        ));
    }

    let shape_arg = pick(args, "shape", 0).ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx} needs `shape`, a 2D path of [x,y] points to sweep"),
        )
    })?;
    let path_arg = pick(args, "path", 1).ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx} needs `path`, the spine to sweep `shape` along"),
        )
    })?;
    let profile = match shape_arg.as_path().and_then(|p| p.shape.as_ref()) {
        Some(shape) => Profile::Shape(Box::new(shape.clone())),
        None => Profile::Points(profile_path(shape_arg, &ctx, pos)?),
    };
    let spine = match path_arg.as_path().and_then(|p| p.curve.as_ref()) {
        Some(curve) => SweepSpine::Curve(curve.clone()),
        None => SweepSpine::Points(spine_path(path_arg, &ctx, pos)?),
    };
    let closed = pick(args, "closed", 4).map(Value::truthy).unwrap_or(false);
    let caps = caps_arg(pick(args, "caps", 14), closed, &ctx, pos)?;

    let mut s = Shape::Sweep {
        profile,
        spine,
        closed,
        caps,
    };
    if let Some(c) = children_union(ev, children, env)? {
        s = s.union(c);
    }
    Ok(Some(s))
}

fn caps_arg(v: Option<&Value>, closed: bool, ctx: &str, pos: Pos) -> Result<SweepCap, Diag> {
    let cap = match v {
        None | Some(Value::Undef) => SweepCap::Flat,
        Some(Value::Bool(true)) => SweepCap::Flat,
        Some(Value::Bool(false)) => SweepCap::None,
        Some(Value::Num(n)) if n.is_finite() && *n > 0.0 => SweepCap::Rounded(*n),
        Some(Value::Num(n)) => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `caps={n}` rounds the ends inward, which the importer does not build; \
give a positive height, `true` for a flat cap, or `false` to leave the ends open"
                ),
            ))
        }
        Some(Value::List(_)) => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: a `caps` list caps each end differently, and the Geometry tree carries \
one cap for both ends; give a single value"
                ),
            ))
        }
        Some(other) => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `caps` must be `true`, `false` or a positive height, got {}",
                    other.type_name()
                ),
            ))
        }
    };
    if closed && cap != SweepCap::None {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: a closed `path` has no ends to cap, so give `caps=false`; BOSL2 refuses this \
combination too"
            ),
        ));
    }
    Ok(cap)
}

fn profile_path(v: &Value, ctx: &str, pos: Pos) -> Result<Vec<[f64; 2]>, Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `shape` must be a 2D path of [x,y] points, got {}; a shape built by a module \
such as `square()` or `circle()` is not a path, and the importer refuses to guess one",
                v.type_name()
            ),
        )
    })?;
    if items.iter().any(is_path_of_points) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `shape` is a region, a list of paths, and sweeping several profiles at once is \
a shape the Geometry tree does not carry; give one closed path"
            ),
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        out.push(
            item.as_vec2(false)
                .map_err(|e| Diag::eval(pos, format!("{ctx}: `shape` point {i}: {e}")))?,
        );
    }
    if out.len() < 3 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `shape` has {} points, and a sweep needs at least three",
                out.len()
            ),
        ));
    }
    Ok(out)
}

fn spine_path(v: &Value, ctx: &str, pos: Pos) -> Result<Vec<[f64; 3]>, Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `path` must be a 2D or 3D path of points, got {}",
                v.type_name()
            ),
        )
    })?;
    if items.iter().any(is_path_of_points) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `path` is a region, a list of paths, and the importer sweeps along one spine; \
give one path"
            ),
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if let Ok(p) = item.as_vec3(false) {
            out.push(p);
            continue;
        }
        let p = item
            .as_vec2(false)
            .map_err(|e| Diag::eval(pos, format!("{ctx}: `path` point {i}: {e}")))?;
        out.push([p[0], p[1], 0.0]);
    }
    if out.len() < 2 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `path` has {} points, and a sweep needs at least two",
                out.len()
            ),
        ));
    }
    Ok(out)
}

fn is_path_of_points(item: &Value) -> bool {
    match item {
        Value::List(inner) => inner.iter().any(|i| matches!(i, Value::List(_))),
        _ => false,
    }
}

fn refuse_number(
    args: &EArgs,
    ctx: &str,
    pos: Pos,
    name: &str,
    idx: usize,
    default: f64,
    why: &str,
) -> Result<(), Diag> {
    match given(args, name, idx) {
        None => Ok(()),
        Some(v) if v.as_num() == Some(default) => Ok(()),
        Some(_) => Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` {why}, which the importer does not build; give `{name}={default}` \
(BOSL2's default)"
            ),
        )),
    }
}

fn known_args(args: &EArgs, ctx: &str, pos: Pos) -> Result<(), Diag> {
    for name in args.named.keys() {
        if name.starts_with('$') || ARGS.contains(&name.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` is not an argument of {ctx}, and the importer refuses arguments it \
cannot honour"
            ),
        ));
    }
    Ok(())
}

fn index(name: &str) -> usize {
    ARGS.iter().position(|a| *a == name).unwrap_or(usize::MAX)
}

fn pick<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    args.named(name).or_else(|| args.pos(idx))
}

fn given<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    pick(args, name, idx).filter(|v| !v.is_undef())
}

fn children_union(ev: &mut Evaluator, children: &[Stmt], env: &Env) -> Result<Option<Shape>, Diag> {
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}
