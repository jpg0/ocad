use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use crate::geometry::{LoftLayer, LoftRim, OffsetJoin, Profile2D};

use super::{bounding_box, clone_shape, face_count, Shape};

const EPSILON: f64 = 1e-9;

const AREA_SLACK: f64 = 2.0;

const CAP_TOLERANCE: f64 = 1e-6;

const SKIN_PRECISION: f64 = 1e-6;

#[allow(clippy::too_many_arguments)]
pub(crate) fn loft(
    profile: &Profile2D,
    profile_shape: Option<&ffi::topo_ds::TopoDS_Shape>,
    layers: &[LoftLayer],
    join: OffsetJoin,
    caps: bool,
    smooth: bool,
    bottom: Option<LoftRim>,
    top: Option<LoftRim>,
) -> Result<Shape> {
    if !caps {
        bail!(
            "a loft of an open profile has no bottom or top face to close it with, so it is not a \
             solid; the backend builds only capped lofts"
        );
    }
    let layers = layer_breaks(layers)?;
    let join = join_type(join)?;
    validate_rim(bottom)?;
    validate_rim(top)?;

    let (face, base_wire) = profile_face_and_wire(profile, profile_shape)?;

    let mut sections = Vec::with_capacity(layers.len());
    for layer in &layers {
        let outline = if layer.delta == 0.0 {
            clone_wire(&base_wire)
        } else {
            section(&face, layer.delta, join)?
        };
        sections.push(super::translated(
            ffi::topo_ds::cast_wire_to_shape(&outline),
            [0.0, 0.0, layer.z],
        ));
    }

    let mut shape = if smooth {
        skin_smooth(&sections)?
    } else {
        skin_ruled(&sections)?
    };
    let z_min = layers.first().expect("at least two layers").z;
    let z_max = layers.last().expect("at least two layers").z;

    if let Some(rim) = bottom {
        shape = apply_rim(&shape, z_min, rim)?;
    }
    if let Some(rim) = top {
        shape = apply_rim(&shape, z_max, rim)?;
    }

    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty loft");
    }
    Ok(shape)
}

fn skin_smooth(sections: &[Shape]) -> Result<Shape> {
    let mut thru =
        ffi::b_rep_offset_api::BRepOffsetAPI_ThruSections_new_ruled(true, false, SKIN_PRECISION);
    thru.pin_mut().CheckCompatibility(true);
    thru.pin_mut().SetSmoothing(true);
    for section in sections {
        thru.pin_mut()
            .AddWire(ffi::topo_ds::TopoDS::Wire(section));
    }
    let progress = ffi::message::Message_ProgressRange_new();
    thru.pin_mut().Build(&progress);
    if !thru.IsDone() {
        bail!("OCCT could not skin the loft sections into a solid");
    }
    let shape = clone_shape(thru.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty loft");
    }
    Ok(shape)
}

fn skin_ruled(sections: &[Shape]) -> Result<Shape> {
    let areas: Vec<f64> = sections
        .iter()
        .map(|section| outline_area(section))
        .collect();
    let mut solid: Option<Shape> = None;
    for (i, pair) in sections.windows(2).enumerate() {
        let band = band(&pair[0], &pair[1], areas[i], areas[i + 1])?;
        solid = Some(match solid {
            None => band,
            Some(so_far) => fuse(so_far, band)?,
        });
    }
    Ok(solid.expect("a loft of at least two layers has at least one band"))
}

fn band(
    lower: &ffi::topo_ds::TopoDS_Shape,
    upper: &ffi::topo_ds::TopoDS_Shape,
    lower_area: f64,
    upper_area: f64,
) -> Result<Shape> {
    let mut trouble = Vec::new();
    for (first, second) in [(lower, upper), (upper, lower)] {
        match ruled(first, second) {
            Ok(shape) => {
                if is_band(&shape, lower, upper, lower_area, upper_area) {
                    return Ok(shape);
                }
                trouble.push(
                    "the surface OCCT ruled between them does not enclose the band they bound"
                        .to_string(),
                );
            }
            Err(error) => trouble.push(format!("{error}")),
        }
    }
    Err(anyhow!(
        "OCCT could not rule a surface between two neighbouring layers of the loft, starting from \
         either layer: {}; {}",
        trouble[0],
        trouble[1]
    ))
}

