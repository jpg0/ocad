use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use crate::geometry::{Profile2D, SpineCurve, SweepCap, SweepSpine};

use super::{apply_transform, axis1, axis2, clone_shape, translated, Shape};

const EPSILON: f64 = 1e-9;

const CAP_STEPS: u32 = 4;

struct SpineData {
    wire: cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>,
    start_point: [f64; 3],
    start_tangent: [f64; 3],
    end_point: [f64; 3],
    end_tangent: [f64; 3],
    is_discrete: bool,
    is_closed: bool,
}

struct ProfileFaceWires {
    outer: cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>,
    holes: Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>>,
}

pub(crate) fn sweep(
    profile: &Profile2D,
    profile_shape: Option<&ffi::topo_ds::TopoDS_Shape>,
    spine: &SweepSpine,
    closed: bool,
    caps: SweepCap,
) -> Result<Shape> {
    if closed && caps != SweepCap::None {
        bail!("a closed sweep has no ends to cap, so it cannot take caps");
    }
    if let SweepCap::Rounded(height) = caps {
        if !height.is_finite() || height <= 0.0 {
            bail!("a rounded sweep cap needs a positive, finite height, got {height}");
        }
    }

    let spine_data = build_spine(spine, closed)?;
    let start_frame = frame_from_tangent(spine_data.start_tangent)?;
    let end_frame = frame_from_tangent(spine_data.end_tangent)?;

    let (faces, points_profile) = match profile {
        Profile2D::Points(pts) => {
            let valid = profile_points(pts)?;
            if let SweepCap::Rounded(height) = caps {
                let _ = inset_profile(&valid, height)?;
            }
            let wire = profile_wire_2d(&valid)?;
            (
                vec![ProfileFaceWires {
                    outer: wire,
                    holes: Vec::new(),
                }],
                Some(valid),
            )
        }
        Profile2D::Node(_) => {
            let shape = profile_shape
                .ok_or_else(|| anyhow!("missing evaluated 2D profile shape for sweep"))?;
            (extract_profile_wires(shape)?, None)
        }
    };

    let solid = caps != SweepCap::None && !spine_data.is_closed;
    let mut swept_parts = Vec::with_capacity(faces.len());

    for face_wires in &faces {
        let placed_outer = place_wire(
            &face_wires.outer,
            spine_data.start_point,
            start_frame,
            spine_data.start_tangent,
        )?;
        let mut part = sweep_wire(&placed_outer, &spine_data, solid)?;
        for hole in &face_wires.holes {
            let placed_hole = place_wire(
                hole,
                spine_data.start_point,
                start_frame,
                spine_data.start_tangent,
            )?;
            let hole_solid = sweep_wire(&placed_hole, &spine_data, solid)?;
            part = cut(&part, &hole_solid)?;
        }
        swept_parts.push(part);
    }

    let mut parts_iter = swept_parts.into_iter();
    let first = parts_iter
        .next()
        .ok_or_else(|| anyhow!("sweep produced no geometry"))?;
    let tube = parts_iter.try_fold(first, |acc, part| fuse(&acc, &part))?;

    let SweepCap::Rounded(height) = caps else {
        return Ok(tube);
    };

    if let Some(pts) = points_profile {
        let start = smooth_cap_solid(
            &pts,
            spine_data.start_point,
            start_frame,
            scale(spine_data.start_tangent, -1.0),
            height,
        )?;
        let end = smooth_cap_solid(
            &pts,
            spine_data.end_point,
            end_frame,
            spine_data.end_tangent,
            height,
        )?;
        fuse(&fuse(&tube, &start)?, &end)
    } else {
        let shape = profile_shape
            .ok_or_else(|| anyhow!("missing evaluated 2D profile shape for rounded cap"))?;
        apply_fillet_caps(tube, shape, &spine_data, start_frame, end_frame, height)
    }
}

