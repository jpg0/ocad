use std::f64::consts::PI;

use kernel_host::geometry::SpineCurve;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

use super::attachments;

const EPSILON: f64 = 1e-9;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Method {
    Circle,
    Chamfer,
}

#[derive(Clone, Copy, PartialEq)]
enum Measure {
    Radius,
    Cut,
    Joint,
    Width,
}

#[derive(Clone, Copy)]
struct Rounding {
    method: Method,
    measure: Measure,
    name: &'static str,
}

pub(super) struct Segs {
    sides: f64,
    fa: f64,
    fs: f64,
}

impl Segs {
    pub(super) fn with_sides(&self, sides: f64) -> Segs {
        Segs {
            sides,
            fa: self.fa,
            fs: self.fs,
        }
    }

    pub(super) fn of(&self, r: f64) -> f64 {
        if self.sides > 0.0 {
            if self.sides > 3.0 {
                self.sides
            } else {
                3.0
            }
        } else {
            let radius = if r.is_finite() { r.abs() } else { 0.0 };
            (360.0 / self.fa)
                .min(radius * 2.0 * PI / self.fs)
                .max(5.0)
                .ceil()
        }
    }
}

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "rect" => rect(ev, args, children, pos, env),
        "ring" => ring(ev, args, children, pos, env),
        "ellipse" => ellipse(ev, args, children, pos, env),
        "round_corners" => round_corners(ev, args, children, pos, env),
        "arc" => Err(Diag::eval(
            pos,
            "`arc()` produces a path of points for sweep spines and strokes, not a filled 2D shape, \
so the Geometry tree has no op for it; give its points to `polygon()` explicitly",
        )),
        "os_circle" => Err(Diag::eval(
            pos,
            "`os_circle()` only describes an offset-sweep profile inside BOSL2's rounding constructs, \
so it has no meaning as a standalone 2D shape",
        )),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is a BOSL2 construct the importer does not implement yet"),
        )),
    }
}

pub(crate) fn call_function(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    pos: Pos,
    env: &Env,
) -> Result<Value, Diag> {
    match name {
        "circle" => circle_path(args, pos, env),
        "ellipse" => ellipse_path(args, pos, env),
        "ring" => ring_path(args, pos, env),
        "arc" => arc_path(args, pos, env),
        "round_corners" => round_corners_path(ev, args, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is a BOSL2 function the importer does not implement yet"),
        )),
    }
}

fn circle_path(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    known_args(
        args,
        pos,
        "circle()",
        &["r", "d", "points", "corner", "anchor", "spin"],
    )?;
    if args.positional.len() > 6 {
        return Err(Diag::eval(
            pos,
            "circle() takes at most 6 positional arguments, in BOSL2's order \
`r, d, points, corner, anchor, spin`",
        ));
    }
    if pick(args, "points", 2).is_some() {
        return Err(Diag::eval(
            pos,
            "circle(): `points` fits the circle through three given points, which the importer \
does not resolve",
        ));
    }
    if pick(args, "corner", 3).is_some() {
        return Err(Diag::eval(
            pos,
            "circle(): `corner` fits the circle tangent to a two-segment corner, which the importer \
does not resolve",
        ));
    }
    let radius = radius_arg(
        args,
        pos,
        "circle()",
        &RadiusSpec {
            radius: "r",
            radius_idx: 0,
            diameter: "d",
            diameter_idx: 1,
            alias: None,
        },
    )?
    .ok_or_else(|| Diag::eval(pos, "circle() needs `r` or `d`"))?;
    if radius <= 0.0 {
        return Err(Diag::eval(pos, "circle(): the radius must be positive"));
    }
    let sides = segs_of(args, env).of(radius);
    let points: Vec<[f64; 2]> = (0..sides as usize)
        .map(|i| {
            let a = (360.0 - i as f64 * 360.0 / sides).to_radians();
            [radius * a.cos(), radius * a.sin()]
        })
        .collect();
    let anchor = anchor2(pick(args, "anchor", 4), pos, "circle()")?;
    let spin = spin(args, pos, "circle()", 5)?;
    let shifted = translate_path(&points, [-anchor[0] * radius, -anchor[1] * radius]);
    let rotated = rotate_path(&shifted, spin);
    let mut shape = Shape::Circle {
        radius,
        segments: sides as u32,
    };
    let mut center = [-anchor[0] * radius, -anchor[1] * radius, 0.0];
    if anchor != [0.0, 0.0] {
        shape = shape.translate(center);
    }
    if spin != 0.0 {
        shape = shape.rotate([0.0, 0.0, spin]);
        let rad = spin.to_radians();
        let (s, c) = (rad.sin(), rad.cos());
        center = [
            center[0] * c - center[1] * s,
            center[0] * s + center[1] * c,
            0.0,
        ];
    }
    let curve = SpineCurve::Circle {
        center,
        normal: [0.0, 0.0, 1.0],
        radius,
    };
    Ok(Value::path(path_value(rotated), Some(shape), Some(curve)))
}

fn ellipse_path(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    let e = ellipse_points(args, &segs_of(args, env), pos)?;
    let shifted = translate_path(
        &e.points,
        [-e.anchor[0] * e.radii[0], -e.anchor[1] * e.radii[1]],
    );
    Ok(path_value(rotate_path(&shifted, e.spin)))
}

struct Ellipse {
    points: Vec<[f64; 2]>,
    radii: [f64; 2],
    anchor: [f64; 2],
    spin: f64,
}

fn ellipse_points(args: &EArgs, segs: &Segs, pos: Pos) -> Result<Ellipse, Diag> {
    known_args(
        args,
        pos,
        "ellipse()",
        &[
            "r", "d", "rx", "ry", "realign", "circum", "uniform", "anchor", "spin",
        ],
    )?;
    if args.positional.len() > 7 {
        return Err(Diag::eval(
            pos,
            "ellipse() takes at most 7 positional arguments, in BOSL2's order \
`r, d, realign, circum, uniform, anchor, spin`",
        ));
    }
    let r = pick(args, "r", 0);
    let d = pick(args, "d", 1);
    if r.is_some() && d.is_some() {
        return Err(Diag::eval(pos, "ellipse(): give `r` or `d`, not both"));
    }
    let aliased = args.named("rx").is_some() || args.named("ry").is_some();
    if aliased && (r.is_some() || d.is_some()) {
        return Err(Diag::eval(
            pos,
            "ellipse(): give `r`/`d` or `rx`/`ry`, not both",
        ));
    }
    let radii = if let Some(v) = r {
        vector2(v, pos, "ellipse()", "r")?
    } else if let Some(v) = d {
        let half = vector2(v, pos, "ellipse()", "d")?;
        [half[0] / 2.0, half[1] / 2.0]
    } else {
        match (args.named("rx"), args.named("ry")) {
            (Some(x), Some(y)) => [
                number(x, pos, "ellipse()", "rx")?,
                number(y, pos, "ellipse()", "ry")?,
            ],
            (None, None) => [1.0, 1.0],
            _ => {
                return Err(Diag::eval(
                    pos,
                    "ellipse(): give both `rx` and `ry`, or one `r` (a number or [rx,ry])",
                ))
            }
        }
    };
    if radii[0] <= 0.0 || radii[1] <= 0.0 {
        return Err(Diag::eval(pos, "ellipse(): both radii must be positive"));
    }
    if flag(args, "uniform", 4) {
        return Err(Diag::eval(
            pos,
            "ellipse(): `uniform` re-spaces the sampled points until every side is the same length, \
which the importer does not do",
        ));
    }
    let sides = segs.of(radii[0].max(radii[1]));
    let sc = if flag(args, "circum", 3) {
        1.0 / (180.0 / sides).to_radians().cos()
    } else {
        1.0
    };
    let rx = radii[0] * sc;
    let ry = radii[1] * sc;
    let offset = if flag(args, "realign", 2) {
        180.0 / sides
    } else {
        0.0
    };
    let points: Vec<[f64; 2]> = (0..sides as u32)
        .map(|i| {
            let a = (360.0 - offset - f64::from(i) * 360.0 / sides).to_radians();
            [rx * a.cos(), ry * a.sin()]
        })
        .collect();
    Ok(Ellipse {
        points,
        radii: [rx, ry],
        anchor: anchor2(pick(args, "anchor", 5), pos, "ellipse()")?,
        spin: spin(args, pos, "ellipse()", 6)?,
    })
}

