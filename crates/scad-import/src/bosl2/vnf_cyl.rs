use crate::ast::Pos;
use crate::builtins::{cos_degrees, sin_degrees};
use crate::diag::Diag;
use crate::eval::EArgs;
use crate::shape::Shape;
use crate::value::{Env, Value};

use super::shapes2d::segs_of;
use super::vnf::Vnf;

const HONOURED: &[&str] = &[
    "h", "r", "center", "l", "r1", "r2", "d", "d1", "d2", "length", "height", "chamfer",
    "chamfer1", "chamfer2",
];

fn number(args: &EArgs, key: &str, index: Option<usize>, pos: Pos) -> Result<Option<f64>, Diag> {
    let value = match index {
        Some(i) => args.get(key, i),
        None => args.named(key),
    };
    match value {
        None => Ok(None),
        Some(v) if v.is_undef() => Ok(None),
        Some(v) => v
            .as_num()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| Diag::eval(pos, format!("cyl(): `{key}` must be a finite number"))),
    }
}

fn radius(
    first: Option<f64>,
    first_diameter: Option<f64>,
    shared: Option<f64>,
    shared_diameter: Option<f64>,
    pos: Pos,
) -> Result<f64, Diag> {
    if shared.is_some() && shared_diameter.is_some() {
        return Err(Diag::eval(
            pos,
            "cyl(): conflicting or redundant radius/diameter arguments",
        ));
    }
    Ok(first
        .or(first_diameter.map(|d| d / 2.0))
        .or(shared)
        .or(shared_diameter.map(|d| d / 2.0))
        .unwrap_or(1.0))
}

pub(crate) fn cyl(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || HONOURED.contains(&key.as_str()) {
            continue;
        }
        if args.named(key).is_some_and(Value::is_undef) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("cyl(): `{key}` is not implemented in the function form"),
        ));
    }
    if args.positional.len() > 3 {
        return Err(Diag::eval(
            pos,
            "cyl(): the function form takes `h`, `r` and `center` positionally",
        ));
    }
    let lengths: Vec<f64> = [
        number(args, "h", Some(0), pos)?,
        number(args, "l", None, pos)?,
        number(args, "length", None, pos)?,
        number(args, "height", None, pos)?,
    ]
    .into_iter()
    .flatten()
    .collect();
    if lengths.len() > 1 {
        return Err(Diag::eval(
            pos,
            "cyl(): give only one of `l`, `h`, `length` and `height`",
        ));
    }
    let l = lengths.first().copied().unwrap_or(1.0);
    let r = number(args, "r", Some(1), pos)?;
    let d = number(args, "d", None, pos)?;
    let r1 = number(args, "r1", None, pos)?;
    let r2 = number(args, "r2", None, pos)?;
    let d1 = number(args, "d1", None, pos)?;
    let d2 = number(args, "d2", None, pos)?;
    if r1.is_some() && d1.is_some() || r2.is_some() && d2.is_some() {
        return Err(Diag::eval(
            pos,
            "cyl(): conflicting or redundant radius/diameter arguments",
        ));
    }
    let bottom = radius(r1, d1, r, d, pos)?;
    let top = radius(r2, d2, r, d, pos)?;
    if !(l.is_finite() && l > 0.0 && bottom > 0.0 && top > 0.0) {
        return Err(Diag::eval(
            pos,
            "cyl(): the function form needs a positive length and positive radii",
        ));
    }
    let chamfer = number(args, "chamfer", None, pos)?;
    let chamfer1 = number(args, "chamfer1", None, pos)?.or(chamfer).unwrap_or(0.0);
    let chamfer2 = number(args, "chamfer2", None, pos)?.or(chamfer).unwrap_or(0.0);
    if chamfer1 < 0.0 || chamfer2 < 0.0 {
        return Err(Diag::eval(
            pos,
            "cyl(): a negative chamfer is not implemented in the function form",
        ));
    }
    let lifted = match args.get("center", 2) {
        None => false,
        Some(v) if v.is_undef() => false,
        Some(v) => !v.truthy(),
    };
    let sides = segs_of(args, env).of(bottom.max(top)) as usize;
    let rise = if lifted { l / 2.0 } else { 0.0 };

    let mut vnf = if chamfer1 == 0.0 && chamfer2 == 0.0 {
        plain(bottom, top, l, sides)
    } else {
        if (bottom - top).abs() > 1e-12 {
            return Err(Diag::eval(
                pos,
                "cyl(): a chamfer on a cone (`r1` and `r2` differing) is not implemented in the function form",
            ));
        }
        if chamfer1 > bottom || chamfer2 > bottom {
            return Err(Diag::eval(
                pos,
                "cyl(): the chamfer is larger than the cylinder's radius",
            ));
        }
        if chamfer1 + chamfer2 > l {
            return Err(Diag::eval(
                pos,
                "cyl(): the chamfers do not fit on the cylinder's length",
            ));
        }
        chamfered(bottom, l, chamfer1, chamfer2, sides)
    };
    if chamfer1 == 0.0 && chamfer2 == 0.0 {
        let solid = if (bottom - top).abs() <= 1e-12 {
            Shape::Cylinder {
                radius: bottom,
                height: l,
            }
        } else {
            Shape::Cone {
                radius_bottom: bottom,
                radius_top: top,
                height: l,
            }
        };
        vnf.shape = Some(solid.translate([0.0, 0.0, rise - l / 2.0]));
    }
    for p in vnf.points.iter_mut() {
        p[2] += rise;
    }
    Ok(vnf.to_value())
}