fn build_spine(spine: &SweepSpine, closed: bool) -> Result<SpineData> {
    match spine {
        SweepSpine::Points(pts) => {
            let valid = spine_points(pts, closed)?;
            if valid.len() >= 3 {
                build_bspline_spine(pts, closed)
            } else {
                build_polyline_spine(pts, closed)
            }
        }
        SweepSpine::Curve(curve) => match curve {
            SpineCurve::Polyline { points } => build_polyline_spine(points, closed),
            SpineCurve::BSpline { points } => build_bspline_spine(points, closed),
            SpineCurve::Arc { start, mid, end } => build_arc_spine(*start, *mid, *end, closed),
            SpineCurve::Circle {
                center,
                normal,
                radius,
            } => build_circle_spine(*center, *normal, *radius),
        },
    }
}

fn build_polyline_spine(pts: &[[f64; 3]], closed: bool) -> Result<SpineData> {
    let pts = spine_points(pts, closed)?;
    let wire = polyline_wire(&pts, closed, "spine")?;
    let start_point = pts[0];
    let start_tangent = unit(sub(pts[1], pts[0]))
        .ok_or_else(|| anyhow!("the sweep spine has a point where the tangent vanishes"))?;
    let last = pts.len() - 1;
    let end_point = if closed { pts[0] } else { pts[last] };
    let end_tangent = if closed {
        start_tangent
    } else {
        unit(sub(pts[last], pts[last - 1]))
            .ok_or_else(|| anyhow!("the sweep spine has a point where the tangent vanishes"))?
    };
    Ok(SpineData {
        wire,
        start_point,
        start_tangent,
        end_point,
        end_tangent,
        is_discrete: pts.len() > 2,
        is_closed: closed,
    })
}

fn build_bspline_spine(pts: &[[f64; 3]], closed: bool) -> Result<SpineData> {
    let pts = spine_points(pts, closed)?;
    let n = pts.len() as i32;
    let mut array = ffi::t_col_gp::TColgp_HArray1OfPnt_new(1, n);
    for (idx, p) in pts.iter().enumerate() {
        let pnt = ffi::gp::new_point(p[0], p[1], p[2]);
        array.pin_mut().SetValue(idx as i32 + 1, &pnt);
    }
    let harray = ffi::t_col_gp::new_HandleTColgpHArray1OfPnt_from_TColgpHArray1OfPnt(array);
    let mut interp = ffi::geom_api::GeomAPI_Interpolate_new(&harray, closed, 1e-6);
    interp.pin_mut().Perform();
    if !interp.IsDone() {
        bail!("OCCT could not interpolate a B-spline through the sweep spine points");
    }
    let bspline = ffi::geom_api::GeomAPI_Interpolate_Curve(&interp);
    let curve = ffi::geom::new_HandleGeomCurve_from_HandleGeom_BSplineCurve(&bspline);
    if curve.IsNull() {
        bail!("OCCT produced a null B-spline spine curve");
    }
    curve_to_spine_data(&curve, closed)
}

fn build_arc_spine(
    start: [f64; 3],
    mid: [f64; 3],
    end: [f64; 3],
    closed: bool,
) -> Result<SpineData> {
    if closed {
        bail!("an arc sweep spine cannot be closed");
    }
    for p in [start, mid, end] {
        if p.iter().any(|c| !c.is_finite()) {
            bail!("a sweep spine has a point that is not finite");
        }
    }
    if distance(start, mid) <= EPSILON
        || distance(mid, end) <= EPSILON
        || distance(start, end) <= EPSILON
    {
        bail!("an arc sweep spine needs three distinct points");
    }
    let p1 = ffi::gp::new_point(start[0], start[1], start[2]);
    let p2 = ffi::gp::new_point(mid[0], mid[1], mid[2]);
    let p3 = ffi::gp::new_point(end[0], end[1], end[2]);
    let arc = ffi::gc::GC_MakeArcOfCircle_point_point_point(&p1, &p2, &p3);
    let trimmed = ffi::gc::GC_MakeArcOfCircle_Value(&arc);
    if trimmed.IsNull() {
        bail!("OCCT could not build a circular arc through the sweep spine points");
    }
    let curve = ffi::geom::new_HandleGeomCurve_from_HandleGeom_TrimmedCurve(&trimmed);
    curve_to_spine_data(&curve, false)
}

