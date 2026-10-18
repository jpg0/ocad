use std::f64::consts::PI;

use crate::ast::Pos;
use crate::builtins::{cos_degrees, sin_degrees};
use crate::diag::Diag;
use crate::eval::EArgs;
use crate::value::{Env, Value};

use super::shapes2d::segs_of;
use super::vnf::{read, Vnf, Welder};

const EPSILON: f64 = 1e-9;

type Point = [f64; 3];

fn sub(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn newell(poly: &[Point]) -> Point {
    let mut n = [0.0; 3];
    for k in 0..poly.len() {
        let a = poly[k];
        let b = poly[(k + 1) % poly.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn crossing(p: Point, q: Point, axis: usize, cut: f64) -> Point {
    let (a, b) = if p[axis] <= q[axis] { (p, q) } else { (q, p) };
    let t = (cut - a[axis]) / (b[axis] - a[axis]);
    let mut out = [
        a[0] + t * (b[0] - a[0]),
        a[1] + t * (b[1] - a[1]),
        a[2] + t * (b[2] - a[2]),
    ];
    out[axis] = cut;
    out
}

fn split_at(poly: &[Point], axis: usize, cut: f64) -> Vec<Vec<Point>> {
    let side = |p: &Point| p[axis] - cut;
    if poly.iter().all(|p| side(p) >= -EPSILON) || poly.iter().all(|p| side(p) <= EPSILON) {
        return vec![poly.to_vec()];
    }
    let mut low: Vec<Point> = Vec::new();
    let mut high: Vec<Point> = Vec::new();
    for k in 0..poly.len() {
        let p = poly[k];
        let q = poly[(k + 1) % poly.len()];
        let dp = side(&p);
        let dq = side(&q);
        if dp <= EPSILON {
            low.push(p);
        }
        if dp >= -EPSILON {
            high.push(p);
        }
        if (dp < -EPSILON && dq > EPSILON) || (dp > EPSILON && dq < -EPSILON) {
            let c = crossing(p, q, axis, cut);
            low.push(c);
            high.push(c);
        }
    }
    [low, high]
        .into_iter()
        .filter(|part| part.len() >= 3 && length(newell(part)) > EPSILON)
        .collect()
}

fn is_convex(poly: &[Point]) -> bool {
    let n = newell(poly);
    let scale = length(n);
    if scale <= EPSILON {
        return true;
    }
    let count = poly.len();
    for k in 0..count {
        let a = poly[k];
        let b = poly[(k + 1) % count];
        let c = poly[(k + 2) % count];
        let turn = dot(cross(sub(b, a), sub(c, b)), n) / scale;
        let edge = length(sub(b, a)).max(length(sub(c, b)));
        if turn < -1e-9 * edge.max(1.0) {
            return false;
        }
    }
    true
}

fn ear_clip(ring: &[usize], points: &[Point]) -> Vec<[usize; 3]> {
    let mut remaining: Vec<usize> = ring.to_vec();
    let mut out: Vec<[usize; 3]> = Vec::new();
    let normal = newell(&remaining.iter().map(|&i| points[i]).collect::<Vec<_>>());
    let scale = length(normal);
    if scale <= EPSILON {
        return out;
    }
    while remaining.len() > 3 {
        let count = remaining.len();
        let ear = (0..count).find(|&k| {
            let a = points[remaining[(k + count - 1) % count]];
            let b = points[remaining[k]];
            let c = points[remaining[(k + 1) % count]];
            dot(cross(sub(b, a), sub(c, b)), normal) / scale > 1e-9
        });
        let Some(k) = ear else {
            break;
        };
        out.push([
            remaining[(k + count - 1) % count],
            remaining[k],
            remaining[(k + 1) % count],
        ]);
        remaining.remove(k);
    }
    if remaining.len() == 3 {
        let a = points[remaining[0]];
        let b = points[remaining[1]];
        let c = points[remaining[2]];
        if length(cross(sub(b, a), sub(c, b))) > 1e-12 {
            out.push([remaining[0], remaining[1], remaining[2]]);
        }
    }
    out
}

fn number(
    args: &EArgs,
    key: &str,
    index: usize,
    pos: Pos,
) -> Result<Option<f64>, Diag> {
    match args.get(key, index) {
        None => Ok(None),
        Some(v) if v.is_undef() => Ok(None),
        Some(v) => v
            .as_num()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| Diag::eval(pos, format!("vnf_bend(): `{key}` must be a finite number"))),
    }
}

pub(crate) fn bend(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || matches!(key.as_str(), "vnf" | "r" | "d" | "axis") {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("vnf_bend(): `{key}` is not an argument of vnf_bend()"),
        ));
    }
    if args.positional.len() > 4 {
        return Err(Diag::eval(
            pos,
            "vnf_bend() takes a VNF, `r`, `d` and `axis`",
        ));
    }
    let target = args
        .get("vnf", 0)
        .filter(|v| !v.is_undef())
        .ok_or_else(|| Diag::eval(pos, "vnf_bend() needs a `vnf`"))?;
    let vnf = read(target, pos, "vnf_bend()")?;
    let axis = match args.get("axis", 3) {
        None => "Z",
        Some(v) if v.is_undef() => "Z",
        Some(v) => v
            .as_str()
            .filter(|s| matches!(*s, "X" | "Y" | "Z"))
            .ok_or_else(|| Diag::eval(pos, "vnf_bend(): `axis` must be \"X\", \"Y\" or \"Z\""))?,
    };
    if vnf.points.is_empty() {
        return Ok(Vnf {
            points: Vec::new(),
            faces: Vec::new(),
            shape: None,
        }
        .to_value());
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &vnf.points {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let (along, height, sign_of) = match axis {
        "X" => (1, 2, 2),
        "Y" => (0, 2, 2),
        _ => (0, 1, 1),
    };
    let default_radius = hi[height].abs().max(lo[height].abs());
    let radius = match (number(args, "r", 1, pos)?, number(args, "d", 2, pos)?) {
        (Some(_), Some(_)) => {
            return Err(Diag::eval(
                pos,
                "vnf_bend(): give `r` or `d`, not both",
            ))
        }
        (Some(r), None) => r,
        (None, Some(d)) => d / 2.0,
        (None, None) => default_radius,
    };
    if radius <= 0.0 {
        return Err(Diag::eval(pos, "vnf_bend(): the bend radius must be positive"));
    }
    if !(lo[height] > 0.0 || hi[height] < 0.0) {
        let message = if axis == "Z" {
            "vnf_bend(): the entire shape must be completely in front of or behind y=0"
        } else {
            "vnf_bend(): the entire shape must be completely above or below z=0"
        };
        return Err(Diag::eval(pos, message));
    }
    let segs = segs_of(args, env).of(radius);
    let extent = [lo[along], hi[along]];
    let steps = 1.0 + (segs * (extent[1] - extent[0]) / (2.0 * PI * radius)).ceil();
    let step = (extent[1] - extent[0]) / steps;
    let cuts: Vec<f64> = (1..steps as usize)
        .map(|i| i as f64 * step + extent[0])
        .collect();

    let mut welder = Welder::new();
    let mut faces: Vec<Vec<usize>> = Vec::new();
    for face in &vnf.faces {
        let poly: Vec<Point> = face.iter().map(|&i| vnf.points[i]).collect();
        if poly.len() < 3 || length(newell(&poly)) <= EPSILON {
            continue;
        }
        if !is_convex(&poly) {
            return Err(Diag::eval(
                pos,
                "vnf_bend(): a face is concave, which the importer does not slice; \
                 triangulate the VNF first",
            ));
        }
        let mut pieces = vec![poly];
        for &cut in &cuts {
            pieces = pieces
                .iter()
                .flat_map(|piece| split_at(piece, along, cut))
                .collect();
        }
        for piece in pieces {
            let mut ring: Vec<usize> = piece.iter().map(|&p| welder.add(p)).collect();
            ring.dedup();
            while ring.len() > 1 && ring.first() == ring.last() {
                ring.pop();
            }
            if ring.len() < 3 {
                continue;
            }
            for tri in ear_clip(&ring, &welder.points) {
                faces.push(tri.to_vec());
            }
        }
    }

    let coordinate_sign = sign(hi[sign_of]);
    let bent: Vec<Point> = welder
        .points
        .iter()
        .map(|p| {
            let a = coordinate_sign * p[along] * 180.0 / (PI * radius);
            match axis {
                "X" => [p[0], p[2] * sin_degrees(a), p[2] * cos_degrees(a)],
                "Y" => [p[2] * sin_degrees(a), p[1], p[2] * cos_degrees(a)],
                _ => [p[1] * sin_degrees(a), p[1] * cos_degrees(a), p[2]],
            }
        })
        .collect();
    Ok(Vnf {
        points: bent,
        faces,
        shape: None,
    }
    .to_value())
}