fn ruled(lower: &ffi::topo_ds::TopoDS_Shape, upper: &ffi::topo_ds::TopoDS_Shape) -> Result<Shape> {
    let mut loft = ffi::b_rep_offset_api::BRepOffsetAPI_ThruSections_new(true);
    loft.pin_mut().AddWire(ffi::topo_ds::TopoDS::Wire(lower));
    loft.pin_mut().AddWire(ffi::topo_ds::TopoDS::Wire(upper));
    let progress = ffi::message::Message_ProgressRange_new();
    loft.pin_mut().Build(&progress);
    if !loft.IsDone() {
        bail!("OCCT left the two layers unjoined");
    }
    let shape = clone_shape(loft.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty band");
    }
    Ok(shape)
}

fn is_band(
    shape: &ffi::topo_ds::TopoDS_Shape,
    lower: &ffi::topo_ds::TopoDS_Shape,
    upper: &ffi::topo_ds::TopoDS_Shape,
    lower_area: f64,
    upper_area: f64,
) -> bool {
    let (Some((_, lower_max)), Some((upper_min, _))) = (bounding_box(lower), bounding_box(upper))
    else {
        return false;
    };
    let height = upper_min[2] - lower_max[2];
    if !height.is_finite() || height <= 0.0 {
        return false;
    }
    let least = lower_area.min(upper_area) * height / AREA_SLACK;
    let most = lower_area.max(upper_area) * height * AREA_SLACK;
    let volume = volume(shape);
    volume.is_finite() && volume >= least && volume <= most
}

fn volume(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::VolumeProperties(shape, props.pin_mut(), false, false, true);
    props.Mass()
}

fn outline_area(wire: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    let mut face = ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(
        ffi::topo_ds::TopoDS::Wire(wire),
        true,
    );
    if !face.IsDone() {
        return 0.0;
    }
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::SurfaceProperties(
        face.pin_mut().Shape(),
        props.pin_mut(),
        false,
        true,
    );
    props.Mass()
}

fn fuse(base: Shape, band: Shape) -> Result<Shape> {
    let mut fused = ffi::b_rep_algo_api::BRepAlgoAPI_Fuse_new(&base, &band);
    fused
        .pin_mut()
        .SetGlue(ffi::bop_algo::BOPAlgo_GlueEnum::BOPAlgo_GlueShift);
    if !fused.IsDone() {
        bail!(
            "OCCT could not join two neighbouring bands of the loft: their shared layer is not a \
             single glued face"
        );
    }
    let shape = clone_shape(fused.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty loft");
    }
    Ok(shape)
}

fn validate_rim(rim: Option<LoftRim>) -> Result<()> {
    match rim {
        None => Ok(()),
        Some(LoftRim::Fillet { radius }) => {
            if !radius.is_finite() || radius <= 0.0 {
                bail!("a loft fillet rim needs a finite positive radius");
            }
            Ok(())
        }
        Some(LoftRim::Chamfer { width, height }) => {
            if !width.is_finite() || width <= 0.0 || !height.is_finite() || height <= 0.0 {
                bail!("a loft chamfer rim needs finite positive width and height");
            }
            Ok(())
        }
    }
}

fn apply_rim(shape: &ffi::topo_ds::TopoDS_Shape, z: f64, rim: LoftRim) -> Result<Shape> {
    let cap_edges = cap_edges_at(shape, z)?;
    let progress = ffi::message::Message_ProgressRange_new();
    let result = match rim {
        LoftRim::Fillet { radius } => {
            let mut maker = ffi::b_rep_fillet_api::BRepFilletAPI_MakeFillet_new(shape);
            for (edge, _) in &cap_edges {
                maker.pin_mut().add_edge(radius, edge);
            }
            maker.pin_mut().Build(&progress);
            if !maker.IsDone() {
                bail!("OCCT could not fillet the loft rim at z={z} with radius {radius}");
            }
            clone_shape(maker.pin_mut().Shape())
        }
        LoftRim::Chamfer { width, height } => {
            let mut maker = ffi::b_rep_fillet_api::BRepFilletAPI_MakeChamfer_new(shape);
            for (edge, face) in &cap_edges {
                maker
                    .pin_mut()
                    .add_edge_two_dist(width, height, edge, face);
            }
            maker.pin_mut().Build(&progress);
            if !maker.IsDone() {
                bail!(
                    "OCCT could not chamfer the loft rim at z={z} with width {width} and height {height}"
                );
            }
            clone_shape(maker.pin_mut().Shape())
        }
    };
    if result.IsNull() || face_count(&result) == 0 {
        bail!("OCCT produced an empty shape while blending the loft rim at z={z}");
    }
    Ok(result)
}