fn ring_path(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    known_args(
        args,
        pos,
        "ring()",
        &[
            "n",
            "ring_width",
            "r",
            "r1",
            "r2",
            "angle",
            "d",
            "d1",
            "d2",
            "cp",
            "points",
            "corner",
            "width",
            "thickness",
            "start",
            "long",
            "full",
            "cw",
            "ccw",
        ],
    )?;
    if args.positional.len() > 15 {
        return Err(Diag::eval(
            pos,
            "ring() takes at most 15 positional arguments, in BOSL2's order `n, ring_width, r, r1, \
r2, angle, d, d1, d2, cp, points, corner, width, thickness, start`",
        ));
    }
    if pick(args, "points", 10).is_some() {
        return Err(Diag::eval(
            pos,
            "ring(): `points` sizes the ring through given points, which the importer cannot resolve",
        ));
    }
    if pick(args, "corner", 11).is_some() {
        return Err(Diag::eval(
            pos,
            "ring(): `corner` fits the ring into a corner, which the importer cannot resolve",
        ));
    }
    if pick(args, "width", 12).is_some() || pick(args, "thickness", 13).is_some() {
        return Err(Diag::eval(
            pos,
            "ring(): `width` and `thickness` describe the ring from an arc segment, which the \
importer does not build",
        ));
    }
    for name in ["long", "cw", "ccw"] {
        if args.named(name).map(Value::truthy).unwrap_or(false) {
            return Err(Diag::eval(
                pos,
                format!(
                    "ring(): `{name}` picks the direction a partial ring sweeps, which needs a \
two-point `arc()`; the importer does not build it"
                ),
            ));
        }
    }
    let Some(angle) = pick(args, "angle", 5) else {
        if args.named("full").is_some_and(|v| !v.truthy()) {
            return Err(Diag::eval(
                pos,
                "ring(): `full=false` needs `angle` to bound the arc, and the importer builds only \
the partial ring that `angle` describes",
            ));
        }
        return Err(Diag::eval(
            pos,
            "ring() as a function returns a region of two paths (the outer circle and the inner \
one) when no `angle` is given, and the Geometry tree cannot carry a region; give `angle` for the \
single-path partial ring, or call `ring()` as a module",
        ));
    };
    let start_arg = match pick(args, "start", 14) {
        Some(v) => Some(number(v, pos, "ring()", "start")?),
        None => None,
    };
    let (start, sweep) = ring_sweep(angle, start_arg, pos)?;
    let n = match pick(args, "n", 0) {
        Some(v) => Some(number(v, pos, "ring()", "n")?),
        None => None,
    };
    let ring_width = match pick(args, "ring_width", 1) {
        Some(v) => Some(number(v, pos, "ring()", "ring_width")?),
        None => None,
    };
    let r = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r",
            radius_idx: 2,
            diameter: "d",
            diameter_idx: 6,
            alias: None,
        },
    )?;
    let r1 = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r1",
            radius_idx: 3,
            diameter: "d1",
            diameter_idx: 7,
            alias: None,
        },
    )?;
    let r2 = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r2",
            radius_idx: 4,
            diameter: "d2",
            diameter_idx: 8,
            alias: None,
        },
    )?;
    match (r1, r2) {
        (Some(a), Some(b)) => {
            if r.is_some() || ring_width.is_some() {
                return Err(Diag::eval(
                    pos,
                    "ring(): `r1`/`r2` already fix both edges of the ring, so `r`, `d` and \
`ring_width` cannot be given with them",
                ));
            }
            if a <= 0.0 || b <= 0.0 {
                return Err(Diag::eval(pos, "ring(): `r1` and `r2` must be positive"));
            }
        }
        (None, None) => {
            if r.is_none() || ring_width.is_none() {
                return Err(Diag::eval(
                    pos,
                    "ring(): give both `r1`/`r2`, or `r`/`d` with `ring_width`",
                ));
            }
        }
        _ => {
            return Err(Diag::eval(
                pos,
                "ring(): `r1`/`d1` and `r2`/`d2` come as a pair",
            ))
        }
    }
    let pass_r = r.or(r2).unwrap_or(0.0);
    if pass_r <= 0.0 {
        return Err(Diag::eval(pos, "ring(): the arc radius must be positive"));
    }
    let cp = cp2(pick(args, "cp", 9), pos, "ring()")?;
    let segs = segs_of(args, env);
    let second = match ring_width {
        Some(width) => SecondRadius::Width(width),
        None => SecondRadius::Radius(r.or(r1).unwrap_or(0.0)),
    };
    Ok(path_value(partial_ring_points(
        &PartialRing {
            n,
            radius: pass_r,
            second,
            start,
            sweep,
            cp,
        },
        &segs,
        pos,
    )?))
}

#[derive(Clone, Copy)]
enum SecondRadius {
    Width(f64),
    Radius(f64),
}

fn ring_sweep(angle: &Value, start_arg: Option<f64>, pos: Pos) -> Result<(f64, f64), Diag> {
    let (start, sweep) = match angle {
        Value::List(items) if items.len() == 2 => {
            if start_arg.is_some() {
                return Err(Diag::eval(
                    pos,
                    "ring(): `start` and a two-element `angle` both set the start of the arc",
                ));
            }
            let from = number(&items[0], pos, "ring()", "angle")?;
            let to = number(&items[1], pos, "ring()", "angle")?;
            (from, to - from)
        }
        other => (
            start_arg.unwrap_or(0.0),
            number(other, pos, "ring()", "angle")?,
        ),
    };
    if !sweep.is_finite() || sweep == 0.0 {
        return Err(Diag::eval(
            pos,
            "ring(): `angle` must sweep a non-zero, finite arc",
        ));
    }
    Ok((start, sweep))
}

struct PartialRing {
    n: Option<f64>,
    radius: f64,
    second: SecondRadius,
    start: f64,
    sweep: f64,
    cp: [f64; 2],
}

fn partial_ring_points(ring: &PartialRing, segs: &Segs, pos: Pos) -> Result<Vec<[f64; 2]>, Diag> {
    let PartialRing {
        n,
        radius: pass_r,
        second,
        start,
        sweep,
        cp,
    } = *ring;
    let base = arc_angle_points(n, pass_r, start, sweep, cp, segs, true);
    let base = if is_polygon_clockwise(&base) {
        base
    } else {
        reverse_polygon(base)
    };
    let center = base[0];
    let arc1 = base[1..].to_vec();
    let r_actual = norm2(sub2(center, arc1[0]));
    let new_r = match second {
        SecondRadius::Width(width) => r_actual + width,
        SecondRadius::Radius(r) => r,
    };
    if new_r <= 0.0 {
        return Err(Diag::eval(pos, "ring(): the ring radius must be positive"));
    }
    if (new_r - r_actual).abs() < EPSILON {
        return Err(Diag::eval(pos, "ring(): the ring has no width"));
    }
    let last = arc1.len() - 1;
    let mid = last / 2;
    let pts = [
        add2(center, scale2(unit2(sub2(arc1[0], center)), new_r)),
        add2(center, scale2(unit2(sub2(arc1[mid], center)), new_r)),
        add2(center, scale2(unit2(sub2(arc1[last], center)), new_r)),
    ];
    let through = arc_points_through(n, pts, segs, pos)?;
    let arc2 = if is_polygon_clockwise(&through) {
        through
    } else {
        reverse_polygon(through)
    };
    let mut out;
    if new_r > r_actual {
        out = arc2;
        let mut reversed = arc1;
        reversed.reverse();
        out.extend(reversed);
    } else {
        out = arc1;
        let mut reversed = arc2;
        reversed.reverse();
        out.extend(reversed);
    }
    Ok(out)
}

