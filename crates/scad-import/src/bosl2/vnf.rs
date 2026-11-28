use std::collections::HashMap;

use kernel_host::geometry::SpineCurve;

use crate::ast::Pos;
use crate::builtins::{cos_degrees, sin_degrees};
use crate::diag::Diag;
use crate::eval::EArgs;
use crate::shape::Shape;
use crate::value::{Env, Value};

use super::shapes2d::segs_of;

const EPSILON: f64 = 1e-9;
const WELD: f64 = 1e-7;

pub(crate) struct Vnf {
    pub(super) points: Vec<[f64; 3]>,
    pub(super) faces: Vec<Vec<usize>>,
    pub(super) shape: Option<Shape>,
}

impl Vnf {
    pub(super) fn to_value(&self) -> Value {
        let points = self
            .points
            .iter()
            .map(|p| Value::list(p.iter().map(|c| Value::Num(*c)).collect()))
            .collect();
        let faces = self
            .faces
            .iter()
            .map(|f| Value::list(f.iter().map(|i| Value::Num(*i as f64)).collect()))
            .collect();
        Value::vnf(
            Value::list(vec![Value::list(points), Value::list(faces)]),
            self.shape.clone(),
        )
    }
}

pub(super) struct Welder {
    pub(super) points: Vec<[f64; 3]>,
    cells: HashMap<(i64, i64, i64), Vec<usize>>,
}

impl Welder {
    pub(super) fn new() -> Welder {
        Welder {
            points: Vec::new(),
            cells: HashMap::new(),
        }
    }

    fn cell(p: &[f64; 3]) -> (i64, i64, i64) {
        let scale = 1.0 / (WELD * 10.0);
        (
            (p[0] * scale).floor() as i64,
            (p[1] * scale).floor() as i64,
            (p[2] * scale).floor() as i64,
        )
    }

    pub(super) fn add(&mut self, p: [f64; 3]) -> usize {
        let (cx, cy, cz) = Welder::cell(&p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let Some(bucket) = self.cells.get(&(cx + dx, cy + dy, cz + dz)) else {
                        continue;
                    };
                    for &index in bucket {
                        let q = self.points[index];
                        let dist2 =
                            (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
                        if dist2 <= WELD * WELD {
                            return index;
                        }
                    }
                }
            }
        }
        let index = self.points.len();
        self.points.push(p);
        self.cells.entry((cx, cy, cz)).or_default().push(index);
        index
    }
}

pub(crate) fn looks_like_vnf(value: &Value) -> bool {
    match value {
        Value::Vnf(_) => true,
        Value::List(items) if items.len() == 2 => match (&items[0], &items[1]) {
            (Value::List(points), Value::List(_)) => match points.first() {
                None => true,
                Some(first) => matches!(first, Value::List(_)),
            },
            _ => false,
        },
        _ => false,
    }
}

pub(super) fn read(value: &Value, pos: Pos, ctx: &str) -> Result<Vnf, Diag> {
    let bad = |what: &str| Diag::eval(pos, format!("{ctx}: the VNF {what}"));
    if !looks_like_vnf(value) {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: expected a VNF, a [points, faces] pair"),
        ));
    }
    let shape = value.as_vnf().and_then(|v| v.shape.clone());
    let items = value.as_list().ok_or_else(|| bad("is not a list"))?;
    let raw_points = items[0].as_list().ok_or_else(|| bad("has no point list"))?;
    let raw_faces = items[1].as_list().ok_or_else(|| bad("has no face list"))?;
    let mut points = Vec::with_capacity(raw_points.len());
    for point in &raw_points {
        points.push(
            point
                .as_vec3(false)
                .map_err(|e| Diag::eval(pos, format!("{ctx}: a VNF point: {e}")))?,
        );
    }
    let mut faces = Vec::with_capacity(raw_faces.len());
    for face in &raw_faces {
        let indices = face
            .as_list()
            .ok_or_else(|| bad("has a face that is not a list"))?;
        let mut out = Vec::with_capacity(indices.len());
        for index in &indices {
            let n = index
                .strict_num()
                .filter(|n| n.fract() == 0.0 && *n >= 0.0 && (*n as usize) < points.len())
                .ok_or_else(|| bad("has a face index that is not a valid point index"))?;
            out.push(n as usize);
        }
        faces.push(out);
    }
    Ok(Vnf {
        points,
        faces,
        shape,
    })
}

