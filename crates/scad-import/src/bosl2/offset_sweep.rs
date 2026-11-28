use kernel_host::geometry::{LoftLayer, OffsetJoin};

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Profile as ShapeProfile, Shape};
use crate::value::{Env, Value};

const SQRT2_MINUS_1: f64 = std::f64::consts::SQRT_2 - 1.0;

const BOSL2_QUANTUM: f64 = 1.0 / 1024.0;

macro_rules! bail {
    ($pos:expr, $ctx:expr, $msg:expr $(,)?) => {
        return Err(Diag::eval($pos, format!("{}: {}", $ctx, $msg)))
    };
}

const OFFSET_SWEEP_ARGS: &[&str] = &[
    "path",
    "height",
    "bottom",
    "top",
    "h",
    "l",
    "length",
    "ends",
    "bot",
    "offset",
    "r",
    "steps",
    "quality",
    "check_valid",
    "extra",
    "caps",
    "cut",
    "chamfer_width",
    "chamfer_height",
    "joint",
    "k",
    "angle",
    "anchor",
    "orient",
    "spin",
    "atype",
    "cp",
    "top_hole",
    "bot_hole",
    "bottom_hole",
    "ends_hole",
    "convexity",
    "_flipdir",
    "_return_height",
];

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "offset_stroke" => offset_stroke(ev, args, children, pos, env),
        "offset_sweep" => offset_sweep(ev, args, children, pos, env),
        other => Err(crate::builtins::unsupported_module(other, pos)),
    }
}

pub(crate) fn call_function(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    pos: Pos,
    env: &Env,
) -> Result<Value, Diag> {
    let _ = ev;
    match name {
        "os_circle" => os_circle(args, pos),
        "offset" => offset_path(args, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is a BOSL2 function the importer does not implement yet"),
        )),
    }
}

fn offset_stroke(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    known_args(
        args,
        pos,
        "offset_stroke()",
        &[
            "path",
            "width",
            "rounded",
            "start",
            "end",
            "check_valid",
            "quality",
            "chamfer",
            "closed",
            "atype",
            "anchor",
            "spin",
            "cp",
        ],
    )?;
    if args.positional.len() > 13 {
        return Err(Diag::eval(
            pos,
            "offset_stroke() takes at most 13 positional arguments, in BOSL2's order `path, width, \
rounded, start, end, check_valid, quality, chamfer, closed, atype, anchor, spin, cp`",
        ));
    }
    let path = pick(args, "path", 0)
        .ok_or_else(|| Diag::eval(pos, "offset_stroke() needs `path`, a path of [x,y] pairs"))?;
    let points = path2(path, pos, "offset_stroke()")?;
    if !flag(args, "closed", 8) {
        return Err(Diag::eval(
            pos,
            "offset_stroke(): an open path is stroked into a single outline whose ends get an end \
treatment (`flat` by default, or `round`, `pointed` or a roundover), and the importer builds only \
`closed=true`, where the stroke is exactly the region between two offsets of the path",
        ));
    }
    for (name, idx) in [("start", 3), ("end", 4)] {
        if arg(args, name, idx).is_some() {
            return Err(Diag::eval(
                pos,
                format!(
                    "offset_stroke(): `{name}` shapes the end of an open path, and BOSL2 refuses it \
with a closed path; the importer builds only `closed=true`"
                ),
            ));
        }
    }
    if let Some(v) = pick(args, "anchor", 10) {
        if v.as_str() != Some("origin") {
            return Err(Diag::eval(
                pos,
                "offset_stroke(): `anchor` moves the finished region so a named anchor of its \
outline sits at the origin; the importer builds the region in place, as BOSL2's \
`anchor=\"origin\"` default does, and cannot measure the offset outline to move it",
            ));
        }
    }
    if points.len() < 3 {
        return Err(Diag::eval(
            pos,
            format!(
                "offset_stroke(): a closed path needs at least 3 points to enclose a region, got {}",
                points.len()
            ),
        ));
    }
    let rounded = pick(args, "rounded", 2).map(Value::truthy).unwrap_or(true);
    let join = if rounded {
        OffsetJoin::Round
    } else if matches!(pick(args, "chamfer", 7), Some(Value::Bool(true))) {
        OffsetJoin::Chamfer
    } else {
        OffsetJoin::Sharp
    };
    let (outer, inner) = stroke_widths(pick(args, "width", 1), pos)?;
    if outer == inner {
        return Err(Diag::eval(
            pos,
            "offset_stroke(): `width` gives both edges of the stroke the same offset, so the stroke \
has no width",
        ));
    }
    let segments = circle_segments(args, env);
    let mut s = offset_shape(&points, outer, join, segments)
        .difference(offset_shape(&points, inner, join, segments));
    if let Some(c) = children_union(ev, children, env)? {
        s = s.union(c);
    }
    Ok(Some(s.rotate([
        0.0,
        0.0,
        spin(args, pos, "offset_stroke()", 11)?,
    ])))
}

#[derive(Clone, Copy)]
struct Profile {
    radius: f64,
    angle: f64,
    steps: u32,
}

#[derive(Clone, Copy)]
enum Anchor {
    Base,
    Top,
    ZCenter,
    Vector([f64; 3]),
}