fn arc_path(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    known_args(
        args,
        pos,
        "arc()",
        &[
            "n",
            "r",
            "angle",
            "d",
            "cp",
            "points",
            "corner",
            "width",
            "thickness",
            "start",
            "wedge",
            "long",
            "cw",
            "ccw",
            "endpoint",
            "rounding",
        ],
    )?;
    if args.positional.len() > 10 {
        return Err(Diag::eval(
            pos,
            "arc() takes at most 10 positional arguments, in BOSL2's order `n, r, angle, d, cp, \
points, corner, width, thickness, start`",
        ));
    }
    for name in ["points", "corner", "width", "thickness", "rounding"] {
        if args.named(name).is_some() {
            return Err(Diag::eval(
                pos,
                format!(
                    "arc(): `{name}` fits or shapes the arc from other data, which the importer \
does not resolve; give `r`/`d` with `angle`"
                ),
            ));
        }
    }
    for name in ["long", "cw", "ccw"] {
        if args.named(name).map(Value::truthy).unwrap_or(false) {
            return Err(Diag::eval(
                pos,
                format!("arc(): `{name}` only picks the direction between two `points`"),
            ));
        }
    }
    if pick(args, "endpoint", 14).is_some_and(|v| !v.truthy()) {
        return Err(Diag::eval(
            pos,
            "arc(): `endpoint=false` drops the last point, which the importer does not build",
        ));
    }
    let Some(angle) = pick(args, "angle", 2) else {
        return Err(Diag::eval(
            pos,
            "arc() needs `angle` (or `points`, `corner`, or `width` with `thickness`, which the \
importer does not resolve)",
        ));
    };
    let start_arg = match pick(args, "start", 9) {
        Some(v) => Some(number(v, pos, "arc()", "start")?),
        None => None,
    };
    let (start, sweep) = match angle {
        Value::List(items) if items.len() == 2 => {
            if start_arg.is_some() {
                return Err(Diag::eval(
                    pos,
                    "arc(): `start` and a two-element `angle` both set the start of the arc",
                ));
            }
            let from = number(&items[0], pos, "arc()", "angle")?;
            let to = number(&items[1], pos, "arc()", "angle")?;
            (from, to - from)
        }
        other => (
            start_arg.unwrap_or(0.0),
            number(other, pos, "arc()", "angle")?,
        ),
    };
    if !sweep.is_finite() || sweep == 0.0 {
        return Err(Diag::eval(
            pos,
            "arc(): `angle` must sweep a non-zero, finite arc",
        ));
    }
    let radius = radius_arg(
        args,
        pos,
        "arc()",
        &RadiusSpec {
            radius: "r",
            radius_idx: 1,
            diameter: "d",
            diameter_idx: 3,
            alias: None,
        },
    )?
    .ok_or_else(|| Diag::eval(pos, "arc() needs `r` or `d`"))?;
    if radius <= 0.0 {
        return Err(Diag::eval(pos, "arc(): the radius must be positive"));
    }
    let n = match pick(args, "n", 0) {
        Some(v) => Some(number(v, pos, "arc()", "n")?),
        None => None,
    };
    let cp = cp2(pick(args, "cp", 4), pos, "arc()")?;
    let wedge = flag(args, "wedge", 10);
    let points = arc_angle_points(n, radius, start, sweep, cp, &segs_of(args, env), wedge);
    if wedge {
        return Ok(path_value(points));
    }
    let curve = if (sweep.abs() - 360.0).abs() < EPSILON {
        SpineCurve::Circle {
            center: [cp[0], cp[1], 0.0],
            normal: [0.0, 0.0, 1.0],
            radius,
        }
    } else {
        let pt_at = |deg: f64| {
            let rad = deg.to_radians();
            [cp[0] + radius * rad.cos(), cp[1] + radius * rad.sin(), 0.0]
        };
        SpineCurve::Arc {
            start: pt_at(start),
            mid: pt_at(start + sweep * 0.5),
            end: pt_at(start + sweep),
        }
    };
    Ok(Value::path(path_value(points), None, Some(curve)))
}

pub(super) fn arc_angle_points(
    n: Option<f64>,
    radius: f64,
    start: f64,
    sweep: f64,
    cp: [f64; 2],
    segs: &Segs,
    wedge: bool,
) -> Vec<[f64; 2]> {
    let count = match n {
        Some(n) => n,
        None => (segs.of(radius) * sweep.abs() / 360.0).ceil().max(3.0),
    };
    let count = count.max(2.0);
    let last = (count - 1.0).max(1.0);
    let mut out = Vec::with_capacity(count as usize + 1);
    if wedge {
        out.push(cp);
    }
    for i in 0..count as usize {
        let theta = (start + sweep * i as f64 / last).to_radians();
        out.push([cp[0] + radius * theta.cos(), cp[1] + radius * theta.sin()]);
    }
    out
}

fn arc_points_through(
    n: Option<f64>,
    points: [[f64; 2]; 3],
    segs: &Segs,
    pos: Pos,
) -> Result<Vec<[f64; 2]>, Diag> {
    let p0 = points[0];
    let p1 = points[1];
    let p2 = points[2];
    let Some(cp) = circumcenter(p0, p1, p2) else {
        return Err(Diag::eval(
            pos,
            "ring(): the arc through its three points is collinear, so it has no center",
        ));
    };
    let dir = det2(sub2(p1, p0), sub2(p2, p1)) > 0.0;
    let (first, second) = if dir { (p0, p2) } else { (p2, p0) };
    let radius = norm2(sub2(first, cp));
    let theta_start = (first[1] - cp[1]).atan2(first[0] - cp[0]).to_degrees();
    let theta_end = (second[1] - cp[1]).atan2(second[0] - cp[0]).to_degrees();
    let span = posmod(theta_end - theta_start, 360.0);
    let (start, sweep) = if dir {
        (theta_start, span)
    } else {
        (theta_start + span, -span)
    };
    let mid = arc_angle_points(n, radius, start, sweep, cp, segs, false);
    let mut out = Vec::with_capacity(mid.len());
    out.push(p0);
    out.extend(
        mid.iter()
            .skip(1)
            .take(mid.len().saturating_sub(2))
            .copied(),
    );
    out.push(p2);
    Ok(out)
}

fn circumcenter(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<[f64; 2]> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < EPSILON {
        return None;
    }
    let aa = a[0] * a[0] + a[1] * a[1];
    let bb = b[0] * b[0] + b[1] * b[1];
    let cc = c[0] * c[0] + c[1] * c[1];
    Some([
        (aa * (b[1] - c[1]) + bb * (c[1] - a[1]) + cc * (a[1] - b[1])) / d,
        (aa * (c[0] - b[0]) + bb * (a[0] - c[0]) + cc * (b[0] - a[0])) / d,
    ])
}

fn is_polygon_clockwise(poly: &[[f64; 2]]) -> bool {
    let min_x = poly.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let lowest: Vec<usize> = (0..poly.len()).filter(|&i| poly[i][0] == min_x).collect();
    let min_y = lowest
        .iter()
        .map(|&i| poly[i][1])
        .fold(f64::INFINITY, f64::min);
    let extreme = lowest
        .iter()
        .copied()
        .find(|&i| poly[i][1] == min_y)
        .unwrap_or(0);
    let len = poly.len();
    let cur = poly[extreme];
    let next = poly[(extreme + 1) % len];
    let prev = poly[(extreme + len - 1) % len];
    det2(sub2(next, cur), sub2(prev, cur)) < 0.0
}

fn reverse_polygon(poly: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut out = Vec::with_capacity(poly.len());
    out.push(poly[0]);
    out.extend(poly[1..].iter().rev().copied());
    out
}