fn build_circle_spine(center: [f64; 3], normal: [f64; 3], radius: f64) -> Result<SpineData> {
    if center.iter().any(|c| !c.is_finite()) || normal.iter().any(|c| !c.is_finite()) {
        bail!("a circular sweep spine has non-finite coordinates");
    }
    if !radius.is_finite() || radius <= 0.0 {
        bail!("a circular sweep spine needs a positive, finite radius");
    }
    let n = unit(normal)
        .ok_or_else(|| anyhow!("a circular sweep spine needs a non-zero normal vector"))?;
    let axis = axis2(center, n);
    let circ = ffi::gp::gp_Circ_new(&axis, radius);
    let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_circle(&circ);
    if !edge.IsDone() {
        bail!("OCCT could not build a circular sweep spine edge");
    }
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    wire.pin_mut().add_edge(edge.pin_mut().Edge());
    if !wire.IsDone() {
        bail!("OCCT could not build a circular sweep spine wire");
    }
    let wire_owned = ffi::topo_ds::TopoDS_Wire_to_owned(wire.pin_mut().Wire());
    let start_point = first_vertex(ffi::topo_ds::cast_wire_to_shape(&wire_owned))
        .ok_or_else(|| anyhow!("OCCT circular sweep spine has no start vertex"))?;
    let radial = unit(sub(start_point, center))
        .ok_or_else(|| anyhow!("circular sweep spine start point coincides with center"))?;
    let start_tangent = unit(cross(n, radial))
        .ok_or_else(|| anyhow!("circular sweep spine tangent vanished"))?;
    Ok(SpineData {
        wire: wire_owned,
        start_point,
        start_tangent,
        end_point: start_point,
        end_tangent: start_tangent,
        is_discrete: false,
        is_closed: true,
    })
}

fn curve_to_spine_data(
    curve: &ffi::geom::Handle_Geom_Curve,
    is_closed: bool,
) -> Result<SpineData> {
    let u0 = ffi::geom::HandleGeomCurve_FirstParameter(curve);
    let u1 = ffi::geom::HandleGeomCurve_LastParameter(curve);

    let mut p0 = ffi::gp::new_point(0.0, 0.0, 0.0);
    let mut v0 = ffi::gp::new_vec(0.0, 0.0, 0.0);
    ffi::geom::HandleGeomCurve_D1(curve, u0, p0.pin_mut(), v0.pin_mut());

    let mut p1 = ffi::gp::new_point(0.0, 0.0, 0.0);
    let mut v1 = ffi::gp::new_vec(0.0, 0.0, 0.0);
    ffi::geom::HandleGeomCurve_D1(curve, u1, p1.pin_mut(), v1.pin_mut());

    let start_point = [p0.X(), p0.Y(), p0.Z()];
    let end_point = [p1.X(), p1.Y(), p1.Z()];
    let start_tangent = unit([v0.X(), v0.Y(), v0.Z()])
        .ok_or_else(|| anyhow!("the sweep spine has a vanishing start tangent"))?;
    let end_tangent = unit([v1.X(), v1.Y(), v1.Z()])
        .ok_or_else(|| anyhow!("the sweep spine has a vanishing end tangent"))?;

    let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_HandleGeomCurve(curve);
    if !edge.IsDone() {
        bail!("OCCT could not build an edge from the sweep spine curve");
    }
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    wire.pin_mut().add_edge(edge.pin_mut().Edge());
    if !wire.IsDone() {
        bail!("OCCT could not build a wire from the sweep spine curve");
    }

    Ok(SpineData {
        wire: ffi::topo_ds::TopoDS_Wire_to_owned(wire.pin_mut().Wire()),
        start_point,
        start_tangent,
        end_point,
        end_tangent,
        is_discrete: false,
        is_closed,
    })
}

