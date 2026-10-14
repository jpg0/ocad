use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use crate::geometry::SweepCap;

use super::{clone_shape, Shape};

const EPSILON: f64 = 1e-9;

const CAP_ARC_DEGREES: f64 = 6.0;

pub(crate) fn sweep(
    profile: &[[f64; 2]],
    spine: &[[f64; 3]],
    closed: bool,
    caps: SweepCap,
) -> Result<Shape> {
    if closed && caps != SweepCap::None {
        bail!("a closed sweep has no ends to cap, so it cannot take caps");
    }
    let profile = profile_points(profile)?;
    let spine = spine_points(spine, closed)?;
    let tangents = path_tangents(&spine, closed)?;
    let frames = frames(&spine, &tangents)?;

    let tube = loft(
        &section_wires(&profile, &spine, &frames)?,
        caps != SweepCap::None,
        closed,
    )?;
    let SweepCap::Rounded(height) = caps else {
        return Ok(tube);
    };
    let last = spine.len() - 1;
    let start = cap_solid(
        &profile,
        spine[0],
        frames[0],
        scale(tangents[0], -1.0),
        height,
    )?;
    let end = cap_solid(&profile, spine[last], frames[last], tangents[last], height)?;
    fuse(fuse(tube, start)?, end)
}

fn loft(
    sections: &[cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>],
    solid: bool,
    closed: bool,
) -> Result<Shape> {
    let mut loft = ffi::b_rep_offset_api::BRepOffsetAPI_ThruSections_new(solid);
    for section in sections {
        loft.pin_mut().AddWire(section);
    }
    if closed {
        loft.pin_mut().AddWire(&sections[0]);
    }
    let progress = ffi::message::Message_ProgressRange_new();
    loft.pin_mut().Build(&progress);
    if !loft.IsDone() {
        bail!("OCCT could not loft the sweep sections into a shell");
    }
    let shape = clone_shape(loft.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty sweep");
    }
    Ok(shape)
}

fn fuse(base: Shape, cap: Shape) -> Result<Shape> {
    let mut fused = ffi::b_rep_algo_api::BRepAlgoAPI_Fuse_new(&base, &cap);
    if !fused.IsDone() {
        bail!("OCCT could not fuse a rounded sweep cap onto the sweep");
    }
    let shape = clone_shape(fused.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty sweep");
    }
    Ok(shape)
}

fn cap_solid(
    profile: &[[f64; 2]],
    origin: [f64; 3],
    frame: ([f64; 3], [f64; 3]),
    along: [f64; 3],
    height: f64,
) -> Result<Shape> {
    if !height.is_finite() || height <= 0.0 {
        bail!("a rounded sweep cap needs a positive, finite height, got {height}");
    }
    let steps = (90.0 / CAP_ARC_DEGREES).round().max(1.0) as u32;
    let mut sections = Vec::with_capacity(steps as usize + 1);
    sections.push(polyline_wire(
        &place(profile, origin, frame),
        true,
        "profile",
    )?);
    for i in 1..=steps {
        let angle = std::f64::consts::FRAC_PI_2 * (i as f64) / (steps as f64);
        let rise = height * angle.sin();
        let inset = height - height * angle.cos();
        let eroded = inset_profile(profile, inset)?;
        let placed = place(&eroded, add(origin, scale(along, rise)), frame);
        sections.push(polyline_wire(&placed, true, "profile")?);
    }
    loft(&sections, true, false)
}

fn inset_profile(profile: &[[f64; 2]], inset: f64) -> Result<Vec<[f64; 2]>> {
    if inset <= 0.0 {
        return Ok(profile.to_vec());
    }
    let n = profile.len();
    let area = signed_area(profile);
    if area.abs() <= EPSILON {
        bail!("the sweep profile encloses no area");
    }
    let orientation = if area > 0.0 { 1.0 } else { -1.0 };
    let mut turn = 0.0;
    for i in 0..n {
        let d1 = sub2(profile[(i + 1) % n], profile[i]);
        let d2 = sub2(profile[(i + 2) % n], profile[(i + 1) % n]);
        let (Some(d1), Some(d2)) = (unit2(d1), unit2(d2)) else {
            bail!("the sweep profile repeats the point at index {i}");
        };
        let c = cross2(d1, d2) * orientation;
        if c < -EPSILON {
            bail!("a rounded sweep cap needs a convex profile, and this one turns the wrong way at index {i}");
        }
        turn += c.clamp(-1.0, 1.0).asin();
    }
    if (turn - std::f64::consts::TAU).abs() > 1e-6 {
        bail!("a rounded sweep cap needs a convex profile, and this one does not close around it");
    }
    let lines: Vec<([f64; 2], [f64; 2])> = (0..n)
        .map(|i| {
            let a = profile[i];
            let d = sub2(profile[(i + 1) % n], a);
            let dir = scale2(d, 1.0 / norm2(d));
            let inward = [-orientation * dir[1], orientation * dir[0]];
            (add2(a, scale2(inward, inset)), dir)
        })
        .collect();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = lines[(i + n - 1) % n];
        let cur = lines[i];
        let denom = cross2(prev.1, cur.1);
        out.push(if denom.abs() <= EPSILON {
            cur.0
        } else {
            let s = cross2(sub2(cur.0, prev.0), cur.1) / denom;
            add2(prev.0, scale2(prev.1, s))
        });
    }
    for (i, vertex) in out.iter().enumerate() {
        for (j, (point, dir)) in lines.iter().enumerate() {
            if j == i || j == (i + 1) % n {
                continue;
            }
            if cross2(*dir, sub2(*vertex, *point)) * orientation < -EPSILON {
                bail!("a rounded sweep cap of this height collapses the profile");
            }
        }
    }
    Ok(out)
}