fn round_corners_path(
    ev: &mut Evaluator,
    args: &EArgs,
    pos: Pos,
    env: &Env,
) -> Result<Value, Diag> {
    let rounded = rounded_corners(
        ev,
        args,
        pos,
        &segs_of(args, env),
        &[
            "path", "method", "radius", "r", "cut", "joint", "width", "k", "closed", "verbose",
        ],
    )?;
    Ok(path_value(rounded))
}

fn path_value(points: Vec<[f64; 2]>) -> Value {
    Value::list(
        points
            .into_iter()
            .map(|p| Value::list(vec![Value::Num(p[0]), Value::Num(p[1])]))
            .collect(),
    )
}

fn translate_path(points: &[[f64; 2]], by: [f64; 2]) -> Vec<[f64; 2]> {
    points.iter().map(|p| add2(*p, by)).collect()
}

fn rotate_path(points: &[[f64; 2]], degrees: f64) -> Vec<[f64; 2]> {
    if degrees == 0.0 {
        return points.to_vec();
    }
    let radians = degrees.to_radians();
    let (sin, cos) = radians.sin_cos();
    points
        .iter()
        .map(|p| [p[0] * cos - p[1] * sin, p[0] * sin + p[1] * cos])
        .collect()
}

fn cp2(v: Option<&Value>, pos: Pos, ctx: &str) -> Result<[f64; 2], Diag> {
    match v {
        None => Ok([0.0, 0.0]),
        Some(v) => v
            .as_vec2(false)
            .map_err(|e| Diag::eval(pos, format!("{ctx}: `cp` {e}"))),
    }
}

fn det2(u: [f64; 2], v: [f64; 2]) -> f64 {
    u[0] * v[1] - u[1] * v[0]
}

pub(super) fn posmod(x: f64, m: f64) -> f64 {
    let r = x % m;
    if r < 0.0 {
        r + m
    } else {
        r
    }
}

fn rect(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    known_args(
        args,
        pos,
        "rect()",
        &[
            "size",
            "center",
            "anchor",
            "spin",
            "rounding",
            "chamfer",
            "atype",
            "corner_flip",
            "edges",
            "except",
        ],
    )?;
    if args.positional.len() > 7 {
        return Err(Diag::eval(
            pos,
            "rect() takes at most 7 positional arguments, in BOSL2's order \
`size, rounding, atype, chamfer, anchor, spin, corner_flip`",
        ));
    }
    for name in ["edges", "except"] {
        if args.named(name).is_some() {
            return Err(Diag::eval(
                pos,
                format!(
                    "rect(): `{name}` is not an argument of BOSL2's rect(), which selects corners \
with the four-entry `rounding` and `chamfer` lists, in the order [X+Y+, X-Y+, X-Y-, X+Y-]; \
OpenSCAD warns that `{name}` is not a parameter and shapes all four corners, so the importer \
refuses rather than shape the wrong ones"
                ),
            ));
        }
    }
    let size = match pick(args, "size", 0) {
        Some(v) => v
            .as_vec2(true)
            .map_err(|e| Diag::eval(pos, format!("rect(): `size` {e}")))?,
        None => [1.0, 1.0],
    };
    if size[0] <= 0.0 || size[1] <= 0.0 {
        return Err(Diag::eval(
            pos,
            "rect(): `size` must be positive in both directions; BOSL2's empty rectangle \
has no Geometry-tree op",
        ));
    }
    let rounding = rect_sizes(pick(args, "rounding", 1), pos, "rounding")?;
    let chamfer = rect_sizes(pick(args, "chamfer", 3), pos, "chamfer")?;
    if let Some(corner) =
        (0..4).find(|i| rounding[*i].abs() >= EPSILON && chamfer[*i].abs() >= EPSILON)
    {
        return Err(Diag::eval(
            pos,
            format!(
                "rect(): `rounding` and `chamfer` are both given at corner {}, where BOSL2 asserts \
\"Cannot specify chamfer and rounding at the same corner\"; give one of them per corner",
                CORNER_NAMES[corner]
            ),
        ));
    }
    if rect_flips(pick(args, "corner_flip", 6), pos)?
        .iter()
        .any(|f| *f)
    {
        return Err(Diag::eval(
            pos,
            "rect(): `corner_flip` turns a corner's rounding curve inside out and points a chamfer \
spike the other way, which the importer does not build",
        ));
    }
    let perim = match pick(args, "atype", 2) {
        None => false,
        Some(v) => match v.as_str() {
            Some("box") => false,
            Some("perim") => true,
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "rect(): `atype` must be \"box\" or \"perim\", got {}",
                        other.unwrap_or(v.type_name())
                    ),
                ))
            }
        },
    };
    let center = args.named("center").map(Value::truthy).unwrap_or(true);
    let spin = spin(args, pos, "rect()", 5)?;
    let anchor = shape_anchor2(pick(args, "anchor", 4), pos, "rect()", spin)?;
    if !center && anchor != [0.0, 0.0] {
        return Err(Diag::eval(
            pos,
            "rect(): `center=false` already places the rectangle between the origin and `size`, \
so it cannot also be anchored",
        ));
    }
    let rounded = rounding
        .iter()
        .chain(chamfer.iter())
        .any(|value| *value != 0.0);
    let mut s;
    let mut shift = [0.0, 0.0];
    if rounded {
        let path = rect_path(size, rounding, chamfer, perim, &segs_of(args, env), pos)?;
        shift = if center {
            let corner = [anchor[0] * size[0] / 2.0, anchor[1] * size[1] / 2.0];
            let point = rect_anchor_point(anchor, path.anchors).unwrap_or(corner);
            [-point[0], -point[1]]
        } else {
            [size[0] / 2.0, size[1] / 2.0]
        };
        s = Shape::Polygon(path.points);
    } else {
        s = Shape::Square { size, center };
        if center {
            shift = [-anchor[0] * size[0] / 2.0, -anchor[1] * size[1] / 2.0];
        }
    }
    let parent = if perim {
        attachments::Parent::Unmeasurable(
            "`rect(atype=\"perim\")` puts its corner anchors on the rounded or chamfered perimeter \
             rather than on the rectangle's corners, and the importer does not measure those points",
        )
    } else if center {
        attachments::Parent::Measured(attachments::trapezoid(size))
    } else {
        attachments::Parent::Unmeasurable(
            "`rect(center=false)` is an importer extension BOSL2's rect() has no such argument for, \
             and it leaves the rectangle between the origin and `size` while BOSL2's rectangle \
             anchors are measured from the centre of `size`",
        )
    };
    if let Some(c) = children_union(ev, children, env, parent)? {
        s = s.union(c);
    }
    if shift != [0.0, 0.0] {
        s = s.translate([shift[0], shift[1], 0.0]);
    }
    Ok(Some(s.rotate([0.0, 0.0, spin])))
}

const QUADPOS: [[f64; 2]; 4] = [[1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0], [1.0, -1.0]];

const QUADORDER: [usize; 4] = [3, 2, 1, 0];

const CORNER_NAMES: [&str; 4] = ["X+Y+", "X-Y+", "X-Y-", "X+Y-"];

fn rect_sizes(v: Option<&Value>, pos: Pos, name: &str) -> Result<[f64; 4], Diag> {
    let Some(v) = v else {
        return Ok([0.0; 4]);
    };
    let sizes = match v {
        Value::List(items) => {
            if items.len() != 4 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "rect(): `{name}` must be a number or a four-entry list, one per corner in \
BOSL2's order [X+Y+, X-Y+, X-Y-, X+Y-], got {} entries",
                        items.len()
                    ),
                ));
            }
            let mut out = [0.0; 4];
            for (i, item) in items.iter().enumerate() {
                out[i] = number(item, pos, "rect()", name)?;
            }
            out
        }
        other => [number(other, pos, "rect()", name)?; 4],
    };
    if let Some((i, size)) = sizes.iter().enumerate().find(|(_, size)| **size < 0.0) {
        return Err(Diag::eval(
            pos,
            format!(
                "rect(): `{name}` is {size} at corner {}, and a negative value grows an external \
spike there, which the importer does not build",
                CORNER_NAMES[i]
            ),
        ));
    }
    Ok(sizes)
}