fn cap_edges_at(
    shape: &ffi::topo_ds::TopoDS_Shape,
    z: f64,
) -> Result<
    Vec<(
        cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>,
        cxx::UniquePtr<ffi::topo_ds::TopoDS_Face>,
    )>,
> {
    let mut result = Vec::new();
    let mut face_exp =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    while face_exp.More() {
        let face_shape = face_exp.Current();
        if let Some((min, max)) = bounding_box(face_shape) {
            if (min[2] - z).abs() <= CAP_TOLERANCE && (max[2] - z).abs() <= CAP_TOLERANCE {
                let face = ffi::topo_ds::TopoDS::Face(face_shape);
                let mut edge_exp = ffi::top_exp::TopExp_Explorer_new(
                    face_shape,
                    ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
                );
                while edge_exp.More() {
                    let edge = ffi::topo_ds::TopoDS_Edge_to_owned(ffi::topo_ds::TopoDS::Edge(
                        edge_exp.Current(),
                    ));
                    let face_owned = ffi::topo_ds::TopoDS_Face_to_owned(face);
                    result.push((edge, face_owned));
                    edge_exp.pin_mut().Next();
                }
            }
        }
        face_exp.pin_mut().Next();
    }
    if result.is_empty() {
        bail!("OCCT could not find cap edges at z={z} to apply the loft rim");
    }
    Ok(result)
}

fn profile_face_and_wire(
    profile: &Profile2D,
    profile_shape: Option<&ffi::topo_ds::TopoDS_Shape>,
) -> Result<(
    cxx::UniquePtr<ffi::topo_ds::TopoDS_Face>,
    cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>,
)> {
    match profile {
        Profile2D::Points(points) => {
            let pts = profile_points(points)?;
            let face_shape = super::sketch::polygon(&pts)?;
            let face =
                ffi::topo_ds::TopoDS_Face_to_owned(ffi::topo_ds::TopoDS::Face(&face_shape));
            let wire = profile_wire(&pts)?;
            Ok((face, wire))
        }
        Profile2D::Node(_) => {
            let shape = profile_shape
                .ok_or_else(|| anyhow!("missing evaluated 2D profile shape for loft"))?;
            let faces = faces_of(shape);
            if faces.len() > 1 {
                bail!("the OCCT backend cannot loft a profile with multiple disjoint faces");
            }
            if let Some(face) = faces.into_iter().next() {
                let face_shape = ffi::topo_ds::cast_face_to_shape(&face);
                if wires(face_shape).len() != 1 {
                    bail!("the OCCT backend cannot loft a 2D profile with holes");
                }
                let outer = ffi::b_rep_tools::outer_wire(&face);
                if outer.is_null() {
                    bail!("OCCT could not extract the outer wire of the loft profile");
                }
                return Ok((face, outer));
            }
            let mut found_wires = wires(shape);
            if found_wires.len() != 1 {
                bail!("a loft profile needs a single closed 2D face or wire");
            }
            let wire = found_wires.remove(0);
            let mut maker = ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(&wire, true);
            if !maker.IsDone() {
                bail!("a loft profile's wire could not form a planar face");
            }
            let face = ffi::topo_ds::TopoDS_Face_to_owned(ffi::topo_ds::TopoDS::Face(
                maker.pin_mut().Shape(),
            ));
            Ok((face, wire))
        }
    }
}

fn clone_wire(wire: &ffi::topo_ds::TopoDS_Wire) -> cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire> {
    ffi::topo_ds::TopoDS_Wire_to_owned(ffi::topo_ds::TopoDS::Wire(
        ffi::topo_ds::cast_wire_to_shape(wire),
    ))
}