fn profile_points(profile: &[[f64; 2]]) -> Result<Vec<[f64; 2]>> {
    if profile.len() < 3 {
        bail!(
            "a sweep profile needs at least three points, got {}",
            profile.len()
        );
    }
    if profile
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        bail!("a sweep profile has a point that is not finite");
    }
    if signed_area(profile).abs() <= EPSILON {
        bail!("the sweep profile encloses no area");
    }
    Ok(profile.to_vec())
}

fn spine_points(spine: &[[f64; 3]], closed: bool) -> Result<Vec<[f64; 3]>> {
    if spine.len() < 2 {
        bail!(
            "a sweep spine needs at least two points, got {}",
            spine.len()
        );
    }
    if spine.iter().any(|p| p.iter().any(|c| !c.is_finite())) {
        bail!("a sweep spine has a point that is not finite");
    }
    let mut points = spine.to_vec();
    if closed && distance(points[0], points[points.len() - 1]) <= EPSILON {
        points.pop();
    }
    if points.len() < 2 {
        bail!("a sweep spine needs at least two distinct points");
    }
    for i in 0..points.len() - 1 {
        if distance(points[i], points[i + 1]) <= EPSILON {
            bail!("the sweep spine repeats the point at index {i}, so a segment has no direction");
        }
    }
    if closed && distance(points[0], points[points.len() - 1]) <= EPSILON {
        bail!("a closed sweep spine repeats its first point before its last segment");
    }
    repeated_vertex(&points, closed)?;
    doubled_back(&points, closed)?;
    crossing(&points, closed)?;
    Ok(points)
}

fn repeated_vertex(points: &[[f64; 3]], closed: bool) -> Result<()> {
    let n = points.len();
    for i in 0..n {
        for j in (i + 2)..n {
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            if distance(points[i], points[j]) <= EPSILON {
                bail!(
                    "the sweep spine visits the point at index {j} twice, at indices {i} and {j}"
                );
            }
        }
    }
    Ok(())
}

fn doubled_back(points: &[[f64; 3]], closed: bool) -> Result<()> {
    let n = points.len();
    if n < 3 {
        return Ok(());
    }
    let (first, last) = if closed { (0, n) } else { (1, n - 1) };
    for i in first..last {
        let before = sub(points[i], points[(i + n - 1) % n]);
        let after = sub(points[(i + 1) % n], points[i]);
        let (Some(before), Some(after)) = (unit(before), unit(after)) else {
            continue;
        };
        if dot(before, after) < -1.0 + EPSILON {
            bail!("the sweep spine doubles back on itself at point {i}");
        }
    }
    Ok(())
}

fn crossing(points: &[[f64; 3]], closed: bool) -> Result<()> {
    let n = points.len();
    let segments = if closed { n } else { n - 1 };
    for i in 0..segments {
        for j in (i + 1)..segments {
            if j == i + 1 || (closed && i == 0 && j == segments - 1) {
                continue;
            }
            let d = segment_distance(
                points[i],
                points[(i + 1) % n],
                points[j],
                points[(j + 1) % n],
            );
            if d <= EPSILON {
                bail!("the sweep spine crosses itself between points {i} and {j}");
            }
        }
    }
    Ok(())
}

fn path_tangents(points: &[[f64; 3]], closed: bool) -> Result<Vec<[f64; 3]>> {
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    let mut push = |d: [f64; 3]| -> Result<()> {
        out.push(
            unit(d)
                .ok_or_else(|| anyhow!("the sweep spine has a point where the tangent vanishes"))?,
        );
        Ok(())
    };
    if closed {
        for i in 0..n {
            push(sub(points[(i + 1) % n], points[(i + n - 1) % n]))?;
        }
    } else if n < 3 {
        push(sub(points[1], points[0]))?;
        push(sub(points[n - 1], points[n - 2]))?;
    } else {
        push(sub(
            scale(sub(points[1], points[0]), 3.0),
            sub(points[2], points[1]),
        ))?;
        for i in 1..n - 1 {
            push(sub(points[i + 1], points[i - 1]))?;
        }
        push(sub(
            sub(points[n - 3], points[n - 2]),
            scale(sub(points[n - 2], points[n - 1]), 3.0),
        ))?;
    }
    Ok(out)
}