fn rect_flips(v: Option<&Value>, pos: Pos) -> Result<[bool; 4], Diag> {
    let Some(v) = v else {
        return Ok([false; 4]);
    };
    match v {
        Value::List(items) => {
            if items.len() != 4 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "rect(): `corner_flip` must be a boolean or a four-entry list, one per \
corner in BOSL2's order [X+Y+, X-Y+, X-Y-, X+Y-], got {} entries",
                        items.len()
                    ),
                ));
            }
            Ok(std::array::from_fn(|i| items[i].truthy()))
        }
        other => Ok([other.truthy(); 4]),
    }
}

struct RectPath {
    points: Vec<[f64; 2]>,
    anchors: [Option<[f64; 2]>; 4],
}

fn rect_path(
    size: [f64; 2],
    rounding: [f64; 4],
    chamfer: [f64; 4],
    perim: bool,
    segs: &Segs,
    pos: Pos,
) -> Result<RectPath, Diag> {
    let insets: [f64; 4] = std::array::from_fn(|i| {
        if chamfer[i].abs() >= EPSILON {
            chamfer[i]
        } else if rounding[i].abs() >= EPSILON {
            rounding[i]
        } else {
            0.0
        }
    });
    if insets[0] + insets[1] > size[0] || insets[2] + insets[3] > size[0] {
        return Err(Diag::eval(
            pos,
            "rect(): the roundings and chamfers exceed the rectangle's width, where BOSL2 asserts \
\"Requested roundings and/or chamfers exceed the rect width.\"",
        ));
    }
    if insets[0] + insets[3] > size[1] || insets[1] + insets[2] > size[1] {
        return Err(Diag::eval(
            pos,
            "rect(): the roundings and chamfers exceed the rectangle's height, where BOSL2 asserts \
\"Requested roundings and/or chamfers exceed the rect height.\"",
        ));
    }
    let mut points = Vec::new();
    let mut overrides = [None; 4];
    for quad in QUADORDER {
        let qpos = QUADPOS[quad];
        let inset = insets[quad];
        let center = [
            (size[0] / 2.0 - inset) * qpos[0],
            (size[1] / 2.0 - inset) * qpos[1],
        ];
        let corner: Vec<[f64; 2]> = if chamfer[quad].abs() >= EPSILON {
            vec![[0.0, inset], [inset, 0.0]]
        } else if rounding[quad].abs() >= EPSILON {
            let verts = (segs.of(inset) / 4.0).round().max(1.0);
            let step = 90.0 / verts;
            (0..=verts as usize)
                .map(|j| {
                    let a = (90.0 - j as f64 * step).to_radians();
                    [inset * a.cos(), inset * a.sin()]
                })
                .collect()
        } else {
            vec![[0.0, 0.0]]
        };
        let placed: Vec<[f64; 2]> = corner
            .iter()
            .map(|p| [p[0] * qpos[0], p[1] * qpos[1]])
            .collect();
        let placed = if qpos[0] * qpos[1] < 0.0 {
            placed.into_iter().rev().collect()
        } else {
            placed
        };
        points.extend(placed.iter().map(|p| add2(center, *p)));
        if perim && inset != 0.0 {
            overrides[quad] = Some(add2(center, corner_anchor(&placed, qpos, pos)?));
        }
    }
    Ok(RectPath {
        points: dedup_closed(points),
        anchors: overrides,
    })
}

fn corner_anchor(corner: &[[f64; 2]], qpos: [f64; 2], pos: Pos) -> Result<[f64; 2], Diag> {
    let line = [-qpos[0], -qpos[1]];
    let mut found = Vec::new();
    for pair in corner.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        let denominator = det2(sub2(start, end), line);
        if denominator.abs() < EPSILON {
            continue;
        }
        let t = det2(start, line) / denominator;
        if !(-EPSILON..=1.0 + EPSILON).contains(&t) {
            continue;
        }
        let isect = add2(start, scale2(sub2(end, start), t));
        if !approx2(isect, start) {
            found.push(isect);
        }
    }
    match found.len() {
        1 => Ok(found[0]),
        _ => Err(Diag::eval(
            pos,
            "rect(): `atype=\"perim\"` places the corner anchors on the rounded or chamfered \
perimeter, and this corner has no single point there, where BOSL2 asserts \"Cannot find corner \
point to anchor\"",
        )),
    }
}

fn rect_anchor_point(anchor: [f64; 2], overrides: [Option<[f64; 2]>; 4]) -> Option<[f64; 2]> {
    if anchor[0] == 0.0 || anchor[1] == 0.0 {
        return None;
    }
    let quad = QUADPOS
        .iter()
        .position(|qpos| qpos[0] == anchor[0] && qpos[1] == anchor[1])?;
    overrides[quad]
}

fn dedup_closed(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let last = points.len();
    (0..last)
        .filter(|i| !approx2(points[*i], points[(i + 1) % last]))
        .map(|i| points[i])
        .collect()
}

