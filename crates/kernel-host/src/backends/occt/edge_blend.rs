use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, Shape};

pub(crate) fn edge_blend(
    shape: &ffi::topo_ds::TopoDS_Shape,
    radius: f64,
    chamfer: bool,
) -> Result<Shape> {
    if !radius.is_finite() || radius <= 0.0 {
        bail!("edge_blend() needs a finite positive radius");
    }
    let edges = edges(shape);
    if edges.is_empty() {
        bail!("edge_blend() found no edges to blend");
    }
    let progress = ffi::message::Message_ProgressRange_new();
    let blended = if chamfer {
        let mut maker = ffi::b_rep_fillet_api::BRepFilletAPI_MakeChamfer_new(shape);
        for edge in &edges {
            maker.pin_mut().add_edge(radius, edge);
        }
        maker.pin_mut().Build(&progress);
        if !maker.IsDone() {
            bail!("OCCT could not chamfer every edge at distance {radius}");
        }
        clone_shape(maker.pin_mut().Shape())
    } else {
        let mut maker = ffi::b_rep_fillet_api::BRepFilletAPI_MakeFillet_new(shape);
        for edge in &edges {
            maker.pin_mut().add_edge(radius, edge);
        }
        maker.pin_mut().Build(&progress);
        if !maker.IsDone() {
            bail!("OCCT could not fillet every edge at radius {radius}");
        }
        clone_shape(maker.pin_mut().Shape())
    };
    if blended.IsNull() {
        bail!("OCCT produced an empty shape while blending edges");
    }
    Ok(blended)
}

fn edges(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE);
    let mut found = Vec::new();
    while explorer.More() {
        found.push(ffi::topo_ds::TopoDS_Edge_to_owned(
            ffi::topo_ds::TopoDS::Edge(explorer.Current()),
        ));
        explorer.pin_mut().Next();
    }
    found
}
