use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use crate::geometry::{LoftLayer, OffsetJoin};

use super::{bounding_box, clone_shape, face_count, Shape};

const EPSILON: f64 = 1e-9;

const AREA_SLACK: f64 = 2.0;

pub(crate) fn loft(
    profile: &[[f64; 2]],
    layers: &[LoftLayer],
    join: OffsetJoin,
    caps: bool,
) -> Result<Shape> {
    if !caps {
        bail!(
            "a loft of an open profile has no bottom or top face to close it with, so it is not a \
             solid; the backend builds only capped lofts"
        );
    }
    let profile = profile_points(profile)?;
    let layers = layer_breaks(layers)?;
    let join = join_type(join)?;
    let face = super::sketch::polygon(&profile)?;
    let face = ffi::topo_ds::TopoDS::Face(&face);

    let mut sections = Vec::with_capacity(layers.len());
    for layer in &layers {
        let outline = if layer.delta == 0.0 {
            profile_wire(&profile)?
        } else {
            section(face, layer.delta, join)?
        };
        sections.push(super::translated(
            ffi::topo_ds::cast_wire_to_shape(&outline),
            [0.0, 0.0, layer.z],
        ));
    }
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
    let shape = solid.expect("a loft of at least two layers has at least one band");
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty loft");
    }
    Ok(shape)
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