pub(crate) fn sphere(args: &EArgs, pos: Pos, env: &Env) -> Result<Value, Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || matches!(key.as_str(), "r" | "d" | "anchor" | "spin" | "orient")
        {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("sphere(): `{key}` is not an argument of the sphere() function"),
        ));
    }
    let placed = |key: &str, index: usize, expected: &[f64]| -> bool {
        match args.get(key, index) {
            None => false,
            Some(v) if v.is_undef() => false,
            Some(Value::Num(n)) => expected.len() != 1 || *n != expected[0],
            Some(v) => match v.as_list() {
                Some(items) => {
                    items.len() != expected.len()
                        || items
                            .iter()
                            .zip(expected)
                            .any(|(a, b)| a.as_num() != Some(*b))
                }
                None => true,
            },
        }
    };
    if placed("anchor", 2, &[0.0, 0.0, 0.0])
        || placed("spin", 3, &[0.0])
        || placed("orient", 4, &[0.0, 0.0, 1.0])
    {
        return Err(Diag::eval(
            pos,
            "sphere(): `anchor`, `spin` and `orient` on the function form re-place the VNF, which the importer does not do; move the result with `up()`/`zmove()` etc. instead",
        ));
    }
    let number = |key: &str, index: usize| -> Result<Option<f64>, Diag> {
        match args.get(key, index) {
            None => Ok(None),
            Some(v) if v.is_undef() => Ok(None),
            Some(v) => v
                .as_num()
                .map(Some)
                .ok_or_else(|| Diag::eval(pos, format!("sphere(): `{key}` must be a number"))),
        }
    };
    let radius = match (number("r", 0)?, number("d", 99)?) {
        (Some(r), _) => r,
        (None, Some(d)) => d / 2.0,
        (None, None) => 1.0,
    };
    let hsides = segs_of(args, env).of(radius) as usize;
    let vsides = (hsides.div_ceil(2)).max(2);
    let mut points = Vec::with_capacity(hsides * vsides);
    for i in 0..vsides {
        let phi = (i as f64 + 0.5) * 180.0 / vsides as f64;
        for j in 0..hsides {
            let theta = j as f64 * 360.0 / hsides as f64;
            points.push([
                radius * cos_degrees(theta) * sin_degrees(phi),
                radius * sin_degrees(theta) * sin_degrees(phi),
                radius * cos_degrees(phi),
            ]);
        }
    }
    let total = points.len();
    let mut faces: Vec<Vec<usize>> = vec![
        (0..hsides).map(|i| hsides - i - 1).collect(),
        (0..hsides).map(|i| total - hsides + i).collect(),
    ];
    for i in 0..vsides - 1 {
        for j in 0..hsides {
            let next = (j + 1) % hsides;
            faces.push(vec![
                (i + 1) * hsides + j,
                i * hsides + j,
                i * hsides + next,
            ]);
            faces.push(vec![
                (i + 1) * hsides + j,
                i * hsides + next,
                (i + 1) * hsides + next,
            ]);
        }
    }
    Ok(Vnf {
        points,
        faces,
        shape: Some(Shape::Sphere(radius)),
    }
    .to_value())
}

pub(crate) fn half(name: &str, args: &EArgs, pos: Pos) -> Result<Value, Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || key == "p" || key == "z" {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("{name}(): `{key}` is not an argument of the {name}() function"),
        ));
    }
    let ctx = format!("{name}()");
    let target = args
        .get("p", 0)
        .filter(|v| !v.is_undef())
        .ok_or_else(|| Diag::eval(pos, format!("{ctx} needs `p`")))?;
    if !looks_like_vnf(target) {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: the function form is implemented for a VNF only; paths and regions are not cut by the importer"
            ),
        ));
    }
    let z = match args.get("z", 1) {
        None => 0.0,
        Some(v) if v.is_undef() => 0.0,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{ctx}: `z` must be a number")))?,
    };
    let plane = if name == "top_half" {
        [0.0, 0.0, 1.0, z]
    } else {
        [0.0, 0.0, -1.0, -z]
    };
    let vnf = read(target, pos, &ctx)?;
    let mut cut = halfspace(&vnf, plane, pos, &ctx)?;
    cut.shape = match (&vnf.shape, name) {
        (Some(shape), _) => half_mask(&vnf.points, name == "top_half", z)
            .map(|mask| shape.clone().intersection(mask)),
        (None, _) => None,
    };
    Ok(cut.to_value())
}

