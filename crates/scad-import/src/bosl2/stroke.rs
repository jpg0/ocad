use std::f64::consts::PI;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

use super::shapes2d::{
    approx2, arc_angle_points, known_args, norm2, path2, pick, posmod, segs_of, sub2, Segs,
};

const EPSILON: f64 = 1e-9;

type Points = Vec<[f64; 2]>;

#[derive(Clone, Copy, PartialEq)]
enum Cap {
    Butt,
    Round,
    Square,
    Chisel,
}

#[derive(Clone, Copy, PartialEq)]
enum Joint {
    Round,
    Square,
}

pub(crate) fn call(
    _ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    known_args(
        args,
        pos,
        "stroke()",
        &[
            "path",
            "width",
            "closed",
            "endcaps",
            "endcap1",
            "endcap2",
            "joints",
            "color",
            "convexity",
        ],
    )?;
    if !children.is_empty() {
        return Err(Diag::eval(pos, "stroke() takes no children"));
    }
    if args.positional.len() > 7 {
        return Err(Diag::eval(
            pos,
            "stroke() takes at most 7 positional arguments, in BOSL2's order `path, width, closed, \
endcaps, endcap1, endcap2, joints`",
        ));
    }
    let path_arg = defined(args, "path", 0)
        .ok_or_else(|| Diag::eval(pos, "stroke() needs a `path` or a region"))?;
    let (paths, is_region) = paths_of(path_arg, pos)?;
    let width = match defined(args, "width", 1) {
        None => 1.0,
        Some(v) => v.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                "stroke(): `width` must be one number; the importer does not build per-vertex widths",
            )
        })?,
    };
    if !width.is_finite() || width <= 0.0 {
        return Err(Diag::eval(pos, "stroke(): `width` must be positive"));
    }
    let closed = match defined(args, "closed", 2) {
        None => is_region,
        Some(v) => match v {
            Value::Bool(b) => *b,
            _ => return Err(Diag::eval(pos, "stroke(): `closed` must be a boolean")),
        },
    };
    let caps_given = ["endcaps", "endcap1", "endcap2"]
        .iter()
        .enumerate()
        .any(|(i, name)| defined(args, name, 3 + i).is_some());
    if closed && caps_given {
        return Err(Diag::eval(
            pos,
            "stroke(): cannot give endcap parameter(s) with a closed path or region",
        ));
    }
    let endcaps = cap_arg(defined(args, "endcaps", 3), None, pos)?;
    let cap1 = cap_arg(defined(args, "endcap1", 4), endcaps, pos)?.unwrap_or(Cap::Round);
    let cap2 = cap_arg(defined(args, "endcap2", 5), endcaps, pos)?.unwrap_or(Cap::Round);
    let joint = joint_arg(defined(args, "joints", 6), pos)?;
    let segs = segs_of(args, env);
    let mut shapes = Vec::new();
    for path in paths {
        stroke_path(path, width, closed, [cap1, cap2], joint, &segs, pos, &mut shapes)?;
    }
    Ok(shape::union_all(shapes))
}

fn defined<'a>(args: &'a EArgs, name: &str, idx: usize) -> Option<&'a Value> {
    pick(args, name, idx).filter(|v| !v.is_undef())
}

fn paths_of(value: &Value, pos: Pos) -> Result<(Vec<Points>, bool), Diag> {
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            "stroke(): `path` must be a list of 2D points or a region",
        )
    })?;
    let is_region = items
        .first()
        .and_then(Value::as_list)
        .and_then(|first| first.into_iter().next())
        .is_some_and(|point| point.as_list().is_some());
    if is_region {
        let mut paths = Vec::with_capacity(items.len());
        for item in &items {
            paths.push(path2(item, pos, "stroke()")?);
        }
        Ok((paths, true))
    } else {
        Ok((vec![path2(value, pos, "stroke()")?], false))
    }
}

fn cap_arg(value: Option<&Value>, fallback: Option<Cap>, pos: Pos) -> Result<Option<Cap>, Diag> {
    let Some(value) = value else {
        return Ok(fallback);
    };
    let cap = match value {
        Value::Bool(false) => Cap::Butt,
        Value::Bool(true) => Cap::Round,
        Value::Str(name) => match &**name {
            "butt" => Cap::Butt,
            "round" => Cap::Round,
            "square" => Cap::Square,
            "chisel" => Cap::Chisel,
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "stroke(): the endcap \"{other}\" is not built by the importer; it builds \
`butt`, `round`, `square` and `chisel`"
                    ),
                ))
            }
        },
        _ => {
            return Err(Diag::eval(
                pos,
                "stroke(): an endcap must be a boolean or one of \"butt\", \"round\", \"square\", \
\"chisel\"; custom path endcaps are not built by the importer",
            ))
        }
    };
    Ok(Some(cap))
}