fn sweep_wire(
    profile_wire: &ffi::topo_ds::TopoDS_Wire,
    spine: &SpineData,
    solid: bool,
) -> Result<Shape> {
    let mut pipe = ffi::b_rep_offset_api::BRepOffsetAPI_MakePipeShell_new(&spine.wire);
    if spine.is_discrete {
        pipe.pin_mut().SetDiscreteMode();
        pipe.pin_mut().SetTransitionMode(
            ffi::b_rep_builder_api::BRepBuilderAPI_TransitionMode::BRepBuilderAPI_RightCorner,
        );
    } else {
        pipe.pin_mut().SetMode(false);
        pipe.pin_mut().SetForceApproxC1(true);
    }
    let profile_shape = ffi::topo_ds::cast_wire_to_shape(profile_wire);
    pipe.pin_mut().Add(profile_shape, false, false);
    if !pipe.IsReady() {
        bail!("OCCT could not prepare the sweep pipe shell");
    }
    let progress = ffi::message::Message_ProgressRange_new();
    pipe.pin_mut().Build(&progress);
    if !pipe.IsDone() {
        bail!("OCCT could not sweep the profile along the spine");
    }
    if solid && !pipe.pin_mut().MakeSolid() {
        bail!("OCCT could not close the sweep into a solid");
    }
    let shape = clone_shape(pipe.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty sweep");
    }
    Ok(shape)
}

fn smooth_cap_solid(
    profile: &[[f64; 2]],
    origin: [f64; 3],
    frame: ([f64; 3], [f64; 3]),
    along: [f64; 3],
    height: f64,
) -> Result<Shape> {
    if !height.is_finite() || height <= 0.0 {
        bail!("a rounded sweep cap needs a positive, finite height, got {height}");
    }
    let mut loft = ffi::b_rep_offset_api::BRepOffsetAPI_ThruSections_new_ruled(true, false, 1e-6);
    loft.pin_mut().SetSmoothing(true);
    loft.pin_mut()
        .SetContinuity(ffi::geom_abs::GeomAbs_Shape::GeomAbs_C2);

    let base_wire = polyline_wire(&place(profile, origin, frame), true, "profile")?;
    loft.pin_mut().AddWire(&base_wire);

    for i in 1..=CAP_STEPS {
        let angle = std::f64::consts::FRAC_PI_2 * (i as f64) / (CAP_STEPS as f64);
        let rise = height * angle.sin();
        let inset = height - height * angle.cos();
        let eroded = inset_profile(profile, inset)?;
        let placed = place(&eroded, add(origin, scale(along, rise)), frame);
        let wire = polyline_wire(&placed, true, "profile")?;
        loft.pin_mut().AddWire(&wire);
    }

    let progress = ffi::message::Message_ProgressRange_new();
    loft.pin_mut().Build(&progress);
    if !loft.IsDone() {
        bail!("OCCT could not build a smooth rounded sweep cap");
    }
    let shape = clone_shape(loft.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty rounded sweep cap");
    }
    Ok(shape)
}

fn build_fillet_cap(
    profile_shape: &ffi::topo_ds::TopoDS_Shape,
    dz: f64,
    radius: f64,
) -> Result<Shape> {
    let prism = extrude_shape(profile_shape, [0.0, 0.0, dz])?;
    let cap_edges = edges_near_plane(&prism, [0.0, 0.0, dz], [0.0, 0.0, 1.0]);
    if cap_edges.is_empty() {
        bail!("OCCT found no cap edges to fillet for the rounded sweep cap");
    }
    let mut fillet = ffi::b_rep_fillet_api::BRepFilletAPI_MakeFillet_new(&prism);
    for edge in &cap_edges {
        fillet.pin_mut().add_edge(radius, edge);
    }
    let progress = ffi::message::Message_ProgressRange_new();
    fillet.pin_mut().Build(&progress);
    if !fillet.IsDone() {
        bail!("OCCT could not fillet the rounded sweep cap at radius {radius}");
    }
    let filleted = clone_shape(fillet.pin_mut().Shape());
    if filleted.IsNull() || face_count(&filleted) == 0 {
        bail!("OCCT produced an empty filleted sweep cap");
    }
    Ok(filleted)
}