fn ring(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    known_args(
        args,
        pos,
        "ring()",
        &[
            "n",
            "ring_width",
            "r",
            "r1",
            "r2",
            "angle",
            "d",
            "d1",
            "d2",
            "cp",
            "points",
            "corner",
            "width",
            "thickness",
            "start",
            "long",
            "full",
            "cw",
            "ccw",
            "anchor",
            "spin",
            "id",
            "od",
        ],
    )?;
    if args.positional.len() > 9 {
        return Err(Diag::eval(
            pos,
            "ring() takes `n`, `ring_width`, `r`, `r1`, `r2`, `angle`, `d`, `d1` and `d2` \
positionally, and nothing beyond them",
        ));
    }
    refuse_named(
        args,
        pos,
        &[
            (
                "cp",
                "ring(): `cp` offsets the ring, which needs an explicit `translate()` in the Geometry tree",
            ),
            (
                "points",
                "ring(): `points` sizes the ring through given points, which the importer cannot resolve",
            ),
            (
                "corner",
                "ring(): `corner` fits the ring into a corner, which the importer cannot resolve",
            ),
            (
                "width",
                "ring(): `width` and `thickness` describe the ring from an arc, which the importer does not build",
            ),
            (
                "thickness",
                "ring(): `width` and `thickness` describe the ring from an arc, which the importer does not build",
            ),
        ],
    )?;
    for name in ["long", "cw", "ccw"] {
        if args.named(name).map(Value::truthy).unwrap_or(false) {
            return Err(Diag::eval(
                pos,
                format!(
                    "ring(): `{name}` picks the direction a partial ring sweeps, which BOSL2 allows \
only alongside a two-point `arc()`; the importer does not build it"
                ),
            ));
        }
    }
    let angle = pick(args, "angle", 5);
    let start_arg = match pick(args, "start", 14) {
        Some(v) => Some(number(v, pos, "ring()", "start")?),
        None => None,
    };
    if angle.is_none() {
        if start_arg.is_some() {
            return Err(Diag::eval(
                pos,
                "ring(): `start` needs `angle`, which bounds the arc it starts; without `angle` the \
ring is full and has no start",
            ));
        }
        if args.named("full").is_some_and(|v| !v.truthy()) {
            return Err(Diag::eval(
                pos,
                "ring(): `full=false` needs `angle` to bound the arc; without it BOSL2 has no arc to \
build and asserts",
            ));
        }
    }
    let n = match pick(args, "n", 0) {
        Some(v) => Some(number(v, pos, "ring()", "n")?),
        None => None,
    };
    let ring_width = match pick(args, "ring_width", 1) {
        Some(v) => Some(number(v, pos, "ring()", "ring_width")?),
        None => None,
    };
    let r = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r",
            radius_idx: 2,
            diameter: "d",
            diameter_idx: 6,
            alias: None,
        },
    )?;
    let r1 = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r1",
            radius_idx: 3,
            diameter: "d1",
            diameter_idx: 7,
            alias: Some("id"),
        },
    )?;
    let r2 = radius_arg(
        args,
        pos,
        "ring()",
        &RadiusSpec {
            radius: "r2",
            radius_idx: 4,
            diameter: "d2",
            diameter_idx: 8,
            alias: Some("od"),
        },
    )?;
    let (inner, outer) = match (r1, r2) {
        (None, None) => {
            let Some(r) = r else {
                return Err(Diag::eval(
                    pos,
                    "ring() needs either both `r1`/`d1` and `r2`/`d2`, or `r`/`d` with `ring_width`",
                ));
            };
            let Some(width) = ring_width else {
                return Err(Diag::eval(
                    pos,
                    "ring(): `r`/`d` defines only one edge of the ring; give `ring_width` too",
                ));
            };
            (r.min(r + width), r.max(r + width))
        }
        (Some(a), Some(b)) => {
            if r.is_some() || ring_width.is_some() {
                return Err(Diag::eval(
                    pos,
                    "ring(): `r1`/`r2` already fix both edges of the ring, so `r`, `d` and \
`ring_width` cannot be given with them",
                ));
            }
            (a.min(b), a.max(b))
        }
        _ => {
            return Err(Diag::eval(
                pos,
                "ring(): `r1`/`d1` and `r2`/`d2` come as a pair",
            ))
        }
    };
    if inner <= 0.0 {
        return Err(Diag::eval(pos, "ring(): the inner radius must be positive"));
    }
    if inner >= outer {
        return Err(Diag::eval(
            pos,
            "ring(): the inner and outer radii are equal, so the ring has no width",
        ));
    }
    let spin = spin(args, pos, "ring()", 20)?;
    let anchor = shape_anchor2(args.named("anchor"), pos, "ring()", spin)?;
    if anchor != [0.0, 0.0] {
        let why = match angle {
            None => {
                "a full ring is built around the origin, so `anchor` can only be [0,0] \
(the BOSL2 default); wrap the ring in `translate()` otherwise"
            }
            Some(_) => {
                "a partial ring is built around the origin, and BOSL2 resolves an anchor on a path by \
intersecting the anchor ray with the ring's outline, which the importer does not do, so `anchor` can \
only be [0,0] (the BOSL2 default); wrap the ring in `translate()` otherwise"
            }
        };
        return Err(Diag::eval(pos, format!("ring(): {why}")));
    }
    let segments = circle_segments(args, env, n);
    let mut s = match angle {
        None => full_ring(inner, outer, segments),
        Some(angle) => {
            let (start, sweep) = ring_sweep(angle, start_arg, pos)?;
            if sweep.abs() == 360.0 {
                full_ring(inner, outer, segments)
            } else if sweep.abs() > 360.0 {
                return Err(Diag::eval(
                    pos,
                    "ring(): `angle` sweeps more than a full turn, which BOSL2 draws as a polygon that \
overlaps itself; the importer does not build a self-overlapping region",
                ));
            } else {
                let (pass_r, second) = match (r1, r2) {
                    (Some(a), Some(b)) => (b, SecondRadius::Radius(a)),
                    _ => (
                        r.unwrap_or(0.0),
                        SecondRadius::Width(ring_width.unwrap_or(0.0)),
                    ),
                };
                Shape::Polygon(partial_ring_points(
                    &PartialRing {
                        n,
                        radius: pass_r,
                        second,
                        start,
                        sweep,
                        cp: [0.0, 0.0],
                    },
                    &segs_of(args, env),
                    pos,
                )?)
            }
        }
    };
    let parent = attachments::Parent::Unmeasurable(
        "a ring is a 2D region of two paths, and BOSL2 measures its anchors by intersecting the \
         anchor direction with those paths; the importer does not intersect them",
    );
    if let Some(c) = children_union(ev, children, env, parent)? {
        s = s.union(c);
    }
    Ok(Some(s.rotate([0.0, 0.0, spin])))
}

fn full_ring(inner: f64, outer: f64, segments: u32) -> Shape {
    Shape::Circle {
        radius: outer,
        segments,
    }
    .difference(Shape::Circle {
        radius: inner,
        segments,
    })
}

fn ellipse(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let e = ellipse_points(args, &segs_of(args, env), pos)?;
    let anchor = match attachments::anchor_override_2d(e.spin, pos, "ellipse()")? {
        Some(anchor) => anchor,
        None => e.anchor,
    };
    let mut s = Shape::Polygon(e.points);
    let parent = attachments::Parent::Measured(attachments::ellipse(e.radii));
    if let Some(c) = children_union(ev, children, env, parent)? {
        s = s.union(c);
    }
    s = s.translate([-anchor[0] * e.radii[0], -anchor[1] * e.radii[1], 0.0]);
    Ok(Some(s.rotate([0.0, 0.0, e.spin])))
}

fn round_corners(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    if !children.is_empty() {
        return Err(Diag::eval(
            pos,
            "round_corners() is a path function in BOSL2, not a shape module: calling it as a module \
             asserts false and renders nothing, so the importer refuses children rather than place \
             them somewhere BOSL2 would not",
        ));
    }
    let rounded = rounded_corners(
        ev,
        args,
        pos,
        &segs_of(args, env),
        &[
            "points", "path", "method", "radius", "r", "cut", "joint", "width", "k", "closed",
            "verbose",
        ],
    )?;
    Ok(Some(Shape::Polygon(rounded)))
}

fn rounded_corners(
    ev: &mut Evaluator,
    args: &EArgs,
    pos: Pos,
    segs: &Segs,
    allowed: &[&str],
) -> Result<Vec<[f64; 2]>, Diag> {
    known_args(args, pos, "round_corners()", allowed)?;
    if args.positional.len() > 10 {
        return Err(Diag::eval(
            pos,
            "round_corners() takes at most 10 positional arguments, in BOSL2's order \
`path, method, radius, r, cut, joint, width, k, closed, verbose`",
        ));
    }
    let path = args
        .named("path")
        .or_else(|| args.named("points"))
        .or_else(|| args.pos(0))
        .ok_or_else(|| Diag::eval(pos, "round_corners() needs `path`, a path of [x,y] pairs"))?;
    let points = path2(path, pos, "round_corners()")?;
    let method = match pick(args, "method", 1) {
        None => Method::Circle,
        Some(v) => match v.as_str() {
            Some("circle") => Method::Circle,
            Some("chamfer") => Method::Chamfer,
            Some("smooth") => {
                return Err(Diag::eval(
                    pos,
                    "round_corners(): `method=\"smooth\"` builds Bézier corners, which the importer \
does not implement",
                ))
            }
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "round_corners(): `method` must be \"circle\", \"chamfer\" or \"smooth\", got {}",
                        other.unwrap_or(v.type_name())
                    ),
                ))
            }
        },
    };
    if args.named("k").is_some() {
        return Err(Diag::eval(
            pos,
            "round_corners(): `k` only tunes `method=\"smooth\"`, which the importer does not implement",
        ));
    }
    let mut chosen: Option<(Rounding, &Value)> = None;
    for (name, idx, measure) in [
        ("radius", 2, Measure::Radius),
        ("r", 3, Measure::Radius),
        ("cut", 4, Measure::Cut),
        ("joint", 5, Measure::Joint),
        ("width", 6, Measure::Width),
    ] {
        if let Some(v) = pick(args, name, idx).filter(|v| !v.is_undef()) {
            if chosen.is_some() {
                return Err(Diag::eval(
                    pos,
                    "round_corners(): give exactly one of `radius`, `cut`, `joint` and `width`",
                ));
            }
            chosen = Some((
                Rounding {
                    method,
                    measure,
                    name,
                },
                v,
            ));
        }
    }
    let Some((rounding, size)) = chosen else {
        return Err(Diag::eval(
            pos,
            "round_corners(): give one of `radius`, `cut`, `joint` or `width` to size the corners",
        ));
    };
    if rounding.measure == Measure::Radius && method == Method::Chamfer {
        return Err(Diag::eval(
            pos,
            "round_corners(): `radius` only sizes `method=\"circle\"` corners; use `cut`, `joint` or \
`width` for a chamfer",
        ));
    }
    if rounding.measure == Measure::Width && method == Method::Circle {
        return Err(Diag::eval(
            pos,
            "round_corners(): `width` only sizes `method=\"chamfer\"` corners; use `radius`, `cut` or \
`joint` for a circular rounding",
        ));
    }
    let closed = pick(args, "closed", 8).map(Value::truthy).unwrap_or(true);
    let verbose = flag(args, "verbose", 9);
    let (rounded, factors) = rounded_path(&points, rounding, size, closed, segs, pos)?;
    if verbose {
        ev.warn(
            pos,
            format!("round_corners(): roundover scale factors {factors:?}"),
        );
    }
    Ok(rounded)
}