fn joint_arg(value: Option<&Value>, pos: Pos) -> Result<Joint, Diag> {
    match value {
        None => Ok(Joint::Round),
        Some(Value::Str(name)) => match &**name {
            "round" => Ok(Joint::Round),
            "square" => Ok(Joint::Square),
            other => Err(Diag::eval(
                pos,
                format!(
                    "stroke(): the joint \"{other}\" is not built by the importer; it builds \
`round` and `square`"
                ),
            )),
        },
        Some(_) => Err(Diag::eval(
            pos,
            "stroke(): `joints` must be \"round\" or \"square\"; the importer builds no other joint shape",
        )),
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_path(
    path: Vec<[f64; 2]>,
    width: f64,
    closed: bool,
    caps: [Cap; 2],
    joint: Joint,
    segs: &Segs,
    pos: Pos,
    out: &mut Vec<Shape>,
) -> Result<(), Diag> {
    let mut path = dedup_with_wrap(path, closed);
    if path.is_empty() {
        return Err(Diag::eval(pos, "stroke(): the path has no points"));
    }
    if path.len() == 1 {
        return Err(Diag::eval(
            pos,
            "stroke(): a one-point path draws only its endcap scaled by `singleton_scale`, which \
the importer does not build",
        ));
    }
    let start_vec = sub2(path[0], path[1]);
    let end_vec = sub2(path[path.len() - 1], path[path.len() - 2]);
    let first = path[0];
    let last = path[path.len() - 1];
    if closed {
        let second = path[1];
        path.push(second);
    }
    for pair in path.windows(2) {
        out.push(Shape::Polygon(segment(pair[0], pair[1], width)));
    }
    let joint_sides = quantup(segs.of(width / 2.0), 4.0);
    let joint_segs = segs.with_sides(joint_sides);
    for i in 1..path.len() - 1 {
        if let Some(wedge) = wedge(path[i - 1], path[i], path[i + 1], width, joint, &joint_segs) {
            out.push(Shape::Polygon(wedge));
        }
    }
    if !closed {
        let circle_sides = segs.of(0.5).max(8.0);
        for (cap, at, vec) in [(caps[0], first, start_vec), (caps[1], last, end_vec)] {
            if let Some(cap_points) = endcap(cap, width, circle_sides) {
                let angle = vec[1].atan2(vec[0]).to_degrees() - 90.0;
                out.push(Shape::Polygon(placed(&cap_points, angle, at)));
            }
        }
    }
    Ok(())
}

fn dedup_with_wrap(path: Vec<[f64; 2]>, closed: bool) -> Vec<[f64; 2]> {
    let mut points = path;
    if closed {
        if let Some(first) = points.first().copied() {
            points.push(first);
        }
    }
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for point in points {
        if out.last().is_none_or(|last| !approx2(*last, point)) {
            out.push(point);
        }
    }
    out
}

fn quantup(x: f64, step: f64) -> f64 {
    (x / step).ceil() * step
}

fn segment(from: [f64; 2], to: [f64; 2], width: f64) -> Vec<[f64; 2]> {
    let delta = sub2(to, from);
    let length = norm2(delta);
    let angle = delta[1].atan2(delta[0]).to_degrees() - 90.0;
    let half = width / 2.0;
    placed(
        &[[-half, 0.0], [half, 0.0], [half, length], [-half, length]],
        angle,
        from,
    )
}

fn placed(points: &[[f64; 2]], degrees: f64, at: [f64; 2]) -> Vec<[f64; 2]> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let out: Vec<[f64; 2]> = points
        .iter()
        .map(|p| {
            [
                at[0] + p[0] * cos - p[1] * sin,
                at[1] + p[0] * sin + p[1] * cos,
            ]
        })
        .collect();
    counter_clockwise(out)
}

fn counter_clockwise(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut area = 0.0;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        area += a[0] * b[1] - b[0] * a[1];
    }
    if area < 0.0 {
        points.into_iter().rev().collect()
    } else {
        points
    }
}

fn endcap(cap: Cap, width: f64, circle_sides: f64) -> Option<Vec<[f64; 2]>> {
    let ellipse = |sides: usize| -> Vec<[f64; 2]> {
        (0..sides)
            .map(|i| {
                let theta = 2.0 * PI * i as f64 / sides as f64;
                [0.5 * width * theta.cos(), 0.5 * width * theta.sin()]
            })
            .collect()
    };
    match cap {
        Cap::Butt => None,
        Cap::Round => Some(ellipse(circle_sides as usize)),
        Cap::Chisel => Some(ellipse(4)),
        Cap::Square => {
            let half = width / 2.0;
            Some(vec![[half, -half], [half, half], [-half, half], [-half, -half]])
        }
    }
}

fn wedge(
    before: [f64; 2],
    at: [f64; 2],
    after: [f64; 2],
    width: f64,
    joint: Joint,
    segs: &Segs,
) -> Option<Vec<[f64; 2]>> {
    let v1 = sub2(at, before);
    let v2 = sub2(after, at);
    let theta1 = v1[1].atan2(v1[0]).to_degrees();
    let theta2 = v2[1].atan2(v2[0]).to_degrees();
    let turn = modang(theta2 - theta1);
    if turn.abs() < EPSILON {
        return None;
    }
    let sign = turn.signum();
    let theta = theta1 - sign * 90.0;
    let first_turn = sign * (0.5 * norm2(v1) / PI / width * 360.0).min(1.0);
    let second_turn = sign * (0.5 * norm2(v2) / PI / width * 360.0).min(1.0);
    let radius = 0.5 * width;
    let apex = width / 10.0;
    let polar = |r: f64, degrees: f64| -> [f64; 2] {
        let radians = degrees.to_radians();
        [r * radians.cos(), r * radians.sin()]
    };
    let n = match joint {
        Joint::Square => Some(2.0),
        Joint::Round => None,
    };
    let arc = arc_angle_points(n, radius, theta, turn, [0.0, 0.0], segs, false);
    let mut points = Vec::with_capacity(arc.len() + 3);
    points.push(polar(radius, theta - first_turn));
    points.extend(arc);
    points.push(polar(radius, theta + turn + second_turn));
    points.push(polar(-apex, theta + turn / 2.0));
    let points = points
        .into_iter()
        .map(|p| [p[0] + at[0], p[1] + at[1]])
        .collect();
    Some(counter_clockwise(points))
}

fn modang(x: f64) -> f64 {
    let wrapped = posmod(x, 360.0);
    if wrapped < 180.0 {
        wrapped
    } else {
        wrapped - 360.0
    }
}