fn offset_sweep(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let ctx = "offset_sweep()";
    known_args(args, pos, ctx, OFFSET_SWEEP_ARGS)?;
    if args.positional.len() > 15 {
        return Err(Diag::eval(
            pos,
            "offset_sweep() takes at most 15 positional arguments, in BOSL2's order `path, height, \
bottom, top, h, l, length, ends, bot, offset, r, steps, quality, check_valid, extra`; `caps` \
and everything after it must be given by name, because BOSL2's function and module disagree \
about which parameter comes sixteenth",
        ));
    }
    refuse_present(
        args,
        pos,
        ctx,
        &[
            ("cut", "selects a chamfered or clipped edge profile, and the importer builds only BOSL2's `circle` profile"),
            ("chamfer_width", "belongs to a chamfered edge profile, and the importer builds only BOSL2's `circle` profile"),
            ("chamfer_height", "belongs to a chamfered edge profile, and the importer builds only BOSL2's `circle` profile"),
            ("joint", "belongs to a smooth edge profile, and the importer builds only BOSL2's `circle` profile"),
            ("top_hole", "cuts a second profile out of the top of the sweep, and the importer builds only a sweep of one solid profile"),
            ("bot_hole", "cuts a second profile out of the bottom of the sweep, and the importer builds only a sweep of one solid profile"),
            ("bottom_hole", "cuts a second profile out of the bottom of the sweep, and the importer builds only a sweep of one solid profile"),
            ("ends_hole", "cuts a second profile out of both ends of the sweep, and the importer builds only a sweep of one solid profile"),
            ("_flipdir", "is BOSL2's internal flag for sweeping a hole out of a region, which the importer does not build"),
            ("_return_height", "is BOSL2's internal flag for returning the height with the mesh, and the importer reads only the mesh"),
        ],
    )?;

    let extra = number_arg(args, pos, ctx, "extra", 14, 0.0)?;
    if extra != 0.0 {
        bail!(
            pos,
            ctx,
            "`extra` extends the end treatment past the height by that much, and the importer \
cannot place the extra layers the way BOSL2 does",
        );
    }
    let quality = number_arg(args, pos, ctx, "quality", 12, 1.0)?;
    if quality != 1.0 {
        bail!(
            pos,
            ctx,
            "`quality` sets how finely BOSL2 samples each segment when it tests whether an offset \
drops a segment; the importer offsets the profile with OCCT instead, which keeps every segment \
it can, so it builds only the default `quality=1`",
        );
    }
    if let Some(v) = arg(args, "check_valid", 13) {
        if !v.truthy() {
            bail!(
                pos,
                ctx,
                "`check_valid=false` turns off BOSL2's test for offset segments that cross \
themselves, and the importer offsets the profile with OCCT, which applies its own validity \
rules and cannot be told to skip them",
            );
        }
    }
    if let Some(v) = arg(args, "offset", 9) {
        if v.as_str() != Some("round") {
            bail!(
                pos,
                ctx,
                "`offset` picks how each layer is offset: `round` rounds the corners an offset \
opens up, `delta` miters them and `chamfer` cuts them. The importer builds `round` only, the \
default, and refuses the other two by name",
            );
        }
    }
    if let Some(v) = arg(args, "caps", 15) {
        let closed = match v {
            Value::Bool(true) => true,
            Value::List(items) => items.len() == 2 && items.iter().all(Value::truthy),
            _ => false,
        };
        if !closed {
            bail!(
                pos,
                ctx,
                "`caps=false` leaves the bottom or the top of the sweep open, and an open shell \
is not a solid",
            );
        }
    }
    if let Some(v) = arg(args, "atype", 25) {
        if v.as_str() != Some("hull") {
            bail!(
                pos,
                ctx,
                "`atype` chooses whether the sweep is anchored by its bounding box (`hull`) or by \
where its own surface reaches in the anchor direction (`intersect`, `surf_hull`, \
`surf_intersect`); the importer anchors by the bounding box, BOSL2's default, and refuses the \
others by name",
            );
        }
    }
    if let Some(v) = arg(args, "orient", 23) {
        if !same3(orient_of(v, pos, ctx)?, [0.0, 0.0, 1.0]) {
            bail!(
                pos,
                ctx,
                "`orient` turns the finished sweep so another direction points up; the importer \
builds the sweep with BOSL2's default `orient=UP` and refuses to turn it",
            );
        }
    }
    if let Some(v) = arg(args, "cp", 26) {
        if v.as_str() != Some("centroid") {
            bail!(
                pos,
                ctx,
                "`cp` moves the point BOSL2 measures the sweep's extent from, and it is only read \
when the anchor is `[0,0]`; the importer builds the default `cp=\"centroid\"` only",
            );
        }
    }

    let path = pick(args, "path", 0).ok_or_else(|| {
        Diag::eval(
            pos,
            "offset_sweep() needs `path`, the 2D profile the sweep is built from",
        )
    })?;
    if let Some(first) = path.as_list().and_then(|items| items.first().cloned()) {
        if first
            .as_list()
            .is_some_and(|items| items.first().is_some_and(|point| point.as_list().is_some()))
        {
            bail!(
                pos,
                ctx,
                "`path` is a region, a list of paths; the importer sweeps one closed profile, so \
it refuses a region rather than sweep only its first part",
            );
        }
    }
    let points = path2(path, pos, ctx)?;
    if points.len() < 3 {
        bail!(
            pos,
            ctx,
            "`path` needs at least 3 points to enclose a profile, got the same as BOSL2's \
`is_path(path,2)` test",
        );
    }
    if points
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        bail!(pos, ctx, "`path` has a point that is not finite");
    }
    if (0..points.len()).any(|i| same2(points[i], points[(i + 1) % points.len()])) {
        bail!(
            pos,
            ctx,
            "`path` repeats a point, and BOSL2 refuses a repeated point in a path it offsets",
        );
    }

    let height_arg = fold_one_of(
        args,
        pos,
        ctx,
        &[("height", 1), ("h", 4), ("l", 5), ("length", 6)],
    )?;

    let ends = arg(args, "ends", 7);
    let bottom = arg(args, "bottom", 2).or_else(|| arg(args, "bot", 8));
    let top = arg(args, "top", 3);
    if ends.is_some() {
        let other = if top.is_some() {
            Some("`top`")
        } else if bottom.is_some() {
            Some("`bottom`")
        } else {
            None
        };
        if let Some(other) = other {
            bail!(
                pos,
                ctx,
                format!(
                    "`ends` gives both ends the same treatment, so BOSL2 refuses it together with \
{other}; give one or the other"
                ),
            );
        }
    }

    let steps = number_arg(args, pos, ctx, "steps", 11, 16.0)?;
    if !steps.is_finite() || steps < 0.0 {
        bail!(pos, ctx, "`steps` must be a non-negative number of layers");
    }
    let defaults = Profile {
        radius: number_arg(args, pos, ctx, "r", 10, 0.0)?,
        angle: number_arg(args, pos, ctx, "angle", 21, 45.0)?,
        steps: steps.floor() as u32,
    };
    let bottom_profile = profile_of(bottom.or(ends), &defaults, pos, ctx, "bottom")?;
    let top_profile = profile_of(top.or(ends), &defaults, pos, ctx, "top")?;

    let bottom_rim = rim(&bottom_profile, -1.0, pos, ctx, "bottom")?;
    let top_rim = rim(&top_profile, 1.0, pos, ctx, "top")?;
    let bottom_height = bottom_rim.last().map_or(0.0, |(_, z)| z.abs());
    let top_height = top_rim.last().map_or(0.0, |(_, z)| z.abs());
    let height = match height_arg {
        Some(v) => number(v, pos, ctx, "height")?,
        None => bottom_height + top_height,
    };
    if !height.is_finite() || height <= 0.0 {
        bail!(
            pos,
            ctx,
            "`height` must be a positive number, and this sweep's height is {height}",
        );
    }
    let middle = height - bottom_height - top_height;
    if middle < 0.0 {
        bail!(
            pos,
            ctx,
            format!(
                "the bottom treatment is {bottom_height} high and the top treatment {top_height}, \
which together are taller than the height {height}; BOSL2 refuses this and so does the importer"
            ),
        );
    }

    let mut layers: Vec<LoftLayer> = Vec::with_capacity(bottom_rim.len() + top_rim.len() + 2);
    for (delta, z) in bottom_rim.iter().rev() {
        layers.push(LoftLayer {
            delta: *delta,
            z: bottom_height + z,
        });
    }
    layers.push(LoftLayer {
        delta: 0.0,
        z: bottom_height,
    });
    layers.push(LoftLayer {
        delta: 0.0,
        z: bottom_height + middle,
    });
    for (delta, z) in &top_rim {
        layers.push(LoftLayer {
            delta: *delta,
            z: bottom_height + middle + z,
        });
    }

    let anchor = anchor_of(args, pos, ctx, &points)?;
    let spin = number_arg(args, pos, ctx, "spin", 24, 0.0)?;
    let profile = match path.as_path().and_then(|p| p.shape.as_ref()) {
        Some(shape) => ShapeProfile::Shape(Box::new(shape.clone())),
        None => ShapeProfile::Points(points.clone()),
    };
    let mut s = place(
        Shape::Loft {
            profile,
            layers,
            join: OffsetJoin::Round,
            caps: true,
            smooth: false,
            bottom: None,
            top: None,
        },
        &points,
        height,
        anchor,
        spin,
        pos,
        ctx,
    )?;
    if let Some(c) = children_union(ev, children, env)? {
        s = s.union(c);
    }
    Ok(Some(s))
}