fn rounded_path(
    points: &[[f64; 2]],
    rounding: Rounding,
    size: &Value,
    closed: bool,
    segs: &Segs,
    pos: Pos,
) -> Result<(Vec<[f64; 2]>, Vec<f64>), Diag> {
    let l = points.len();
    if l < 3 {
        return Err(Diag::eval(
            pos,
            format!("round_corners(): a path with {l} points has no corners to round"),
        ));
    }
    let parm = round_sizes(size, l, closed, pos)?;
    let mut dk = vec![(0.0, 0.0); l];
    for i in 0..l {
        if (!closed && (i == 0 || i == l - 1)) || parm[i] == 0.0 {
            continue;
        }
        let prev = points[wrap(i as isize - 1, l)];
        let corner = points[i];
        let next = points[wrap(i as isize + 1, l)];
        if approx2(prev, corner) || approx2(corner, next) {
            return Err(Diag::eval(
                pos,
                format!(
                    "round_corners(): the point at index {i} is repeated, so a nonzero rounding there \
has no direction"
                ),
            ));
        }
        let half = angle_at(prev, corner, next) / 2.0;
        if half < EPSILON {
            return Err(Diag::eval(
                pos,
                format!("round_corners(): the path turns back on itself at index {i}"),
            ));
        }
        dk[i] = corner_dk(parm[i], half, rounding, pos)?;
    }
    let lengths: Vec<f64> = (0..=l)
        .map(|i| {
            norm2(sub2(
                points[wrap(i as isize, l)],
                points[wrap(i as isize - 1, l)],
            ))
        })
        .collect();
    let mut factors = Vec::new();
    for i in 0..l {
        if !closed && (i == 0 || i == l - 1) {
            continue;
        }
        let before = dk[wrap(i as isize - 1, l)].0 + dk[i].0;
        let after = dk[i].0 + dk[wrap(i as isize + 1, l)].0;
        factors.push(ratio(lengths[i], before).min(ratio(lengths[i + 1], after)));
    }
    if let Some(bad) = factors.iter().find(|f| **f < 1.0) {
        return Err(Diag::eval(
            pos,
            format!(
                "round_corners(): the roundovers are too big for the path; one corner would need a \
scale factor of {bad}"
            ),
        ));
    }
    let mut out = Vec::new();
    for (i, point) in points.iter().enumerate() {
        if dk[i].0 == 0.0 {
            out.push(*point);
            continue;
        }
        let corner = corner_points(
            points[wrap(i as isize - 1, l)],
            *point,
            points[wrap(i as isize + 1, l)],
            dk[i],
            rounding,
            segs,
            pos,
        )?;
        out.extend(corner);
    }
    let out = dedup(out);
    if out.len() < 3 {
        return Err(Diag::eval(
            pos,
            "round_corners(): the rounded path has fewer than 3 points",
        ));
    }
    Ok((out, factors))
}

fn round_sizes(size: &Value, l: usize, closed: bool, pos: Pos) -> Result<Vec<f64>, Diag> {
    let items = match size {
        Value::List(items) => (**items).clone(),
        other => {
            let n = number(other, pos, "round_corners()", "radius")?;
            return checked_sizes(vec![n; l], pos);
        }
    };
    let mut out = Vec::with_capacity(l);
    for item in &items {
        out.push(number(item, pos, "round_corners()", "radius")?);
    }
    if out.len() == l {
        return checked_sizes(out, pos);
    }
    if !closed && out.len() + 2 == l {
        out.insert(0, 0.0);
        out.push(0.0);
        return checked_sizes(out, pos);
    }
    Err(Diag::eval(
        pos,
        format!(
            "round_corners(): the rounding size has {} entries, but the path has {l} points",
            out.len()
        ),
    ))
}

fn checked_sizes(sizes: Vec<f64>, pos: Pos) -> Result<Vec<f64>, Diag> {
    if let Some(bad) = sizes.iter().find(|s| **s < 0.0) {
        return Err(Diag::eval(
            pos,
            format!("round_corners(): the rounding size {bad} is negative"),
        ));
    }
    Ok(sizes)
}

fn corner_dk(parm: f64, half: f64, rounding: Rounding, pos: Pos) -> Result<(f64, f64), Diag> {
    let deg = half.to_radians();
    let (d, r) = match (rounding.method, rounding.measure) {
        (Method::Circle, Measure::Radius) => (parm / deg.tan(), parm),
        (Method::Circle, Measure::Cut) => {
            let radius = parm / (1.0 / deg.sin() - 1.0);
            (radius / deg.tan(), radius)
        }
        (Method::Circle, Measure::Joint) => (parm, parm * deg.tan()),
        (Method::Chamfer, Measure::Cut) => (parm / deg.cos(), 0.0),
        (Method::Chamfer, Measure::Joint) => (parm, 0.0),
        (Method::Chamfer, Measure::Width) => (parm / deg.sin() / 2.0, 0.0),
        _ => {
            return Err(Diag::eval(
                pos,
                format!(
                    "round_corners(): `{}` cannot size a {:?} corner",
                    rounding.name, rounding.method
                ),
            ))
        }
    };
    if !d.is_finite() || !r.is_finite() || d < 0.0 || r < 0.0 {
        return Err(Diag::eval(
            pos,
            format!(
                "round_corners(): `{}={parm}` does not fit a corner that turns {} degrees",
                rounding.name,
                2.0 * half
            ),
        ));
    }
    Ok((d, r))
}

fn corner_points(
    prev: [f64; 2],
    corner: [f64; 2],
    next: [f64; 2],
    dk: (f64, f64),
    rounding: Rounding,
    segs: &Segs,
    pos: Pos,
) -> Result<Vec<[f64; 2]>, Diag> {
    let (d, r) = dk;
    let prev_dir = unit2(sub2(prev, corner));
    let next_dir = unit2(sub2(next, corner));
    let start = add2(corner, scale2(prev_dir, d));
    let end = add2(corner, scale2(next_dir, d));
    if rounding.method == Method::Chamfer {
        return Ok(vec![start, end]);
    }
    let half = angle_at(prev, corner, next) / 2.0;
    if (half - 90.0).abs() < EPSILON {
        return Ok(vec![start, end]);
    }
    let center = add2(
        corner,
        scale2(unit2(add2(prev_dir, next_dir)), r / half.to_radians().sin()),
    );
    let n = ((90.0 - half) / 180.0 * segs.of(r)).ceil().max(3.0) as usize;
    arc_points(center, start, end, n, pos)
}

