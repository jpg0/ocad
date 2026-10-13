use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, Shape};
use crate::geometry::OffsetJoin;

pub(crate) fn offset_2d(
    shape: &ffi::topo_ds::TopoDS_Shape,
    delta: f64,
    _segments: u32,
    join: OffsetJoin,
) -> Result<Shape> {
    if !delta.is_finite() {
        bail!("offset() needs a finite delta");
    }
    if delta == 0.0 {
        return Ok(clone_shape(shape));
    }
    let join = match join {
        OffsetJoin::Sharp => ffi::geom_abs::GeomAbs_JoinType::GeomAbs_Intersection,
        OffsetJoin::Round | OffsetJoin::Chamfer => bail!(
            "the OCCT backend implements only the sharp (mitered) offset join, not {join:?}"
        ),
    };
    let mut maker = match first_face(shape) {
        Some(face) => ffi::b_rep_offset_api::BRepOffsetAPI_MakeOffset_face_new(&face, join),
        None => match wires(shape).into_iter().next() {
            Some(wire) => ffi::b_rep_offset_api::BRepOffsetAPI_MakeOffset_wire_new(&wire, join),
            None => bail!("offset() needs a planar face or wire to offset"),
        },
    };
    maker.pin_mut().Perform(delta, 0.0);
    if !maker.IsDone() {
        bail!("OCCT could not offset the 2D shape by {delta}");
    }
    let outline = clone_shape(maker.pin_mut().Shape());
    let mut outlines = wires(&outline);
    if outlines.is_empty() {
        bail!("OCCT offset left no outline to rebuild a face from");
    }
    if outlines.len() > 1 {
        bail!("the OCCT backend does not implement offset() of a region with holes yet");
    }
    let mut face = ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(&outlines.remove(0), true);
    if !face.IsDone() {
        bail!("OCCT could not rebuild a face from the offset outline");
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}

fn first_face(
    shape: &ffi::topo_ds::TopoDS_Shape,
) -> Option<cxx::UniquePtr<ffi::topo_ds::TopoDS_Face>> {
    let explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    if explorer.More() {
        Some(ffi::topo_ds::TopoDS_Face_to_owned(
            ffi::topo_ds::TopoDS::Face(explorer.Current()),
        ))
    } else {
        None
    }
}

fn wires(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE);
    let mut found = Vec::new();
    while explorer.More() {
        found.push(ffi::topo_ds::TopoDS_Wire_to_owned(
            ffi::topo_ds::TopoDS::Wire(explorer.Current()),
        ));
        explorer.pin_mut().Next();
    }
    found
}