fn rim(
    profile: &Profile,
    z_dir: f64,
    pos: Pos,
    ctx: &str,
    which: &str,
) -> Result<Vec<(f64, f64)>, Diag> {
    if !profile.radius.is_finite() || !profile.angle.is_finite() {
        bail!(
            pos,
            ctx,
            format!("the `{which}` profile needs a finite `r` and `angle`")
        );
    }
    if profile.angle <= 0.0 || profile.angle > 180.0 {
        bail!(
            pos,
            ctx,
            format!(
                "the `{which}` profile's `angle` is {}; a rim is an arc of the profile's circle, \
so the importer builds an angle in (0,180]",
                profile.angle
            ),
        );
    }
    if profile.radius == 0.0 || profile.steps == 0 {
        return Ok(Vec::new());
    }
    let steps = profile.steps as f64;
    Ok((1..=profile.steps)
        .map(|i| {
            let theta = (i as f64) * profile.angle.to_radians() / steps;
            (
                quantize(profile.radius * (theta.cos() - 1.0)),
                quantize(z_dir * profile.radius.abs() * theta.sin()),
            )
        })
        .collect())
}

fn quantize(x: f64) -> f64 {
    (x / BOSL2_QUANTUM).round() * BOSL2_QUANTUM
}

fn profile_of(
    end: Option<&Value>,
    defaults: &Profile,
    pos: Pos,
    ctx: &str,
    which: &str,
) -> Result<Profile, Diag> {
    let Some(value) = end else {
        return Ok(*defaults);
    };
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `{which}` is the profile the end is rounded with, and the importer reads \
BOSL2's `os_circle()` struct; got {}",
                value.type_name()
            ),
        )
    })?;
    if items.is_empty() {
        return Ok(*defaults);
    }
    if items.len() < 2 || items.len() % 2 != 0 || items[0].as_str() != Some("for") {
        bail!(
            pos,
            ctx,
            format!(
                "{ctx}: `{which}` is not a BOSL2 struct: a profile is `\"for\"`, the function it \
belongs to, then key/value pairs"
            ),
        );
    }
    if items[1].as_str() != Some("offset_sweep") {
        bail!(
            pos,
            ctx,
            format!(
                "{ctx}: `{which}` is a profile built for another BOSL2 function, and BOSL2 would \
refuse it; the importer reads only `offset_sweep()` profiles"
            ),
        );
    }
    let mut profile = *defaults;
    let mut cut = None;
    let mut index = 2;
    while index + 1 < items.len() {
        let key = items[index].as_str().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("{ctx}: `{which}` has a profile key that is not a string"),
            )
        })?;
        let value = &items[index + 1];
        match key {
            "type" => {
                if value.as_str() != Some("circle") {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` is a `{key}` of type {}, and the importer builds \
only BOSL2's `circle` profile, the one `os_circle()` returns",
                            value.as_str().unwrap_or("?")
                        ),
                    );
                }
            }
            "r" => profile.radius = number(value, pos, ctx, "r")?,
            "cut" => cut = Some(number(value, pos, ctx, "cut")?),
            "angle" => profile.angle = number(value, pos, ctx, "angle")?,
            "steps" => {
                let steps = number(value, pos, ctx, "steps")?;
                if !steps.is_finite() || steps < 0.0 {
                    bail!(
                        pos,
                        ctx,
                        format!("{ctx}: `{which}` needs a non-negative `steps`")
                    );
                }
                profile.steps = steps.floor() as u32;
            }
            "extra" => {
                if number(value, pos, ctx, "extra")? != 0.0 {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` sets `extra`, which extends the end treatment past \
the height; the importer cannot place the extra layers the way BOSL2 does"
                        ),
                    );
                }
            }
            "check_valid" => {
                if !value.truthy() {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` sets `check_valid=false`, which turns off BOSL2's \
test for offset segments that cross themselves; the importer offsets with OCCT, which applies \
its own validity rules"
                        ),
                    );
                }
            }
            "quality" => {
                if number(value, pos, ctx, "quality")? != 1.0 {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` sets `quality`, which sets how finely BOSL2 samples \
each segment when it tests whether an offset drops one; the importer offsets with OCCT instead, \
so it builds only the default `quality=1`"
                        ),
                    );
                }
            }
            "offset" => {
                if value.as_str() != Some("round") {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` sets `offset` to {}, and the importer builds only \
`round`, where an offset rounds the corners it opens up rather than mitering or chamfering them",
                            value.as_str().unwrap_or("?")
                        ),
                    );
                }
            }
            "k" => {}
            "joint" | "chamfer_width" | "chamfer_height" => {
                bail!(
                    pos,
                    ctx,
                    format!(
                        "{ctx}: `{which}` sets `{key}`, which belongs to a smooth or chamfered \
profile, and the importer builds only BOSL2's `circle` profile"
                    ),
                );
            }
            "points" => {
                let empty = match value.as_list() {
                    Some(items) => items.is_empty(),
                    None => false,
                };
                if !empty {
                    bail!(
                        pos,
                        ctx,
                        format!(
                            "{ctx}: `{which}` carries a `points` profile, and the importer builds \
only BOSL2's `circle` profile"
                        ),
                    );
                }
            }
            other => {
                bail!(
                    pos,
                    ctx,
                    format!(
                        "{ctx}: `{which}` has a `{other}` key, which is not part of the \
`offset_sweep()` profile the importer reads"
                    ),
                );
            }
        }
        index += 2;
    }
    if let Some(cut) = cut {
        profile.radius = cut / SQRT2_MINUS_1;
    }
    Ok(profile)
}

fn anchor_of(args: &EArgs, pos: Pos, ctx: &str, profile: &[[f64; 2]]) -> Result<Anchor, Diag> {
    let Some(v) = arg(args, "anchor", 22) else {
        return Ok(Anchor::Base);
    };
    if let Some(name) = v.as_str() {
        return match name {
            "base" => Ok(Anchor::Base),
            "top" => Ok(Anchor::Top),
            "zcenter" => Ok(Anchor::ZCenter),
            other => Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `anchor` is \"{other}\"; an `offset_sweep()` is anchored by the named \
anchors `base` (the default), `top` and `zcenter`, or by a vector, and the importer builds \
those three names"
                ),
            )),
        };
    }
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx}: `anchor` must be a name or a 3-vector of -1, 0 and 1"),
        )
    })?;
    if items.len() != 3 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `anchor` must have 3 components, got {}",
                items.len()
            ),
        ));
    }
    let mut anchor = [0.0; 3];
    for (i, item) in items.iter().enumerate() {
        anchor[i] = number(item, pos, ctx, "anchor")?;
    }
    if !anchor[0].is_finite() || !anchor[1].is_finite() || !anchor[2].is_finite() {
        bail!(pos, ctx, "`anchor` must have finite components");
    }
    if !(anchor[2] == -1.0 || anchor[2] == 0.0 || anchor[2] == 1.0) {
        bail!(
            pos,
            ctx,
            "`anchor`'s Z component must be -1, 0 or 1, because an extrusion is anchored on its \
bottom, its middle or its top",
        );
    }
    if anchor[0] == 0.0 && anchor[1] == 0.0 && anchor[2] == 0.0 {
        bail!(
            pos,
            ctx,
            "`anchor` is [0,0,0], which is the sweep's own centre and moves nothing"
        );
    }
    if (anchor[0] != 0.0 || anchor[1] != 0.0) && !convex(profile) {
        bail!(
            pos,
            ctx,
            "`anchor` names a corner of a convex profile's outline, and BOSL2 places a non-convex \
profile by the point its own offset surface reaches furthest in the anchor direction instead, so \
the importer cannot put this sweep where BOSL2 would and refuses rather than put it in the wrong \
place",
        );
    }
    Ok(Anchor::Vector(anchor))
}

fn place(
    s: Shape,
    profile: &[[f64; 2]],
    height: f64,
    anchor: Anchor,
    spin: f64,
    pos: Pos,
    ctx: &str,
) -> Result<Shape, Diag> {
    if !spin.is_finite() {
        bail!(pos, ctx, "`spin` must be a finite angle in degrees");
    }
    let point = match anchor {
        Anchor::Base => [0.0, 0.0, 0.0],
        Anchor::Top => [0.0, 0.0, height],
        Anchor::ZCenter => [0.0, 0.0, height / 2.0],
        Anchor::Vector(a) => {
            let xy = anchor_point(profile, [a[0], a[1]]);
            [xy[0], xy[1], (a[2] + 1.0) / 2.0 * height]
        }
    };
    Ok(s.translate([-point[0], -point[1], -point[2]])
        .rotate([0.0, 0.0, spin]))
}

fn anchor_point(profile: &[[f64; 2]], direction: [f64; 2]) -> [f64; 2] {
    if direction == [0.0, 0.0] {
        return centroid(profile);
    }
    let length = (direction[0] * direction[0] + direction[1] * direction[1]).sqrt();
    let unit = [direction[0] / length, direction[1] / length];
    let across = [-unit[1], unit[0]];
    let along: Vec<f64> = profile
        .iter()
        .map(|p| p[0] * unit[0] + p[1] * unit[1])
        .collect();
    let far = along.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let acrosses: Vec<f64> = profile
        .iter()
        .zip(&along)
        .filter(|(_, a)| **a == far)
        .map(|(p, _)| p[0] * across[0] + p[1] * across[1])
        .collect();
    let low = acrosses.iter().cloned().fold(f64::INFINITY, f64::min);
    let high = acrosses.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let middle = (low + high) / 2.0;
    [
        far * unit[0] + middle * across[0],
        far * unit[1] + middle * across[1],
    ]
}

fn centroid(profile: &[[f64; 2]]) -> [f64; 2] {
    let mut twice_area = 0.0;
    let mut x = 0.0;
    let mut y = 0.0;
    for i in 0..profile.len() {
        let a = profile[i];
        let b = profile[(i + 1) % profile.len()];
        let cross = a[0] * b[1] - b[0] * a[1];
        twice_area += cross;
        x += (a[0] + b[0]) * cross;
        y += (a[1] + b[1]) * cross;
    }
    if twice_area.abs() <= 1e-12 {
        return [0.0, 0.0];
    }
    [x / (3.0 * twice_area), y / (3.0 * twice_area)]
}

fn convex(profile: &[[f64; 2]]) -> bool {
    let n = profile.len();
    let mut turn = 0.0;
    for i in 0..n {
        let a = profile[i];
        let b = profile[(i + 1) % n];
        let c = profile[(i + 2) % n];
        let u = [b[0] - a[0], b[1] - a[1]];
        let v = [c[0] - b[0], c[1] - b[1]];
        let cross = u[0] * v[1] - u[1] * v[0];
        if cross.abs() <= 1e-12 {
            continue;
        }
        let sign = cross.signum();
        if turn == 0.0 {
            turn = sign;
        } else if turn != sign {
            return false;
        }
    }
    true
}

fn fold_one_of<'a>(
    args: &'a EArgs,
    pos: Pos,
    ctx: &str,
    names: &[(&'a str, usize)],
) -> Result<Option<&'a Value>, Diag> {
    let mut found: Option<(&str, &Value)> = None;
    for (name, index) in names {
        if let Some(v) = arg(args, name, *index) {
            if let Some((other, _)) = found {
                bail!(
                    pos,
                    ctx,
                    format!("`{name}` and `{other}` are the same parameter; give at most one"),
                );
            }
            found = Some((name, v));
        }
    }
    Ok(found.map(|(_, v)| v))
}

fn orient_of(v: &Value, pos: Pos, ctx: &str) -> Result<[f64; 3], Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx}: `orient` must be a 3-vector pointing up"),
        )
    })?;
    if items.len() != 3 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `orient` must have 3 components, got {}",
                items.len()
            ),
        ));
    }
    let mut out = [0.0; 3];
    for (i, item) in items.iter().enumerate() {
        out[i] = number(item, pos, ctx, "orient")?;
    }
    Ok(out)
}

fn refuse_present(args: &EArgs, pos: Pos, ctx: &str, items: &[(&str, &str)]) -> Result<(), Diag> {
    for (name, why) in items {
        if arg(args, name, usize::MAX).is_some() {
            bail!(pos, ctx, format!("`{name}` {why}"));
        }
    }
    Ok(())
}

fn number_arg(
    args: &EArgs,
    pos: Pos,
    ctx: &str,
    name: &str,
    index: usize,
    dflt: f64,
) -> Result<f64, Diag> {
    match pick(args, name, index) {
        None => Ok(dflt),
        Some(v) => number(v, pos, ctx, name),
    }
}

fn same2(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() <= 1e-12 && (a[1] - b[1]).abs() <= 1e-12
}

fn same3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= 1e-12)
}

fn stroke_widths(width: Option<&Value>, pos: Pos) -> Result<(f64, f64), Diag> {
    match width {
        None => Ok((0.5, -0.5)),
        Some(Value::List(items)) => {
            if items.len() != 2 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "offset_stroke(): `width` as a list gives the two offsets of the stroke \
edges, so it needs exactly 2 numbers, got {}",
                        items.len()
                    ),
                ));
            }
            let first = number(&items[0], pos, "offset_stroke()", "width")?;
            let second = number(&items[1], pos, "offset_stroke()", "width")?;
            Ok((first.max(second), first.min(second)))
        }
        Some(other) => {
            let w = number(other, pos, "offset_stroke()", "width")?;
            Ok((w / 2.0, -w / 2.0))
        }
    }
}

fn offset_shape(points: &[[f64; 2]], delta: f64, join: OffsetJoin, segments: u32) -> Shape {
    Shape::Offset {
        child: Box::new(Shape::Polygon(points.to_vec())),
        delta,
        segments,
        join,
    }
}

fn os_circle(args: &EArgs, pos: Pos) -> Result<Value, Diag> {
    known_args(
        args,
        pos,
        "os_circle()",
        &[
            "r",
            "cut",
            "h",
            "height",
            "clip_angle",
            "extra",
            "check_valid",
            "quality",
            "steps",
            "offset",
        ],
    )?;
    if args.positional.len() > 10 {
        return Err(Diag::eval(
            pos,
            "os_circle() takes at most 10 positional arguments, in BOSL2's order `r, cut, h, height, \
clip_angle, extra, check_valid, quality, steps, offset`",
        ));
    }
    let clip_angle = match arg(args, "clip_angle", 4) {
        None => None,
        Some(v) => {
            let angle = number(v, pos, "os_circle()", "clip_angle")?;
            if !angle.is_finite() || angle <= 0.0 || angle > 90.0 {
                return Err(Diag::eval(
                    pos,
                    "os_circle(): `clip_angle` must be a number in the interval (0,90]",
                ));
            }
            Some(angle)
        }
    };
    let height = one_of(args, pos, ("h", 2), ("height", 3), "os_circle()")?;
    let radius_arg = arg(args, "r", 0);
    let cut_arg = arg(args, "cut", 1);
    let (radius, angle) = match clip_angle {
        Some(clip) => {
            let given = [radius_arg.is_some(), height.is_some(), cut_arg.is_some()]
                .iter()
                .filter(|given| **given)
                .count();
            if given != 1 {
                return Err(Diag::eval(
                    pos,
                    "os_circle(): with `clip_angle`, give exactly one of `r`, `h`/`height` and `cut`",
                ));
            }
            if let Some(v) = radius_arg {
                (Some(number(v, pos, "os_circle()", "r")?), clip)
            } else if let Some(v) = cut_arg {
                (
                    Some(number(v, pos, "os_circle()", "cut")? / SQRT2_MINUS_1),
                    clip,
                )
            } else {
                let h = number(height.unwrap(), pos, "os_circle()", "h")?;
                (Some(h / clip.to_radians().sin()), clip)
            }
        }
        None => {
            if radius_arg.is_some() && cut_arg.is_some() {
                return Err(Diag::eval(pos, "os_circle(): give `r` or `cut`, not both"));
            }
            let radius = match (radius_arg, cut_arg) {
                (Some(v), _) => Some(number(v, pos, "os_circle()", "r")?),
                (None, Some(v)) => Some(number(v, pos, "os_circle()", "cut")? / SQRT2_MINUS_1),
                (None, None) => None,
            };
            match radius {
                Some(r) => {
                    let angle = match height {
                        None => 90.0,
                        Some(v) => {
                            let h = number(v, pos, "os_circle()", "h")?;
                            if h > r {
                                return Err(Diag::eval(
                                    pos,
                                    format!(
                                        "os_circle(): `h`/`height` {h} cannot be larger than the \
radius {r}"
                                    ),
                                ));
                            }
                            (h / r).asin().to_degrees()
                        }
                    };
                    (Some(r), angle)
                }
                None => (
                    height
                        .map(|v| number(v, pos, "os_circle()", "h"))
                        .transpose()?,
                    90.0,
                ),
            }
        }
    };
    let mut profile = vec![
        text("for"),
        text("offset_sweep"),
        text("type"),
        text("circle"),
    ];
    if let Some(r) = radius {
        profile.push(text("r"));
        profile.push(Value::Num(r));
    }
    profile.push(text("angle"));
    profile.push(Value::Num(angle));
    for (name, idx) in [
        ("extra", 5),
        ("check_valid", 6),
        ("quality", 7),
        ("steps", 8),
        ("offset", 9),
    ] {
        if let Some(v) = arg(args, name, idx) {
            profile.push(text(name));
            profile.push(v.clone());
        }
    }
    Ok(Value::list(profile))
}

const OFFSET_ARGS: &[&str] = &[
    "path",
    "r",
    "delta",
    "chamfer",
    "closed",
    "check_valid",
    "quality",
    "error",
    "return_faces",
    "firstface_index",
    "flip_faces",
    "same_length",
];

const EPSILON: f64 = 1e-9;

fn offset_path(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    let ctx = "offset()";
    known_args(args, pos, ctx, OFFSET_ARGS)?;
    if args.positional.len() > 12 {
        bail!(
            pos,
            ctx,
            "takes at most 12 positional arguments, in BOSL2's order `path, r, delta, chamfer, \
closed, check_valid, quality, error, return_faces, firstface_index, flip_faces, same_length`",
        );
    }
    if flag(args, "return_faces", 8) {
        bail!(
            pos,
            ctx,
            "`return_faces=true` returns `[path, faces]`, the offset path together with the \
triangles that join it back to the original, and the importer returns only the point path",
        );
    }
    if flag(args, "flip_faces", 10) {
        bail!(
            pos,
            ctx,
            "`flip_faces` turns over the triangles `return_faces=true` builds, and the importer \
returns only the point path",
        );
    }
    if let Some(v) = arg(args, "firstface_index", 9) {
        if number(v, pos, ctx, "firstface_index")? != 0.0 {
            bail!(
                pos,
                ctx,
                "`firstface_index` numbers the first triangle `return_faces=true` builds, and the \
importer returns only the point path",
            );
        }
    }
    if flag(args, "same_length", 11) {
        bail!(
            pos,
            ctx,
            "`same_length=true` repeats and drops offset points so the result lines up with the \
input path point for point, and the importer returns BOSL2's plain offset point list",
        );
    }
    if let Some(v) = arg(args, "closed", 4) {
        if !v.truthy() {
            bail!(
                pos,
                ctx,
                "`closed=false` offsets an open path, leaving its two ends untreated; the importer \
builds only BOSL2's closed path, where every segment of the loop is shifted and joined",
            );
        }
    }

    let r_arg = arg(args, "r", 1);
    let delta_arg = arg(args, "delta", 2);
    if [r_arg.is_some(), delta_arg.is_some()]
        .iter()
        .filter(|given| **given)
        .count()
        != 1
    {
        bail!(
            pos,
            ctx,
            "give exactly one of `r`, which rounds the corners an offset opens up, and `delta`, \
which miters them; BOSL2 asserts \"Must define exactly one of 'delta' and 'r'.\"",
        );
    }
    let delta_mode = delta_arg.is_some();
    let magnitude = match (r_arg, delta_arg) {
        (Some(v), _) => number(v, pos, ctx, "r")?,
        (_, Some(v)) => number(v, pos, ctx, "delta")?,
        _ => 0.0,
    };
    if delta_mode && flag(args, "chamfer", 3) {
        bail!(
            pos,
            ctx,
            "`chamfer=true` replaces each outside corner with a flat segment rather than a mitered \
point, and the importer does not build that chamfer",
        );
    }
    let quality = number_arg(args, pos, ctx, "quality", 6, 1.0)?
        .round()
        .max(0.0) as usize;
    let check_valid = arg(args, "check_valid", 5)
        .map(Value::truthy)
        .unwrap_or(true);
    let error = arg(args, "error", 7).map(Value::truthy).unwrap_or(true);

    let path = pick(args, "path", 0).ok_or_else(|| {
        Diag::eval(
            pos,
            "offset() needs `path`, a closed 2D path of [x,y] pairs",
        )
    })?;
    if let Some(first) = path.as_list().and_then(|items| items.first().cloned()) {
        if first
            .as_list()
            .and_then(|items| items.first().cloned())
            .is_some_and(|point| point.as_list().is_some())
        {
            bail!(
                pos,
                ctx,
                "`path` is a region, a list of paths; BOSL2 offsets every part of a region in turn \
and unions the results, and the importer returns one point path, so it refuses a region rather \
than offset only its first part",
            );
        }
    }
    let points = offset_points(path, pos)?;
    if points.len() < 3 {
        bail!(
            pos,
            ctx,
            format!(
                "a closed path needs at least 3 points to offset, got {}",
                points.len()
            )
        );
    }
    if points
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        bail!(pos, ctx, "`path` has a point that is not finite");
    }
    if (0..points.len()).any(|i| same2(points[i], points[(i + 1) % points.len()])) {
        bail!(
            pos,
            ctx,
            "`path` repeats a point, where BOSL2 asserts \"Path has repeated points.\" and cannot \
give that segment a normal to shift along",
        );
    }

    let flip_dir = if polygon_clockwise(&points) {
        1.0
    } else {
        -1.0
    };
    let child_shape = path.as_path().and_then(|p| p.shape.clone());
    let join = if delta_mode {
        OffsetJoin::Sharp
    } else {
        OffsetJoin::Round
    };
    let segments = circle_segments(args, env);
    let wrap_offset = |list: Value| match &child_shape {
        Some(shape) => {
            let out_shape = if magnitude == 0.0 {
                shape.clone()
            } else {
                Shape::Offset {
                    child: Box::new(shape.clone()),
                    delta: magnitude,
                    segments,
                    join,
                }
            };
            Value::path(list, Some(out_shape), None)
        }
        None => list,
    };
    let d = flip_dir * magnitude;
    if d == 0.0 {
        return Ok(wrap_offset(path_value(points)));
    }

    let last = points.len() - 1;
    let mut shiftsegs: Vec<[[f64; 2]; 2]> = Vec::with_capacity(points.len());
    for i in 0..last {
        shiftsegs.push(shift_segment([points[i], points[i + 1]], d));
    }
    shiftsegs.push(shift_segment([points[last], points[0]], d));

    let good = if check_valid {
        good_segments(&points, d.abs(), &shiftsegs, quality)
    } else {
        vec![true; shiftsegs.len()]
    };
    let goodsegs: Vec<[[f64; 2]; 2]> = shiftsegs
        .iter()
        .zip(&good)
        .filter(|(_, good)| **good)
        .map(|(seg, _)| *seg)
        .collect();
    let goodpath: Vec<[f64; 2]> = points
        .iter()
        .zip(&good)
        .filter(|(_, good)| **good)
        .map(|(point, _)| *point)
        .collect();
    if goodsegs.is_empty() {
        if error {
            bail!(
                pos,
                ctx,
                "the offset of this path is degenerate, every shifted segment lying within the \
offset distance of another part of the path; BOSL2 asserts \"Offset of path is degenerate.\"",
            );
        }
        return Ok(Value::list(Vec::new()));
    }

    let n = goodsegs.len();
    let before = |i: usize| (i + n - 1) % n;

    let mut sharpcorners: Vec<Option<[f64; 2]>> = Vec::with_capacity(n);
    for i in 0..n {
        sharpcorners.push(segment_extension(goodsegs[before(i)], goodsegs[i]));
    }

    let mut outsidecorner: Vec<bool> = Vec::with_capacity(n);
    for i in 0..n {
        outsidecorner.push(match sharpcorners[i] {
            _ if n == 2 => true,
            None => true,
            Some(corner) => {
                let seg = goodsegs[i];
                let prev = goodsegs[before(i)];
                dot2(sub2(seg[1], seg[0]), sub2(seg[0], corner)) > 0.0
                    && dot2(sub2(prev[1], prev[0]), sub2(corner, prev[1])) > 0.0
            }
        });
    }

    if n != 2
        && (0..n).any(|i| {
            sharpcorners[i].is_none()
                && !approx_scalar(
                    dot2(
                        unit2(sub2(goodsegs[before(i)][1], goodsegs[before(i)][0])),
                        unit2(sub2(goodsegs[i][1], goodsegs[i][0])),
                    ),
                    -1.0,
                )
        })
    {
        bail!(
            pos,
            ctx,
            "two consecutive offset segments are parallel but do not meet at their ends, where \
BOSL2 asserts \"Two consecutive valid offset segments are parallel but do not meet at their ends, \
maybe because path contains very short segments that were mistakenly flagged as invalid; unable to \
compute offset.\"",
        );
    }

    let steps: Option<Vec<usize>> = if delta_mode {
        None
    } else {
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            if magnitude == 0.0 {
                out.push(0);
                continue;
            }
            let vang = vector_angle(
                sub2(goodsegs[before(i)][1], goodpath[i]),
                sub2(goodsegs[i][0], goodpath[i]),
            );
            if outsidecorner[i] && vang == 0.0 {
                bail!(
                    pos,
                    ctx,
                    "the offset computation failed, probably because the validity check removed a \
valid segment; BOSL2 asserts here and suggests increasing `quality`",
                );
            }
            out.push(1 + (segs_of_radius(args, env, magnitude) * vang / 360.0).floor() as usize);
        }
        Some(out)
    };

    let mut edges: Vec<[f64; 2]> = Vec::new();
    for i in 0..n {
        let basepts = [goodsegs[before(i)][1], goodsegs[i][0]];
        let keep_sharp = match (steps.as_ref(), sharpcorners[i]) {
            (Some(steps), Some(_)) => steps[i] <= 1 || !outsidecorner[i],
            (None, Some(_)) => !outsidecorner[i],
            _ => false,
        };
        if keep_sharp {
            edges.push(sharpcorners[i].expect("a sharp corner is defined here"));
        } else if delta_mode {
            match sharpcorners[i] {
                Some(corner) => edges.push(corner),
                None => {
                    let normal = scale2(line_normal(basepts[0], basepts[1]), d);
                    edges.push(add2(basepts[0], normal));
                    edges.push(add2(basepts[1], normal));
                }
            }
        } else {
            let class = tri_class([
                goodsegs[before(i)][0],
                goodsegs[before(i)][1],
                goodsegs[i][0],
            ]);
            let count = steps.as_ref().map_or(0, |steps| steps[i]) + 3;
            edges.extend(arc_corner(
                goodpath[i],
                basepts,
                class == 1,
                class == -1,
                count,
                pos,
                ctx,
            )?);
        }
    }
    Ok(wrap_offset(path_value(edges)))
}

fn offset_points(v: &Value, pos: Pos) -> Result<Vec<[f64; 2]>, Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "offset(): `path` must be a list of [x,y] pairs, got {}",
                v.type_name()
            ),
        )
    })?;
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        if item
            .as_list()
            .is_some_and(|components| components.len() == 3)
        {
            return Err(Diag::eval(
                pos,
                format!(
                    "offset(): `path` is a 3D path, and point {i} has 3 components; BOSL2 shifts \
each segment along a 2D normal, so the importer builds only a 2D path"
                ),
            ));
        }
        out.push(
            item.as_vec2(false)
                .map_err(|e| Diag::eval(pos, format!("offset(): point {i}: {e}")))?,
        );
    }
    Ok(out)
}

fn shift_segment(segment: [[f64; 2]; 2], d: f64) -> [[f64; 2]; 2] {
    let normal = line_normal(segment[0], segment[1]);
    [
        add2(segment[0], scale2(normal, d)),
        add2(segment[1], scale2(normal, d)),
    ]
}

fn line_normal(p1: [f64; 2], p2: [f64; 2]) -> [f64; 2] {
    unit2([p1[1] - p2[1], p2[0] - p1[0]])
}

fn segment_extension(s1: [[f64; 2]; 2], s2: [[f64; 2]; 2]) -> Option<[f64; 2]> {
    if norm2(sub2(s1[1], s2[0])) < 1e-6 {
        Some(s1[1])
    } else {
        line_intersection(s1, s2)
    }
}

fn line_intersection(s1: [[f64; 2]; 2], s2: [[f64; 2]; 2]) -> Option<[f64; 2]> {
    let denominator = cross2(sub2(s1[0], s1[1]), sub2(s2[0], s2[1]));
    if denominator.abs() <= EPSILON {
        return None;
    }
    let t = cross2(sub2(s1[0], s2[0]), sub2(s2[0], s2[1])) / denominator;
    Some(add2(s1[0], scale2(sub2(s1[1], s1[0]), t)))
}

fn good_segments(
    path: &[[f64; 2]],
    d: f64,
    shiftsegs: &[[[f64; 2]; 2]],
    quality: usize,
) -> Vec<bool> {
    let len = path.len();
    let maxind = len - 1;
    let mut pathseg_unit = Vec::with_capacity(len);
    let mut pathseg_len = Vec::with_capacity(len);
    for i in 0..=maxind {
        let seg = sub2(path[(i + 1) % len], path[i]);
        let length = norm2(seg);
        pathseg_len.push(length);
        pathseg_unit.push(scale2(seg, 1.0 / length));
    }
    let mut alpha = Vec::with_capacity(quality + 2);
    for i in 1..=quality {
        alpha.push(i as f64 / (quality as f64 + 1.0));
    }
    alpha.push(0.0);
    alpha.push(1.0);
    let threshold = d - 1e-7;
    (0..shiftsegs.len())
        .map(|i| {
            if i > maxind {
                return true;
            }
            alpha.iter().any(|a| {
                let point = add2(
                    scale2(shiftsegs[i][0], *a),
                    scale2(shiftsegs[i][1], 1.0 - *a),
                );
                point_dist(path, &pathseg_unit, &pathseg_len, point) > threshold
            })
        })
        .collect()
}

fn point_dist(
    path: &[[f64; 2]],
    pathseg_unit: &[[f64; 2]],
    pathseg_len: &[f64],
    pt: [f64; 2],
) -> f64 {
    let len = path.len();
    (0..pathseg_unit.len())
        .map(|i| {
            let v = sub2(pt, path[i]);
            let projection = dot2(v, pathseg_unit[i]);
            if projection < 0.0 {
                norm2(sub2(pt, path[i]))
            } else if projection > pathseg_len[i] {
                norm2(sub2(pt, path[(i + 1) % len]))
            } else {
                norm2(sub2(v, scale2(pathseg_unit[i], projection)))
            }
        })
        .fold(f64::INFINITY, f64::min)
}

fn polygon_clockwise(poly: &[[f64; 2]]) -> bool {
    let len = poly.len();
    let minx = poly.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let lowind: Vec<usize> = (0..len).filter(|i| poly[*i][0] == minx).collect();
    let miny = lowind
        .iter()
        .map(|i| poly[*i][1])
        .fold(f64::INFINITY, f64::min);
    let extreme_sub = lowind.iter().position(|i| poly[*i][1] == miny).unwrap_or(0);
    let extreme = lowind[extreme_sub];
    cross2(
        sub2(poly[(extreme + 1) % len], poly[extreme]),
        sub2(poly[(extreme + len - 1) % len], poly[extreme]),
    ) < 0.0
}

fn tri_class(tri: [[f64; 2]; 3]) -> i32 {
    let cross = cross2(sub2(tri[1], tri[2]), sub2(tri[0], tri[2]));
    if cross.abs() <= EPSILON * norm2(sub2(tri[1], tri[2])) * norm2(sub2(tri[0], tri[2])) {
        0
    } else if cross > 0.0 {
        1
    } else {
        -1
    }
}

fn vector_angle(v1: [f64; 2], v2: [f64; 2]) -> f64 {
    (dot2(v1, v2) / (norm2(v1) * norm2(v2)))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn segs_of_radius(args: &EArgs, env: &Env, r: f64) -> f64 {
    let sides = special(args, env, "$fn", 0.0);
    if sides > 0.0 {
        return if sides > 3.0 { sides } else { 3.0 };
    }
    let radius = if r.is_finite() { r.abs() } else { 0.0 };
    (360.0 / special(args, env, "$fa", 12.0))
        .min(radius * 2.0 * std::f64::consts::PI / special(args, env, "$fs", 2.0))
        .max(5.0)
        .ceil()
}

fn arc_corner(
    center: [f64; 2],
    points: [[f64; 2]; 2],
    cw: bool,
    ccw: bool,
    n: usize,
    pos: Pos,
    ctx: &str,
) -> Result<Vec<[f64; 2]>, Diag> {
    let v1 = sub2(points[0], center);
    let v2 = sub2(points[1], center);
    let angle = vector_angle(v1, v2);
    let prelim = cross2(v1, v2).signum();
    if prelim == 0.0 && !cw && !ccw {
        bail!(
            pos,
            ctx,
            "a rounded corner's two offset points, its corner point and the arc through them are \
collinear, where BOSL2 asserts \"Collinear inputs don't define a unique arc.\"",
        );
    }
    let dir = if prelim != 0.0 { prelim } else { 1.0 };
    let sweep = if (ccw && dir < 0.0) || (cw && dir > 0.0) {
        -dir * (360.0 - angle)
    } else {
        dir * angle
    };
    let radius = norm2(v1);
    let start = v1[1].atan2(v1[0]).to_degrees();
    let last = (n - 1) as f64;
    Ok((0..n)
        .map(|i| {
            let theta = (start + sweep * i as f64 / last).to_radians();
            [
                center[0] + radius * theta.cos(),
                center[1] + radius * theta.sin(),
            ]
        })
        .collect())
}

fn path_value(points: Vec<[f64; 2]>) -> Value {
    Value::list(
        points
            .into_iter()
            .map(|p| Value::list(vec![Value::Num(p[0]), Value::Num(p[1])]))
            .collect(),
    )
}

fn approx_scalar(a: f64, b: f64) -> bool {
    (a - b).abs() <= EPSILON
}

fn cross2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale2(a: [f64; 2], k: f64) -> [f64; 2] {
    [a[0] * k, a[1] * k]
}

fn norm2(a: [f64; 2]) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

fn unit2(a: [f64; 2]) -> [f64; 2] {
    let n = norm2(a);
    if n < EPSILON {
        a
    } else {
        scale2(a, 1.0 / n)
    }
}

fn text(s: &str) -> Value {
    Value::Str(s.into())
}

fn arg<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    pick(args, name, idx).filter(|v| !v.is_undef())
}

fn one_of<'a>(
    args: &'a EArgs,
    pos: Pos,
    first: (&str, usize),
    second: (&str, usize),
    ctx: &str,
) -> Result<Option<&'a Value>, Diag> {
    let a = arg(args, first.0, first.1);
    let b = arg(args, second.0, second.1);
    if a.is_some() && b.is_some() {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{}` and `{}` are the same parameter; give at most one",
                first.0, second.0
            ),
        ));
    }
    Ok(a.or(b))
}