fn half_mask(points: &[[f64; 3]], keep_above: bool, z: f64) -> Option<Shape> {
    if points.is_empty() {
        return None;
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in points {
        for (i, c) in p.iter().enumerate() {
            lo[i] = lo[i].min(*c);
            hi[i] = hi[i].max(*c);
        }
    }
    let side = [
        hi[0] - lo[0],
        hi[1] - lo[1],
        hi[2] - lo[2],
        (hi[2] - z).abs(),
        (z - lo[2]).abs(),
    ]
    .into_iter()
    .fold(0.0, f64::max)
    .max(1e-6);
    let cx = (lo[0] + hi[0]) / 2.0;
    let cy = (lo[1] + hi[1]) / 2.0;
    let z0 = if keep_above { z } else { z - side };
    Some(Shape::Cube([side, side, side]).translate([cx - side / 2.0, cy - side / 2.0, z0]))
}

fn halfspace(vnf: &Vnf, plane: [f64; 4], pos: Pos, ctx: &str) -> Result<Vnf, Diag> {
    let dist = |p: &[f64; 3]| plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] - plane[3];
    let mut welder = Welder::new();
    let mut faces: Vec<Vec<usize>> = Vec::new();
    let mut cut_edges: Vec<(usize, usize)> = Vec::new();
    for face in &vnf.faces {
        let pts: Vec<[f64; 3]> = face.iter().map(|&i| vnf.points[i]).collect();
        let dists: Vec<f64> = pts.iter().map(dist).collect();
        let inside: Vec<bool> = dists.iter().map(|d| *d >= -EPSILON).collect();
        if inside.iter().all(|b| !*b) {
            continue;
        }
        let count = pts.len();
        let mut ring: Vec<usize> = Vec::new();
        let mut enter = None;
        let mut exit = None;
        let mut transitions = 0;
        for k in 0..count {
            let next = (k + 1) % count;
            if inside[k] {
                ring.push(welder.add(pts[k]));
            }
            if inside[k] != inside[next] {
                transitions += 1;
                let t = (dists[k] / (dists[k] - dists[next])).clamp(0.0, 1.0);
                let crossing = [
                    pts[k][0] + t * (pts[next][0] - pts[k][0]),
                    pts[k][1] + t * (pts[next][1] - pts[k][1]),
                    pts[k][2] + t * (pts[next][2] - pts[k][2]),
                ];
                let id = welder.add(crossing);
                ring.push(id);
                if inside[k] {
                    exit = Some(id);
                } else {
                    enter = Some(id);
                }
            }
        }
        if transitions > 2 {
            return Err(Diag::eval(
                pos,
                format!("{ctx}: a face crosses the cut plane more than twice (a concave face), which the importer does not cut"),
            ));
        }
        ring.dedup();
        while ring.len() > 1 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            faces.push(ring);
        }
        if let (Some(enter), Some(exit)) = (enter, exit) {
            if enter != exit {
                cut_edges.push((enter, exit));
            }
        }
    }
    if !cut_edges.is_empty() {
        let cap = assemble_cap(&cut_edges, pos, ctx)?;
        if cap.len() >= 3 {
            faces.push(cap);
        }
    }
    Ok(Vnf {
        points: welder.points,
        faces,
        shape: None,
    })
}

fn assemble_cap(edges: &[(usize, usize)], pos: Pos, ctx: &str) -> Result<Vec<usize>, Diag> {
    let mut next: HashMap<usize, usize> = HashMap::new();
    for &(from, to) in edges {
        if next.insert(from, to).is_some() {
            return Err(Diag::eval(
                pos,
                format!("{ctx}: the cut outline touches itself, which the importer does not close"),
            ));
        }
    }
    let mut starts: Vec<usize> = next.keys().copied().collect();
    starts.sort_unstable();
    let mut seen: Vec<usize> = Vec::new();
    let mut loops: Vec<Vec<usize>> = Vec::new();
    for start in starts {
        if seen.contains(&start) {
            continue;
        }
        let mut path = vec![start];
        seen.push(start);
        let mut at = start;
        loop {
            let Some(&to) = next.get(&at) else {
                return Err(Diag::eval(
                    pos,
                    format!("{ctx}: the cut outline is open, so the importer cannot close the cut"),
                ));
            };
            if to == start {
                break;
            }
            if seen.contains(&to) {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "{ctx}: the cut outline touches itself, which the importer does not close"
                    ),
                ));
            }
            path.push(to);
            seen.push(to);
            at = to;
        }
        loops.push(path);
    }
    let long: Vec<Vec<usize>> = loops.into_iter().filter(|l| l.len() >= 3).collect();
    match long.len() {
        0 => Ok(Vec::new()),
        1 => Ok(long.into_iter().next().unwrap_or_default()),
        _ => Err(Diag::eval(
            pos,
            format!("{ctx}: the cut leaves more than one outline (a section with holes or islands), which the importer does not triangulate"),
        )),
    }
}