fn plain(bottom: f64, top: f64, l: f64, sides: usize) -> Vnf {
    let mut points = Vec::with_capacity(sides * 2);
    for (radius, z) in [(bottom, -l / 2.0), (top, l / 2.0)] {
        for i in 0..sides {
            let a = 360.0 * (1.0 - i as f64 / sides as f64);
            points.push([radius * cos_degrees(a), radius * sin_degrees(a), z]);
        }
    }
    let mut faces: Vec<Vec<usize>> = vec![(0..sides).map(|i| sides - 1 - i).collect()];
    for i in 0..sides {
        faces.push(vec![i, (i + 1) % sides + sides, i + sides]);
    }
    for i in 0..sides {
        faces.push(vec![i, (i + 1) % sides, (i + 1) % sides + sides]);
    }
    faces.push((0..sides).map(|i| sides + i).collect());
    Vnf {
        points,
        faces,
        shape: None,
    }
}

fn chamfered(radius: f64, l: f64, chamfer1: f64, chamfer2: f64, sides: usize) -> Vnf {
    let mut profile: Vec<[f64; 2]> = Vec::new();
    if chamfer1 > 0.0 {
        profile.push([radius - chamfer1, -l / 2.0]);
        profile.push([radius, -l / 2.0 + chamfer1]);
    } else {
        profile.push([radius, -l / 2.0]);
    }
    if chamfer2 > 0.0 {
        profile.push([radius, l / 2.0 - chamfer2]);
        profile.push([radius - chamfer2, l / 2.0]);
    } else {
        profile.push([radius, l / 2.0]);
    }
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut rings: Vec<Vec<usize>> = Vec::new();
    for [x, z] in &profile {
        if *x <= 1e-12 {
            rings.push(vec![points.len()]);
            points.push([0.0, 0.0, *z]);
            continue;
        }
        let mut ring = Vec::with_capacity(sides);
        for j in 0..sides {
            let a = -(j as f64) * 360.0 / sides as f64;
            ring.push(points.len());
            points.push([x * cos_degrees(a), x * sin_degrees(a), *z]);
        }
        rings.push(ring);
    }
    let mut faces: Vec<Vec<usize>> = Vec::new();
    if let Some(first) = rings.first().filter(|r| r.len() > 1) {
        faces.push(first.iter().rev().copied().collect());
    }
    for pair in rings.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        for j in 0..sides {
            let next = (j + 1) % sides;
            match (a.len() > 1, b.len() > 1) {
                (true, true) => faces.push(vec![a[j], a[next], b[next], b[j]]),
                (true, false) => faces.push(vec![a[j], a[next], b[0]]),
                (false, true) => faces.push(vec![a[0], b[next], b[j]]),
                (false, false) => {}
            }
        }
    }
    if let Some(last) = rings.last().filter(|r| r.len() > 1) {
        faces.push(last.clone());
    }
    Vnf {
        points,
        faces,
        shape: None,
    }
}