fn arc_points(
    center: [f64; 2],
    start: [f64; 2],
    end: [f64; 2],
    n: usize,
    pos: Pos,
) -> Result<Vec<[f64; 2]>, Diag> {
    let v1 = sub2(start, center);
    let v2 = sub2(end, center);
    let r = norm2(v1);
    let det = v1[0] * v2[1] - v1[1] * v2[0];
    if r < EPSILON {
        return Err(Diag::eval(
            pos,
            "round_corners(): a corner arc has no radius",
        ));
    }
    if det.abs() < EPSILON {
        return Err(Diag::eval(
            pos,
            "round_corners(): a corner arc has collinear endpoints",
        ));
    }
    let between = angle_between(v1, v2);
    let sweep = if det > 0.0 { between } else { -between };
    let sa = v1[1].atan2(v1[0]).to_degrees();
    let last = (n - 1) as f64;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let theta = (sa + sweep * i as f64 / last).to_radians();
        out.push([center[0] + r * theta.cos(), center[1] + r * theta.sin()]);
    }
    Ok(out)
}

fn children_union(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    parent: attachments::Parent,
) -> Result<Option<Shape>, Diag> {
    let shapes = attachments::publishing_parent(parent, || ev.child_shapes(children, env))?;
    Ok(shape::union_all(shapes))
}

pub(super) fn known_args(args: &EArgs, pos: Pos, ctx: &str, allowed: &[&str]) -> Result<(), Diag> {
    for name in args.named.keys() {
        if name.starts_with('$') || allowed.contains(&name.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("{ctx}: `{name}` is not an argument of {ctx}, and the importer refuses arguments it cannot honour"),
        ));
    }
    Ok(())
}

fn refuse_named(args: &EArgs, pos: Pos, refusals: &[(&str, &str)]) -> Result<(), Diag> {
    for (name, why) in refusals {
        if args.named(name).is_some() {
            return Err(Diag::eval(pos, *why));
        }
    }
    Ok(())
}

fn radius_arg(args: &EArgs, pos: Pos, ctx: &str, spec: &RadiusSpec) -> Result<Option<f64>, Diag> {
    let radius = pick(args, spec.radius, spec.radius_idx);
    let diameter = pick(args, spec.diameter, spec.diameter_idx);
    let alias = spec.alias.and_then(|name| args.named(name));
    if [radius.is_some(), diameter.is_some(), alias.is_some()]
        .iter()
        .filter(|given| **given)
        .count()
        > 1
    {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: give only one of `{}`, `{}` and `{}`",
                spec.radius,
                spec.diameter,
                spec.alias.unwrap_or(spec.diameter)
            ),
        ));
    }
    if let Some(v) = radius {
        return Ok(Some(number(v, pos, ctx, spec.radius)?));
    }
    if let Some(v) = diameter {
        return Ok(Some(number(v, pos, ctx, spec.diameter)? / 2.0));
    }
    if let Some(v) = alias {
        return Ok(Some(number(v, pos, ctx, spec.alias.unwrap_or("d"))? / 2.0));
    }
    Ok(None)
}

struct RadiusSpec {
    radius: &'static str,
    radius_idx: usize,
    diameter: &'static str,
    diameter_idx: usize,
    alias: Option<&'static str>,
}

fn shape_anchor2(v: Option<&Value>, pos: Pos, ctx: &str, spin: f64) -> Result<[f64; 2], Diag> {
    if let Some(anchor) = attachments::anchor_override_2d(spin, pos, ctx)? {
        return Ok(anchor);
    }
    anchor2(v, pos, ctx)
}

fn anchor2(v: Option<&Value>, pos: Pos, ctx: &str) -> Result<[f64; 2], Diag> {
    let Some(v) = v else {
        return Ok([0.0, 0.0]);
    };
    let items = match v {
        Value::Undef => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `anchor` is undef; BOSL2's anchor names (CENTER, BOTTOM, …) are not defined \
in this importer, so give a vector such as [0,-1] for BOTTOM"
                ),
            ))
        }
        Value::List(items) => items,
        other => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `anchor` must be a 2D vector of -1, 0 and 1 components, got {}",
                    other.type_name()
                ),
            ))
        }
    };
    if items.len() < 2 || items.len() > 3 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `anchor` must be a 2D vector, got {} components",
                items.len()
            ),
        ));
    }
    let mut out = [0.0; 2];
    for (i, item) in items.iter().take(2).enumerate() {
        let n = number(item, pos, ctx, "anchor")?;
        if n.abs() >= EPSILON && (n - 1.0).abs() >= EPSILON && (n + 1.0).abs() >= EPSILON {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `anchor` component {} is {n}; only -1, 0 and 1 are recognised",
                    i + 1
                ),
            ));
        }
        out[i] = if n.abs() < EPSILON { 0.0 } else { n.signum() };
    }
    if let Some(z) = items.get(2) {
        let z = number(z, pos, ctx, "anchor")?;
        if z.abs() >= EPSILON {
            return Err(Diag::eval(
                pos,
                format!("{ctx}: `anchor` is a 2D anchor, but its Z component is {z}"),
            ));
        }
    }
    Ok(out)
}

fn spin(args: &EArgs, pos: Pos, ctx: &str, idx: usize) -> Result<f64, Diag> {
    match pick(args, "spin", idx) {
        None => Ok(0.0),
        Some(v) => number(v, pos, ctx, "spin"),
    }
}

pub(super) fn pick<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    args.named(name).or_else(|| args.pos(idx))
}

fn flag(args: &EArgs, name: &str, idx: usize) -> bool {
    pick(args, name, idx).map(Value::truthy).unwrap_or(false)
}

pub(super) fn number(v: &Value, pos: Pos, ctx: &str, name: &str) -> Result<f64, Diag> {
    v.as_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{ctx}: `{name}` must be a number, got {}", v.type_name()),
        )
    })
}

fn vector2(v: &Value, pos: Pos, ctx: &str, name: &str) -> Result<[f64; 2], Diag> {
    v.as_vec2(true)
        .map_err(|e| Diag::eval(pos, format!("{ctx}: `{name}` {e}")))
}

pub(super) fn path2(v: &Value, pos: Pos, ctx: &str) -> Result<Vec<[f64; 2]>, Diag> {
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

pub(super) fn segs_of(args: &EArgs, env: &Env) -> Segs {
    Segs {
        sides: special(args, env, "$fn", 0.0),
        fa: special(args, env, "$fa", 12.0),
        fs: special(args, env, "$fs", 2.0),
    }
}

fn special(args: &EArgs, env: &Env, name: &str, dflt: f64) -> f64 {
    args.named(name)
        .and_then(Value::as_num)
        .or_else(|| env.get(name).and_then(|v| v.as_num()))
        .unwrap_or(dflt)
}

fn circle_segments(args: &EArgs, env: &Env, n: Option<f64>) -> u32 {
    let raw = n.unwrap_or_else(|| special(args, env, "$fn", 0.0));
    if !raw.is_finite() || raw <= 0.0 {
        return 0;
    }
    if raw > 3.0 {
        raw.round() as u32
    } else {
        3
    }
}

fn wrap(i: isize, l: usize) -> usize {
    (((i % l as isize) + l as isize) % l as isize) as usize
}

fn ratio(length: f64, joints: f64) -> f64 {
    if joints > 0.0 {
        length / joints
    } else {
        f64::INFINITY
    }
}

fn dedup(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for point in points {
        if out.last().is_none_or(|last| !approx2(*last, point)) {
            out.push(point);
        }
    }
    out
}

pub(super) fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn add2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn scale2(a: [f64; 2], k: f64) -> [f64; 2] {
    [a[0] * k, a[1] * k]
}

pub(super) fn norm2(a: [f64; 2]) -> f64 {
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

pub(super) fn approx2(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < EPSILON && (a[1] - b[1]).abs() < EPSILON
}

fn angle_between(u: [f64; 2], v: [f64; 2]) -> f64 {
    let cosine = (u[0] * v[0] + u[1] * v[1]) / (norm2(u) * norm2(v));
    cosine.clamp(-1.0, 1.0).acos().to_degrees()
}

fn angle_at(prev: [f64; 2], corner: [f64; 2], next: [f64; 2]) -> f64 {
    angle_between(unit2(sub2(prev, corner)), unit2(sub2(next, corner)))
}
