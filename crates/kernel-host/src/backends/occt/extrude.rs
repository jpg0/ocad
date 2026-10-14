use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use super::{apply_general_transform, bounding_box, clone_shape, face_count, translated, Shape};

const PLANE_TOLERANCE: f64 = 1e-6;

const VERTEX_TOLERANCE: f64 = 1e-9;

const DEGENERATE_FACE: f64 = 1e-9;

pub(crate) fn linear_extrude(
    shape: &ffi::topo_ds::TopoDS_Shape,
    height: f64,
    center: bool,
    twist: f64,
    scale: [f64; 2],
    _slices: u32,
) -> Result<Shape> {
    if !height.is_finite() || height == 0.0 {
        bail!("linear_extrude() needs a non-zero height");
    }
    if twist != 0.0 {
        bail!("the OCCT backend does not implement linear_extrude() twist yet");
    }
    if !scale.iter().all(|s| s.is_finite()) {
        bail!("linear_extrude() needs a finite scale");
    }
    let scale = [scale[0].max(0.0), scale[1].max(0.0)];
    if scale == [0.0, 0.0] {
        bail!(
            "the OCCT backend does not implement a linear_extrude() scale that collapses the section to a point, whether by a zero scale or by one zero in each axis"
        );
    }
    let solid = if scale == [1.0, 1.0] {
        prism(shape, height)?
    } else {
        loft(shape, height, scale)?
    };
    if center {
        Ok(translated(&solid, [0.0, 0.0, -height / 2.0]))
    } else {
        Ok(solid)
    }
}

fn prism(shape: &ffi::topo_ds::TopoDS_Shape, height: f64) -> Result<Shape> {
    let vector = ffi::gp::new_vec(0.0, 0.0, height);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakePrism_new(shape, &vector, true, true);
    if !maker.IsDone() {
        bail!("OCCT could not extrude the 2D shape");
    }
    Ok(clone_shape(maker.pin_mut().Shape()))
}

fn loft(shape: &ffi::topo_ds::TopoDS_Shape, height: f64, scale: [f64; 2]) -> Result<Shape> {
    planar(shape)?;
    let mut tubes = Vec::new();
    for face in faces(shape) {
        let outer = ffi::b_rep_tools::outer_wire(&face);
        if outer.is_null() {
            bail!("linear_extrude() could not find the outline of a 2D face");
        }
        let mut tube = loft_wire(&outer, height, scale)?;
        for hole in holes(&face, &outer) {
            tube = cut(&tube, &loft_wire(&hole, height, scale)?)?;
        }
        tubes.push(tube);
    }
    let mut tubes = tubes.into_iter();
    let first = tubes
        .next()
        .ok_or_else(|| anyhow!("linear_extrude() needs a 2D face to scale"))?;
    tubes.try_fold(first, |solid, tube| fuse(&solid, &tube))
}

fn loft_wire(wire: &ffi::topo_ds::TopoDS_Wire, height: f64, scale: [f64; 2]) -> Result<Shape> {
    let mut loft = ffi::b_rep_offset_api::BRepOffsetAPI_ThruSections_new(true);
    loft.pin_mut().AddWire(wire);
    let top = section(wire, height, scale)?;
    loft.pin_mut().AddWire(&top);
    let progress = ffi::message::Message_ProgressRange_new();
    loft.pin_mut().Build(&progress);
    if !loft.IsDone() {
        bail!("OCCT could not loft the scaled linear_extrude() sections");
    }
    let shape = clone_shape(loft.pin_mut().Shape());
    let shape = if scale[0] == 0.0 || scale[1] == 0.0 {
        without_degenerate_faces(&shape)?
    } else {
        shape
    };
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty linear_extrude()");
    }
    Ok(shape)
}

fn without_degenerate_faces(shape: &Shape) -> Result<Shape> {
    let found = faces(shape);
    let largest = found.iter().map(|face| face_area(face)).fold(0.0, f64::max);
    if largest <= 0.0 {
        bail!("OCCT collapsed the whole linear_extrude() section");
    }
    let kept: Vec<_> = found
        .into_iter()
        .filter(|face| face_area(face) > largest * DEGENERATE_FACE)
        .collect();
    if kept.is_empty() {
        bail!("OCCT collapsed the whole linear_extrude() section");
    }
    let mut shell = ffi::topo_ds::TopoDS_Shell_new();
    let builder = ffi::b_rep::BRep_Builder_new();
    let builder = ffi::b_rep::BRep_Builder_upcast_to_topods_builder(&builder);
    builder.MakeShell(shell.pin_mut());
    let mut shell = ffi::topo_ds::TopoDS_Shell_as_shape(shell);
    for face in &kept {
        builder.Add(shell.pin_mut(), ffi::topo_ds::cast_face_to_shape(face));
    }
    let mut solid =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeSolid_new(ffi::topo_ds::TopoDS::Shell(&shell));
    if !solid.IsDone() {
        bail!("OCCT could not close the collapsed linear_extrude() back into a solid");
    }
    Ok(clone_shape(solid.pin_mut().Shape()))
}

fn face_area(face: &ffi::topo_ds::TopoDS_Face) -> f64 {
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::SurfaceProperties(
        ffi::topo_ds::cast_face_to_shape(face),
        props.pin_mut(),
        false,
        false,
    );
    props.Mass()
}

fn section(
    wire: &ffi::topo_ds::TopoDS_Wire,
    z: f64,
    scale: [f64; 2],
) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    if scale[0] == 0.0 || scale[1] == 0.0 {
        return collapsed_section(wire, z, scale);
    }
    transformed_wire(wire, z, scale)
        .ok_or_else(|| anyhow!("OCCT could not turn a linear_extrude() section back into a wire"))
}

