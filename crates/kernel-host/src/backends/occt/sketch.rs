use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, Shape};

pub(crate) fn square(size: [f64; 2], center: bool) -> Result<Shape> {
    if !size[0].is_finite() || !size[1].is_finite() || size[0] <= 0.0 || size[1] <= 0.0 {
        bail!("square() needs positive sizes");
    }
    let (w, d) = (size[0], size[1]);
    let (x0, y0) = if center {
        (-w / 2.0, -d / 2.0)
    } else {
        (0.0, 0.0)
    };
    polygon(&[
        [x0, y0],
        [x0 + w, y0],
        [x0 + w, y0 + d],
        [x0, y0 + d],
    ])
}

pub(crate) fn circle(radius: f64, segments: u32) -> Result<Shape> {
    if !radius.is_finite() || radius <= 0.0 {
        bail!("circle() needs a positive radius");
    }
    if segments >= 3 {
        let points: Vec<[f64; 2]> = (0..segments)
            .map(|i| {
                let t = std::f64::consts::TAU * (i as f64) / (segments as f64);
                [radius * t.cos(), radius * t.sin()]
            })
            .collect();
        return polygon(&points);
    }
    let axis = super::axis2([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let circle = ffi::gp::gp_Circ_new(&axis, radius);
    let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_circle(&circle);
    if !edge.IsDone() {
        bail!("OCCT could not build a circle edge");
    }
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    wire.pin_mut().add_edge(edge.pin_mut().Edge());
    if !wire.IsDone() {
        bail!("OCCT could not build a circle wire");
    }
    let mut face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(wire.pin_mut().Wire(), true);
    if !face.IsDone() {
        bail!("OCCT could not build a circle face");
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}

pub(crate) fn polygon(points: &[[f64; 2]]) -> Result<Shape> {
    if points.len() < 3 {
        bail!("a 2D shape needs at least three points");
    }
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        if (dx * dx + dy * dy).sqrt() <= 1e-12 {
            continue;
        }
        let pa = ffi::gp::new_point(a[0], a[1], 0.0);
        let pb = ffi::gp::new_point(b[0], b[1], 0.0);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&pa, &pb);
        if !edge.IsDone() {
            bail!("a 2D shape has a degenerate edge");
        }
        wire.pin_mut().add_edge(edge.pin_mut().Edge());
    }
    if !wire.IsDone() {
        bail!("a 2D shape's outline did not close into a wire");
    }
    let mut face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(wire.pin_mut().Wire(), true);
    if !face.IsDone() {
        bail!("a 2D shape's outline is not planar");
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}