fn children_union(ev: &mut Evaluator, children: &[Stmt], env: &Env) -> Result<Option<Shape>, Diag> {
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}

fn known_args(args: &EArgs, pos: Pos, ctx: &str, allowed: &[&str]) -> Result<(), Diag> {
    for name in args.named.keys() {
        if name.starts_with('$') || allowed.contains(&name.as_str()) {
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

fn pick<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    args.named(name).or_else(|| args.pos(idx))
}

fn flag(args: &EArgs, name: &str, idx: usize) -> bool {
    pick(args, name, idx).map(Value::truthy).unwrap_or(false)
}

fn number(v: &Value, pos: Pos, ctx: &str, name: &str) -> Result<f64, Diag> {
    v.as_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx}: `{name}` must be a number, got {}", v.type_name()),
        )
    })
}

fn spin(args: &EArgs, pos: Pos, ctx: &str, idx: usize) -> Result<f64, Diag> {
    match pick(args, "spin", idx) {
        None => Ok(0.0),
        Some(v) => number(v, pos, ctx, "spin"),
    }
}

fn path2(v: &Value, pos: Pos, ctx: &str) -> Result<Vec<[f64; 2]>, Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: the path must be a list of [x,y] pairs, got {}",
                v.type_name()
            ),
        )
    })?;
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        out.push(
            item.as_vec2(false)
                .map_err(|e| Diag::eval(pos, format!("{ctx}: point {i}: {e}")))?,
        );
    }
    Ok(out)
}

fn circle_segments(args: &EArgs, env: &Env) -> u32 {
    let raw = special(args, env, "$fn", 0.0);
    if !raw.is_finite() || raw <= 0.0 {
        return 0;
    }
    if raw > 3.0 {
        raw.round() as u32
    } else {
        3
    }
}

fn special(args: &EArgs, env: &Env, name: &str, dflt: f64) -> f64 {
    args.named(name)
        .and_then(Value::as_num)
        .or_else(|| env.get(name).and_then(|v| v.as_num()))
        .unwrap_or(dflt)
}