fn apply_fillet_caps(
    tube: Shape,
    profile_shape: &ffi::topo_ds::TopoDS_Shape,
    spine: &SpineData,
    start_frame: ([f64; 3], [f64; 3]),
    end_frame: ([f64; 3], [f64; 3]),
    height: f64,
) -> Result<Shape> {
    let fillet_radius = height * (1.0 - 1e-4);
    let start_cap = build_fillet_cap(profile_shape, -height, fillet_radius)?;
    let end_cap = build_fillet_cap(profile_shape, height, fillet_radius)?;

    let start_placed = place_shape(
        &start_cap,
        spine.start_point,
        start_frame,
        spine.start_tangent,
    );
    let end_placed = place_shape(&end_cap, spine.end_point, end_frame, spine.end_tangent);

    fuse(&fuse(&tube, &start_placed)?, &end_placed)
}

fn extrude_shape(shape: &ffi::topo_ds::TopoDS_Shape, dir: [f64; 3]) -> Result<Shape> {
    let vec = ffi::gp::new_vec(dir[0], dir[1], dir[2]);
    let mut prism = ffi::b_rep_prim_api::BRepPrimAPI_MakePrism_new(shape, &vec, true, true);
    if !prism.IsDone() {
        bail!("OCCT could not extrude rounded sweep cap");
    }
    Ok(clone_shape(prism.pin_mut().Shape()))
}

fn edges_near_plane(
    shape: &ffi::topo_ds::TopoDS_Shape,
    plane_origin: [f64; 3],
    plane_normal: [f64; 3],
) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE);
    let mut out = Vec::new();
    while explorer.More() {
        let edge = ffi::topo_ds::TopoDS::Edge(explorer.Current());
        let edge_shape = ffi::topo_ds::cast_edge_to_shape(edge);
        let mut v_exp = ffi::top_exp::TopExp_Explorer_new(
            edge_shape,
            ffi::top_abs::TopAbs_ShapeEnum::TopAbs_VERTEX,
        );
        let mut all_on_plane = true;
        let mut has_vertex = false;
        while v_exp.More() {
            has_vertex = true;
            let vertex = ffi::topo_ds::TopoDS::Vertex(v_exp.Current());
            let pnt = ffi::b_rep::BRep_Tool_Pnt(vertex);
            let d = dot(
                sub([pnt.X(), pnt.Y(), pnt.Z()], plane_origin),
                plane_normal,
            );
            if d.abs() > 1e-4 {
                all_on_plane = false;
                break;
            }
            v_exp.pin_mut().Next();
        }
        if has_vertex && all_on_plane {
            out.push(ffi::topo_ds::TopoDS_Edge_to_owned(edge));
        }
        explorer.pin_mut().Next();
    }
    out
}