pub(crate) fn transform(
    target: &Value,
    apply: impl Fn([f64; 3]) -> [f64; 3],
    shape_apply: impl Fn(Shape) -> Option<Shape>,
    mirrors: bool,
    pos: Pos,
    ctx: &str,
) -> Result<Value, Diag> {
    let to_value = |p: [f64; 3]| Value::list(p.iter().map(|c| Value::Num(*c)).collect());
    if looks_like_vnf(target) {
        let mut vnf = read(target, pos, ctx)?;
        for p in vnf.points.iter_mut() {
            *p = apply(*p);
        }
        if mirrors {
            for face in vnf.faces.iter_mut() {
                face.reverse();
            }
        }
        vnf.shape = vnf.shape.and_then(shape_apply);
        return Ok(vnf.to_value());
    }
    if let Some(path) = target.as_path() {
        if let Some(items) = path.list.as_list() {
            let mut out = Vec::with_capacity(items.len());
            for item in &items {
                let point = item
                    .as_vec3(false)
                    .or_else(|_| item.as_vec2(false).map(|q| [q[0], q[1], 0.0]))
                    .map_err(|_| {
                        Diag::eval(
                            pos,
                            format!("{ctx}: `p` must be a VNF, a 3D point or a list of 3D points"),
                        )
                    })?;
                out.push(to_value(apply(point)));
            }
            let curve = path.curve.as_ref().and_then(|c| {
                let origin = apply([0.0, 0.0, 0.0]);
                match c {
                    SpineCurve::Polyline { points } => Some(SpineCurve::Polyline {
                        points: points.iter().map(|p| apply(*p)).collect(),
                    }),
                    SpineCurve::BSpline { points } => Some(SpineCurve::BSpline {
                        points: points.iter().map(|p| apply(*p)).collect(),
                    }),
                    SpineCurve::Arc { start, mid, end } => Some(SpineCurve::Arc {
                        start: apply(*start),
                        mid: apply(*mid),
                        end: apply(*end),
                    }),
                    SpineCurve::Circle {
                        center,
                        normal,
                        radius,
                    } => {
                        let c2 = apply(*center);
                        let n_tip = apply(*normal);
                        let nx = n_tip[0] - origin[0];
                        let ny = n_tip[1] - origin[1];
                        let nz = n_tip[2] - origin[2];
                        let len = (nx * nx + ny * ny + nz * nz).sqrt();
                        if len < 1e-12 || !radius.is_finite() {
                            None
                        } else {
                            Some(SpineCurve::Circle {
                                center: c2,
                                normal: [nx / len, ny / len, nz / len],
                                radius: *radius,
                            })
                        }
                    }
                }
            });
            return Ok(Value::path(Value::list(out), None, curve));
        }
    }
    if let Ok(point) = target.as_vec3(false) {
        return Ok(to_value(apply(point)));
    }
    if let Some(items) = target.as_list() {
        let mut out = Vec::with_capacity(items.len());
        for item in &items {
            let point = item.as_vec3(false).map_err(|_| {
                Diag::eval(
                    pos,
                    format!("{ctx}: `p` must be a VNF, a 3D point or a list of 3D points"),
                )
            })?;
            out.push(to_value(apply(point)));
        }
        return Ok(Value::list(out));
    }
    Err(Diag::eval(
        pos,
        format!("{ctx}: `p` must be a VNF, a 3D point or a list of 3D points"),
    ))
}

pub(crate) fn polyhedron(args: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || key == "vnf" || key == "convexity" {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("vnf_polyhedron(): `{key}` is not honoured by the importer; only `vnf` and `convexity` are"),
        ));
    }
    let target = args
        .get("vnf", 0)
        .filter(|v| !v.is_undef())
        .ok_or_else(|| Diag::eval(pos, "vnf_polyhedron() needs a `vnf`"))?;
    let vnf = read(target, pos, "vnf_polyhedron()")?;
    if vnf.faces.is_empty() {
        return Ok(None);
    }
    if let Some(shape) = vnf.shape {
        return Ok(Some(shape));
    }
    let value = vnf.to_value();
    let items = value.as_list().unwrap_or_default();
    let forwarded = EArgs {
        positional: items,
        named: HashMap::new(),
    };
    crate::polyhedron::polyhedron(&forwarded, pos)
}