fn collapsed_section(
    wire: &ffi::topo_ds::TopoDS_Wire,
    z: f64,
    scale: [f64; 2],
) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    if let Some(collapsed) = transformed_wire(wire, z, scale) {
        return Ok(collapsed);
    }
    let Some((min, max)) = bounding_box(ffi::topo_ds::cast_wire_to_shape(wire)) else {
        bail!("linear_extrude() needs a non-empty 2D section to scale");
    };
    let (a, b) = if scale[0] == 0.0 {
        ([0.0, min[1] * scale[1], z], [0.0, max[1] * scale[1], z])
    } else {
        ([min[0] * scale[0], 0.0, z], [max[0] * scale[0], 0.0, z])
    };
    let pa = ffi::gp::new_point(a[0], a[1], a[2]);
    let pb = ffi::gp::new_point(b[0], b[1], b[2]);
    let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&pa, &pb);
    if !edge.IsDone() {
        bail!("OCCT could not build the collapsed linear_extrude() section as a line");
    }
    let mut out = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    out.pin_mut().add_edge(edge.pin_mut().Edge());
    if !out.IsDone() {
        bail!("OCCT could not join the collapsed linear_extrude() section into a wire");
    }
    Ok(ffi::topo_ds::TopoDS_Wire_to_owned(out.pin_mut().Wire()))
}

fn transformed_wire(
    wire: &ffi::topo_ds::TopoDS_Wire,
    z: f64,
    scale: [f64; 2],
) -> Option<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut transform = ffi::gp::new_gp_GTrsf();
    transform.pin_mut().SetValue(1, 1, scale[0]);
    transform.pin_mut().SetValue(2, 2, scale[1]);
    let scaled = apply_general_transform(ffi::topo_ds::cast_wire_to_shape(wire), &transform);
    if scaled.IsNull() {
        return None;
    }
    let placed = translated(&scaled, [0.0, 0.0, z]);
    if !matches!(
        placed.ShapeType(),
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE
    ) {
        return None;
    }
    Some(ffi::topo_ds::TopoDS_Wire_to_owned(
        ffi::topo_ds::TopoDS::Wire(&placed),
    ))
}

fn planar(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<()> {
    let Some((min, max)) = bounding_box(shape) else {
        bail!("linear_extrude() needs a non-empty 2D shape to scale");
    };
    let extent = (max[0] - min[0])
        .abs()
        .max((max[1] - min[1]).abs())
        .max(1.0);
    let tolerance = PLANE_TOLERANCE * extent;
    if min[2].abs() > tolerance || max[2].abs() > tolerance {
        bail!("linear_extrude() needs a 2D shape in the XY plane to scale");
    }
    Ok(())
}

fn faces(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Face>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    let mut out = Vec::new();
    while explorer.More() {
        out.push(ffi::topo_ds::TopoDS_Face_to_owned(
            ffi::topo_ds::TopoDS::Face(explorer.Current()),
        ));
        explorer.pin_mut().Next();
    }
    out
}

fn holes(
    face: &ffi::topo_ds::TopoDS_Face,
    outer: &ffi::topo_ds::TopoDS_Wire,
) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let anchor = first_vertex(ffi::topo_ds::cast_wire_to_shape(outer));
    let mut explorer = ffi::top_exp::TopExp_Explorer_new(
        ffi::topo_ds::cast_face_to_shape(face),
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE,
    );
    let mut out = Vec::new();
    while explorer.More() {
        let wire = ffi::topo_ds::TopoDS::Wire(explorer.Current());
        let start = first_vertex(ffi::topo_ds::cast_wire_to_shape(wire));
        let same = match (anchor, start) {
            (Some(a), Some(b)) => same_point(a, b),
            _ => false,
        };
        if !same {
            out.push(ffi::topo_ds::TopoDS_Wire_to_owned(wire));
        }
        explorer.pin_mut().Next();
    }
    out
}

fn first_vertex(shape: &ffi::topo_ds::TopoDS_Shape) -> Option<[f64; 3]> {
    let explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_VERTEX);
    if !explorer.More() {
        return None;
    }
    let vertex = ffi::topo_ds::TopoDS::Vertex(explorer.Current());
    let point = ffi::b_rep::BRep_Tool_Pnt(vertex);
    Some([point.X(), point.Y(), point.Z()])
}

fn same_point(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|axis| {
        let tolerance = VERTEX_TOLERANCE * a[axis].abs().max(1.0);
        (a[axis] - b[axis]).abs() <= tolerance
    })
}

fn fuse(base: &Shape, addition: &Shape) -> Result<Shape> {
    let mut fused = ffi::b_rep_algo_api::BRepAlgoAPI_Fuse_new(base, addition);
    if !fused.IsDone() {
        bail!("OCCT could not fuse the pieces of a scaled linear_extrude()");
    }
    let shape = clone_shape(fused.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty linear_extrude()");
    }
    Ok(shape)
}

fn cut(base: &Shape, tool: &Shape) -> Result<Shape> {
    let mut cut = ffi::b_rep_algo_api::BRepAlgoAPI_Cut_new(base, tool);
    if !cut.IsDone() {
        bail!("OCCT could not cut a hole out of a scaled linear_extrude()");
    }
    let shape = clone_shape(cut.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT cut a scaled linear_extrude() away to nothing");
    }
    Ok(shape)
}