fn frames(points: &[[f64; 3]], tangents: &[[f64; 3]]) -> Result<Vec<([f64; 3], [f64; 3])>> {
    let up = if tangents[0][2].abs() > std::f64::consts::FRAC_1_SQRT_2 {
        [0.0, -1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let mut r = unit(sub(up, scale(tangents[0], dot(up, tangents[0])))).ok_or_else(|| {
        anyhow!("the sweep spine's first segment is parallel to the sweep normal")
    })?;
    let mut out = Vec::with_capacity(points.len());
    out.push((cross(r, tangents[0]), r));
    for i in 0..points.len() - 1 {
        let v1 = sub(points[i + 1], points[i]);
        let c1 = dot(v1, v1);
        let reflected_r = sub(r, scale(v1, 2.0 * dot(v1, r) / c1));
        let reflected_t = sub(tangents[i], scale(v1, 2.0 * dot(v1, tangents[i]) / c1));
        let v2 = sub(tangents[i + 1], reflected_t);
        let c2 = dot(v2, v2);
        r = if c2 <= EPSILON {
            reflected_r
        } else {
            sub(reflected_r, scale(v2, 2.0 * dot(v2, reflected_r) / c2))
        };
        out.push((cross(r, tangents[i + 1]), r));
    }
    Ok(out)
}

fn section_wires(
    profile: &[[f64; 2]],
    points: &[[f64; 3]],
    frames: &[([f64; 3], [f64; 3])],
) -> Result<Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>>> {
    points
        .iter()
        .zip(frames)
        .map(|(origin, frame)| polyline_wire(&place(profile, *origin, *frame), true, "profile"))
        .collect()
}

fn place(profile: &[[f64; 2]], origin: [f64; 3], frame: ([f64; 3], [f64; 3])) -> Vec<[f64; 3]> {
    let (x_axis, y_axis) = frame;
    profile
        .iter()
        .map(|p| add(origin, add(scale(x_axis, p[0]), scale(y_axis, p[1]))))
        .collect()
}

fn polyline_wire(
    points: &[[f64; 3]],
    closed: bool,
    what: &str,
) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    let count = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    for i in 0..count {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let pa = ffi::gp::new_point(a[0], a[1], a[2]);
        let pb = ffi::gp::new_point(b[0], b[1], b[2]);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&pa, &pb);
        if !edge.IsDone() {
            bail!("OCCT could not build a {what} edge from {a:?} to {b:?}");
        }
        wire.pin_mut().add_edge(edge.pin_mut().Edge());
    }
    if !wire.IsDone() {
        bail!("OCCT could not join the {what} into one wire");
    }
    Ok(ffi::topo_ds::TopoDS_Wire_to_owned(wire.pin_mut().Wire()))
}

fn face_count(shape: &ffi::topo_ds::TopoDS_Shape) -> usize {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    let mut faces = 0;
    while explorer.More() {
        faces += 1;
        explorer.pin_mut().Next();
    }
    faces
}

fn signed_area(profile: &[[f64; 2]]) -> f64 {
    (0..profile.len())
        .map(|i| {
            let a = profile[i];
            let b = profile[(i + 1) % profile.len()];
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

fn segment_distance(p1: [f64; 3], q1: [f64; 3], p2: [f64; 3], q2: [f64; 3]) -> f64 {
    let d1 = sub(q1, p1);
    let d2 = sub(q2, p2);
    let r = sub(p1, p2);
    let a = dot(d1, d1);
    let e = dot(d2, d2);
    let f = dot(d2, r);
    let (s, t) = if a <= EPSILON && e <= EPSILON {
        return norm(r);
    } else if a <= EPSILON {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= EPSILON {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let mut s = if denom.abs() > EPSILON {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let mut t = (b * s + f) / e;
            if t < 0.0 {
                t = 0.0;
                s = (-c / a).clamp(0.0, 1.0);
            } else if t > 1.0 {
                t = 1.0;
                s = ((b - c) / a).clamp(0.0, 1.0);
            }
            (s, t)
        }
    };
    norm(sub(add(p1, scale(d1, s)), add(p2, scale(d2, t))))
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = norm(a);
    if n <= EPSILON {
        None
    } else {
        Some(scale(a, 1.0 / n))
    }
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    norm(sub(a, b))
}

fn add2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale2(a: [f64; 2], k: f64) -> [f64; 2] {
    [a[0] * k, a[1] * k]
}

fn norm2(a: [f64; 2]) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

fn unit2(a: [f64; 2]) -> Option<[f64; 2]> {
    let n = norm2(a);
    if n <= EPSILON {
        None
    } else {
        Some(scale2(a, 1.0 / n))
    }
}

fn cross2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