fn frame_from_tangent(tangent: [f64; 3]) -> Result<([f64; 3], [f64; 3])> {
    let up = if tangent[2].abs() > std::f64::consts::FRAC_1_SQRT_2 {
        [0.0, -1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let r = unit(sub(up, scale(tangent, dot(up, tangent))))
        .ok_or_else(|| anyhow!("the sweep spine's tangent is parallel to the sweep normal"))?;
    Ok((cross(r, tangent), r))
}

fn rotation_trsf(x_axis: [f64; 3], y_axis: [f64; 3], z_axis: [f64; 3]) -> Option<([f64; 3], f64)> {
    let trace = x_axis[0] + y_axis[1] + z_axis[2];
    let cos_theta = ((trace - 1.0) * 0.5).clamp(-1.0, 1.0);
    let theta = cos_theta.acos();
    if theta <= 1e-12 {
        return None;
    }
    let axis = if (std::f64::consts::PI - theta).abs() > 1e-6 {
        let raw = [
            y_axis[2] - z_axis[1],
            z_axis[0] - x_axis[2],
            x_axis[1] - y_axis[0],
        ];
        unit(raw)?
    } else {
        let cols = [
            [x_axis[0] + 1.0, x_axis[1], x_axis[2]],
            [y_axis[0], y_axis[1] + 1.0, y_axis[2]],
            [z_axis[0], z_axis[1], z_axis[2] + 1.0],
        ];
        let best = cols
            .into_iter()
            .max_by(|a, b| norm(*a).total_cmp(&norm(*b)))?;
        unit(best)?
    };
    Some((axis, theta))
}

fn place_shape(
    shape: &ffi::topo_ds::TopoDS_Shape,
    origin: [f64; 3],
    frame: ([f64; 3], [f64; 3]),
    tangent: [f64; 3],
) -> Shape {
    let rotated = if let Some((axis, angle)) = rotation_trsf(frame.0, frame.1, tangent) {
        let mut trsf = ffi::gp::new_transform();
        let ax = axis1([0.0, 0.0, 0.0], axis);
        trsf.pin_mut().SetRotation(&ax, angle);
        apply_transform(shape, &trsf)
    } else {
        clone_shape(shape)
    };
    translated(&rotated, origin)
}

fn place_wire(
    wire: &ffi::topo_ds::TopoDS_Wire,
    origin: [f64; 3],
    frame: ([f64; 3], [f64; 3]),
    tangent: [f64; 3],
) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let shape = ffi::topo_ds::cast_wire_to_shape(wire);
    let placed = place_shape(shape, origin, frame, tangent);
    let explorer =
        ffi::top_exp::TopExp_Explorer_new(&placed, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE);
    if !explorer.More() {
        bail!("OCCT lost the profile wire while placing it on the sweep spine");
    }
    Ok(ffi::topo_ds::TopoDS_Wire_to_owned(
        ffi::topo_ds::TopoDS::Wire(explorer.Current()),
    ))
}

fn extract_profile_wires(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Vec<ProfileFaceWires>> {
    let mut out = Vec::new();
    let mut face_exp =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    while face_exp.More() {
        let face = ffi::topo_ds::TopoDS::Face(face_exp.Current());
        let outer = ffi::b_rep_tools::outer_wire(face);
        if outer.is_null() {
            bail!("sweep profile face has no outer wire");
        }
        let holes = face_holes(face, &outer);
        out.push(ProfileFaceWires { outer, holes });
        face_exp.pin_mut().Next();
    }
    if !out.is_empty() {
        return Ok(out);
    }
    let mut wire_exp =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE);
    while wire_exp.More() {
        let wire = ffi::topo_ds::TopoDS::Wire(wire_exp.Current());
        out.push(ProfileFaceWires {
            outer: ffi::topo_ds::TopoDS_Wire_to_owned(wire),
            holes: Vec::new(),
        });
        wire_exp.pin_mut().Next();
    }
    if out.is_empty() {
        bail!("the sweep profile produced no 2D faces or wires");
    }
    Ok(out)
}

fn face_holes(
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
            (Some(a), Some(b)) => distance(a, b) <= EPSILON,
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

fn profile_wire_2d(profile: &[[f64; 2]]) -> Result<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let pts3: Vec<[f64; 3]> = profile.iter().map(|p| [p[0], p[1], 0.0]).collect();
    polyline_wire(&pts3, true, "profile")
}

fn fuse(base: &Shape, addition: &Shape) -> Result<Shape> {
    let mut fused = ffi::b_rep_algo_api::BRepAlgoAPI_Fuse_new(base, addition);
    if !fused.IsDone() {
        bail!("OCCT could not fuse a rounded sweep cap onto the sweep");
    }
    let shape = clone_shape(fused.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT produced an empty sweep");
    }
    Ok(shape)
}

fn cut(base: &Shape, tool: &Shape) -> Result<Shape> {
    let mut cut_op = ffi::b_rep_algo_api::BRepAlgoAPI_Cut_new(base, tool);
    if !cut_op.IsDone() {
        bail!("OCCT could not cut a hole out of the sweep");
    }
    let shape = clone_shape(cut_op.pin_mut().Shape());
    if shape.IsNull() || face_count(&shape) == 0 {
        bail!("OCCT cut the sweep away to nothing");
    }
    Ok(shape)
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