fn faces_of(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Face>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    let mut found = Vec::new();
    while explorer.More() {
        found.push(ffi::topo_ds::TopoDS_Face_to_owned(
            ffi::topo_ds::TopoDS::Face(explorer.Current()),
        ));
        explorer.pin_mut().Next();
    }
    found
}

fn join_type(join: OffsetJoin) -> Result<ffi::geom_abs::GeomAbs_JoinType> {
    Ok(match join {
        OffsetJoin::Round => ffi::geom_abs::GeomAbs_JoinType::GeomAbs_Arc,
        OffsetJoin::Sharp => ffi::geom_abs::GeomAbs_JoinType::GeomAbs_Intersection,
        OffsetJoin::Chamfer => bail!(
            "the OCCT backend cannot loft a chamfered layer offset: BRepOffsetAPI_MakeOffset \
             offers only a sharp (mitered) and a round join, so a chamfered layer is refused \
             rather than approximated with one of them"
        ),
    })
}

fn profile_points(profile: &[[f64; 2]]) -> Result<Vec<[f64; 2]>> {
    if profile.len() < 3 {
        bail!(
            "a loft profile needs at least three points, got {}",
            profile.len()
        );
    }
    if profile
        .iter()
        .any(|p| !p[0].is_finite() || !p[1].is_finite())
    {
        bail!("a loft profile has a point that is not finite");
    }
    if signed_area(profile).abs() <= EPSILON {
        bail!("the loft profile encloses no area");
    }
    Ok(profile.to_vec())
}

fn layer_breaks(layers: &[LoftLayer]) -> Result<Vec<LoftLayer>> {
    if layers.len() < 2 {
        bail!(
            "a loft needs at least two layers to have a height, got {}",
            layers.len()
        );
    }
    if layers
        .iter()
        .any(|l| !l.delta.is_finite() || !l.z.is_finite())
    {
        bail!("a loft layer has a delta or a height that is not finite");
    }
    let mut out: Vec<LoftLayer> = Vec::with_capacity(layers.len());
    for layer in layers {
        match out.last() {
            Some(previous) if previous.z == layer.z && previous.delta == layer.delta => continue,
            Some(previous) if layer.z <= previous.z => bail!(
                "a loft's layers must rise: layer {} is at z {} and layer {} at z {}",
                out.len() - 1,
                previous.z,
                out.len(),
                layer.z
            ),
            _ => out.push(*layer),
        }
    }
    if out.len() < 2 {
        bail!("a loft's layers must have two distinct heights, and this one does not");
    }
    Ok(out)
}

fn profile_wire(profile: &[[f64; 2]]) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    for i in 0..profile.len() {
        let a = profile[i];
        let b = profile[(i + 1) % profile.len()];
        let pa = ffi::gp::new_point(a[0], a[1], 0.0);
        let pb = ffi::gp::new_point(b[0], b[1], 0.0);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&pa, &pb);
        if !edge.IsDone() {
            bail!("OCCT could not build a loft layer's edge from {a:?} to {b:?}");
        }
        wire.pin_mut().add_edge(edge.pin_mut().Edge());
    }
    if !wire.IsDone() {
        bail!("OCCT could not join a loft layer into one wire");
    }
    Ok(ffi::topo_ds::TopoDS_Wire_to_owned(wire.pin_mut().Wire()))
}

fn section(
    face: &ffi::topo_ds::TopoDS_Face,
    delta: f64,
    join: ffi::geom_abs::GeomAbs_JoinType,
) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut maker = ffi::b_rep_offset_api::BRepOffsetAPI_MakeOffset_face_new(face, join);
    maker.pin_mut().Perform(delta, 0.0);
    if !maker.IsDone() {
        bail!("OCCT could not offset the loft profile by {delta} to make a layer");
    }
    let outline = clone_shape(maker.pin_mut().Shape());
    if outline.IsNull() {
        bail!("OCCT left no outline after offsetting the loft profile by {delta}");
    }
    let mut found = wires(&outline);
    if found.len() != 1 {
        bail!(
            "offsetting the loft profile by {delta} left {} disjoint outlines, and the backend \
             cannot loft a layer that is not a single outline",
            found.len()
        );
    }
    Ok(found.remove(0))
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
