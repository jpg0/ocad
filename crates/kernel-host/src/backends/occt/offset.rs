use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{bounding_box, clone_shape, face_count, Shape};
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
    let sharp = matches!(join, OffsetJoin::Sharp);
    let join = match join {
        OffsetJoin::Sharp => ffi::geom_abs::GeomAbs_JoinType::GeomAbs_Intersection,
        OffsetJoin::Round => ffi::geom_abs::GeomAbs_JoinType::GeomAbs_Arc,
        OffsetJoin::Chamfer => bail!(
            "the OCCT backend cannot offset with a chamfer join: BRepOffsetAPI_MakeOffset offers \
             only a sharp (mitered) and a round join, so a chamfered offset is refused rather than \
             approximated with one of them"
        ),
    };
    if first_face(shape).is_none() && wires(shape).is_empty() {
        bail!("offset() needs a planar face or wire to offset");
    }
    if sharp && delta < 0.0 && wires(shape).len() > 1 {
        bail!(
            "OCCT crashes on a sharp (mitered) inward offset of a region with a hole, so the \
             Kernel refuses it rather than taking the process down; use the round join for an \
             inward offset of a region with a hole"
        );
    }
    let region = region(shape)?;
    if let Some(circle_face) = offset_single_circle(&region, delta)? {
        return Ok(circle_face);
    }
    let outline = offset_outline(&region, delta, join)?;
    assemble(wires(&outline))
}

fn offset_single_circle(shape: &ffi::topo_ds::TopoDS_Shape, delta: f64) -> Result<Option<Shape>> {
    let found_wires = wires(shape);
    if found_wires.len() != 1 {
        return Ok(None);
    }
    let wire = &found_wires[0];
    let mut explorer = ffi::top_exp::TopExp_Explorer_new(
        ffi::topo_ds::cast_wire_to_shape(wire),
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
    );
    if !explorer.More() {
        return Ok(None);
    }
    let edge = ffi::topo_ds::TopoDS_Edge_to_owned(ffi::topo_ds::TopoDS::Edge(explorer.Current()));
    explorer.pin_mut().Next();
    if explorer.More() {
        return Ok(None);
    }
    let curve = ffi::b_rep_adaptor::BRepAdaptor_Curve_new(&edge);
    if curve.GetType() != ffi::geom_abs::GeomAbs_CurveType::GeomAbs_Circle
        || curve.LastParameter() - curve.FirstParameter() < std::f64::consts::TAU - 1e-9
    {
        return Ok(None);
    }
    let Some((center, radius, normal)) = circle_geometry(&curve, edge_is_forward(&edge)) else {
        return Ok(None);
    };
    let new_radius = radius + delta;
    if !new_radius.is_finite() || new_radius <= 1e-9 {
        bail!("OCCT could not offset the 2D shape by {delta}");
    }
    let axis = ffi::gp::gp_Ax2_new(
        &ffi::gp::new_point(center[0], center[1], center[2]),
        &ffi::gp::gp_Dir_new(normal[0], normal[1], normal[2]),
    );
    let circle = ffi::gp::gp_Circ_new(&axis, new_radius);
    let mut made_edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_circle(&circle);
    if !made_edge.IsDone() {
        bail!("OCCT could not build an offset circle edge");
    }
    let mut made_wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    made_wire.pin_mut().add_edge(made_edge.pin_mut().Edge());
    if !made_wire.IsDone() {
        bail!("OCCT could not build an offset circle wire");
    }
    let mut made_face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(made_wire.pin_mut().Wire(), true);
    if !made_face.IsDone() {
        bail!("OCCT could not build an offset circle face");
    }
    Ok(Some(clone_shape(made_face.pin_mut().Shape())))
}

fn with_fresh_vertices(
    wire: cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>,
) -> cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire> {
    match rebuilt_wire(&wire) {
        Some(rebuilt) => rebuilt,
        None => wire,
    }
}

fn edge_is_forward(edge: &ffi::topo_ds::TopoDS_Edge) -> bool {
    matches!(
        ffi::topo_ds::cast_edge_to_shape(edge).Orientation(),
        ffi::top_abs::TopAbs_Orientation::TopAbs_FORWARD
    )
}

fn line_edge(
    edge: &ffi::topo_ds::TopoDS_Edge,
    forward: bool,
) -> Option<cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> {
    let start = ffi::top_exp::TopExp_FirstVertex(edge);
    let end = ffi::top_exp::TopExp_LastVertex(edge);
    let a = ffi::b_rep::BRep_Tool_Pnt(&start);
    let b = ffi::b_rep::BRep_Tool_Pnt(&end);
    let (from, to) = if forward { (a, b) } else { (b, a) };
    let mut made = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&from, &to);
    if !made.IsDone() {
        return None;
    }
    Some(ffi::topo_ds::TopoDS_Edge_to_owned(made.pin_mut().Edge()))
}

fn circle_geometry(
    curve: &ffi::b_rep_adaptor::BRepAdaptor_Curve,
    forward: bool,
) -> Option<([f64; 3], f64, [f64; 3])> {
    let first = curve.FirstParameter();
    let span = curve.LastParameter() - first;
    let at = |fraction: f64| {
        let point = ffi::b_rep_adaptor::BRepAdaptor_Curve_value(curve, first + span * fraction);
        [point.X(), point.Y(), point.Z()]
    };
    let start = at(0.0);
    let quarter = at(0.25);
    let middle = at(0.5);
    let center = [
        (start[0] + middle[0]) / 2.0,
        (start[1] + middle[1]) / 2.0,
        (start[2] + middle[2]) / 2.0,
    ];
    let radius = ((start[0] - middle[0]).powi(2)
        + (start[1] - middle[1]).powi(2)
        + (start[2] - middle[2]).powi(2))
    .sqrt()
        / 2.0;
    let spoke = [
        quarter[0] - center[0],
        quarter[1] - center[1],
        quarter[2] - center[2],
    ];
    let arm = [
        middle[0] - center[0],
        middle[1] - center[1],
        middle[2] - center[2],
    ];
    let mut normal = [
        spoke[1] * arm[2] - spoke[2] * arm[1],
        spoke[2] * arm[0] - spoke[0] * arm[2],
        spoke[0] * arm[1] - spoke[1] * arm[0],
    ];
    if !forward {
        normal = [-normal[0], -normal[1], -normal[2]];
    }
    let length = (normal[0].powi(2) + normal[1].powi(2) + normal[2].powi(2)).sqrt();
    if radius <= 0.0 || length <= 0.0 || !radius.is_finite() || !length.is_finite() {
        return None;
    }
    Some((
        center,
        radius,
        [normal[0] / length, normal[1] / length, normal[2] / length],
    ))
}

fn circle_edge(
    curve: &ffi::b_rep_adaptor::BRepAdaptor_Curve,
    forward: bool,
) -> Option<cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> {
    let (center, radius, normal) = circle_geometry(curve, forward)?;
    let axis = ffi::gp::gp_Ax2_new(
        &ffi::gp::new_point(center[0], center[1], center[2]),
        &ffi::gp::gp_Dir_new(normal[0], normal[1], normal[2]),
    );
    let circle = ffi::gp::gp_Circ_new(&axis, radius);
    let mut made = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_circle(&circle);
    if !made.IsDone() {
        return None;
    }
    Some(ffi::topo_ds::TopoDS_Edge_to_owned(made.pin_mut().Edge()))
}

fn rebuilt_wire(
    wire: &ffi::topo_ds::TopoDS_Wire,
) -> Option<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>> {
    let mut maker = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    let mut explorer = ffi::top_exp::TopExp_Explorer_new(
        ffi::topo_ds::cast_wire_to_shape(wire),
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
    );
    let mut edges = 0;
    while explorer.More() {
        let edge = ffi::topo_ds::TopoDS::Edge(explorer.Current());
        let curve = ffi::b_rep_adaptor::BRepAdaptor_Curve_new(edge);
        let forward = edge_is_forward(edge);
        let rebuilt = match curve.GetType() {
            ffi::geom_abs::GeomAbs_CurveType::GeomAbs_Line => line_edge(edge, forward),
            ffi::geom_abs::GeomAbs_CurveType::GeomAbs_Circle
                if curve.LastParameter() - curve.FirstParameter()
                    >= std::f64::consts::TAU - 1e-9 =>
            {
                circle_edge(&curve, forward)
            }
            _ => None,
        };
        let rebuilt = rebuilt?;
        maker.pin_mut().add_edge(&rebuilt);
        edges += 1;
        explorer.pin_mut().Next();
    }
    if edges == 0 || !maker.IsDone() {
        return None;
    }
    Some(ffi::topo_ds::TopoDS_Wire_to_owned(maker.pin_mut().Wire()))
}

fn region(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Shape> {
    let faces = face_count(shape);
    if faces <= 1 {
        return Ok(clone_shape(shape));
    }
    let rebuilt = region_boundary(shape).filter(|region| {
        let largest = largest_face_area(shape);
        shape_area(region) >= largest * (1.0 - 1e-9)
    });
    match rebuilt {
        Some(region) => Ok(region),
        None => bail!(
            "the OCCT backend cannot offset this shape: OCCT left it as a compound of {faces} \
             coplanar faces that it did not merge into one region, and the region's outline could \
             not be rebuilt from those faces' boundary edges"
        ),
    }
}

fn largest_face_area(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    let mut largest = 0.0f64;
    while explorer.More() {
        let face = ffi::topo_ds::TopoDS::Face(explorer.Current());
        largest = largest.max(shape_area(ffi::topo_ds::cast_face_to_shape(face)));
        explorer.pin_mut().Next();
    }
    largest
}

fn shape_area(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::SurfaceProperties(shape, props.pin_mut(), false, false);
    props.Mass()
}

fn region_boundary(shape: &ffi::topo_ds::TopoDS_Shape) -> Option<Shape> {
    let mut ancestors = ffi::top_tools::new_indexed_data_map_of_shape_list_of_shape();
    ffi::top_exp::TopExp::MapShapesAndAncestors(
        shape,
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE,
        ancestors.pin_mut(),
    );
    let mut boundary = ffi::top_tools::new_Handle_TopTools_HSequenceOfShape();
    for index in 1..=ancestors.Extent() {
        if ancestors.FindFromIndex(index).Size() == 1 {
            ffi::top_tools::TopTools_HSequenceOfShape_append(
                boundary.pin_mut(),
                ancestors.FindKey(index),
            );
        }
    }
    if ffi::top_tools::TopTools_HSequenceOfShape_length(&boundary) == 0 {
        return None;
    }
    let mut wires = ffi::top_tools::new_Handle_TopTools_HSequenceOfShape();
    ffi::shape_analysis::ShapeAnalysis_FreeBounds::ConnectEdgesToWires(
        boundary.pin_mut(),
        connection_tolerance(shape),
        false,
        wires.pin_mut(),
    );
    let count = ffi::top_tools::TopTools_HSequenceOfShape_length(&wires);
    if count == 0 {
        return None;
    }
    let mut outlines = Vec::with_capacity(count as usize);
    for index in 1..=count {
        outlines.push(ffi::topo_ds::TopoDS_Wire_to_owned(
            ffi::topo_ds::TopoDS::Wire(ffi::top_tools::TopTools_HSequenceOfShape_value(
                &wires, index,
            )),
        ));
    }
    assemble(outlines).ok()
}

fn connection_tolerance(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    match bounding_box(shape) {
        Some((min, max)) => {
            let span = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
            let diagonal = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2]).sqrt();
            (diagonal * 1e-8).max(1e-7)
        }
        None => 1e-7,
    }
}

fn offset_outline(
    shape: &ffi::topo_ds::TopoDS_Shape,
    delta: f64,
    join: ffi::geom_abs::GeomAbs_JoinType,
) -> Result<Shape> {
    if let Some(outline) = perform(shape, delta, join) {
        return Ok(outline);
    }
    match without_redundant_vertices(shape) {
        Some(simplified) => match perform(&simplified, delta, join) {
            Some(outline) => Ok(outline),
            None => bail!(
                "OCCT could not offset the 2D shape by {delta}, nor the same outline with its \
                 redundant collinear vertices removed"
            ),
        },
        None => bail!("OCCT could not offset the 2D shape by {delta}"),
    }
}

fn perform(
    shape: &ffi::topo_ds::TopoDS_Shape,
    delta: f64,
    join: ffi::geom_abs::GeomAbs_JoinType,
) -> Option<Shape> {
    let mut maker = match first_face(shape) {
        Some(face) => ffi::b_rep_offset_api::BRepOffsetAPI_MakeOffset_face_new(&face, join),
        None => {
            let wire = wires(shape).into_iter().next()?;
            ffi::b_rep_offset_api::BRepOffsetAPI_MakeOffset_wire_new(&wire, join)
        }
    };
    maker.pin_mut().Perform(delta, 0.0);
    if !maker.IsDone() {
        return None;
    }
    Some(clone_shape(maker.pin_mut().Shape()))
}

fn assemble(outlines: Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Wire>>) -> Result<Shape> {
    let mut outlines: Vec<_> = outlines.into_iter().map(with_fresh_vertices).collect();
    if outlines.is_empty() {
        bail!("OCCT left no outline to rebuild a face from");
    }
    let outer_index = (0..outlines.len())
        .reduce(|best, index| {
            if wire_diagonal(&outlines[index]) > wire_diagonal(&outlines[best]) {
                index
            } else {
                best
            }
        })
        .expect("a non-empty list of outlines has a largest one");
    let outer = outlines.remove(outer_index);
    let outer_box = bounding_box(ffi::topo_ds::cast_wire_to_shape(&outer));
    let slack = wire_diagonal(&outer) * 1e-9;
    for hole in &outlines {
        let inside = match (
            outer_box,
            bounding_box(ffi::topo_ds::cast_wire_to_shape(hole)),
        ) {
            (Some((outer_min, outer_max)), Some((min, max))) => (0..3).all(|axis| {
                min[axis] >= outer_min[axis] - slack && max[axis] <= outer_max[axis] + slack
            }),
            _ => false,
        };
        if !inside {
            bail!(
                "the OCCT backend does not implement offset() of a 2D shape that splits into \
                 several disjoint outlines yet"
            );
        }
    }
    let mut face = ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(&outer, true);
    if !face.IsDone() {
        bail!("OCCT could not rebuild a face from the offset outline");
    }
    for hole in &outlines {
        face.pin_mut().add_wire(hole);
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}

fn without_redundant_vertices(shape: &ffi::topo_ds::TopoDS_Shape) -> Option<Shape> {
    let face = first_face(shape)?;
    let wire = ffi::b_rep_tools::outer_wire(&face);
    if wire.is_null() {
        return None;
    }
    let points = straight_outline(&wire)?;
    let tolerance = redundant_tolerance(&points);
    let simplified = drop_redundant(&points, tolerance);
    if simplified.len() == points.len() || simplified.len() < 3 {
        return None;
    }
    build_face(&simplified)
}

fn straight_outline(wire: &ffi::topo_ds::TopoDS_Wire) -> Option<Vec<[f64; 3]>> {
    let mut explorer = ffi::top_exp::TopExp_Explorer_new(
        ffi::topo_ds::cast_wire_to_shape(wire),
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
    );
    let mut points = Vec::new();
    while explorer.More() {
        let edge = ffi::topo_ds::TopoDS::Edge(explorer.Current());
        let curve = ffi::b_rep_adaptor::BRepAdaptor_Curve_new(edge);
        if curve.GetType() != ffi::geom_abs::GeomAbs_CurveType::GeomAbs_Line {
            return None;
        }
        let vertex = ffi::top_exp::TopExp_FirstVertex(edge);
        let point = ffi::b_rep::BRep_Tool_Pnt(&vertex);
        points.push([point.X(), point.Y(), point.Z()]);
        explorer.pin_mut().Next();
    }
    if points.len() < 3 {
        return None;
    }
    Some(points)
}

fn redundant_tolerance(points: &[[f64; 3]]) -> f64 {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let span = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let diagonal = (span[0] * span[0] + span[1] * span[1] + span[2] * span[2]).sqrt();
    (diagonal * 1e-9).max(1e-12)
}

fn drop_redundant(points: &[[f64; 3]], tolerance: f64) -> Vec<[f64; 3]> {
    let mut kept = points.to_vec();
    let mut changed = true;
    while changed && kept.len() > 3 {
        changed = false;
        let count = kept.len();
        let mut next = Vec::with_capacity(count);
        for i in 0..count {
            let a = kept[(i + count - 1) % count];
            let b = kept[i];
            let c = kept[(i + 1) % count];
            if perpendicular_distance(b, a, c) <= tolerance {
                changed = true;
            } else {
                next.push(b);
            }
        }
        if next.len() < 3 {
            break;
        }
        kept = next;
    }
    kept
}

fn perpendicular_distance(point: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [point[0] - a[0], point[1] - a[1], point[2] - a[2]];
    let cross = [
        ab[1] * ap[2] - ab[2] * ap[1],
        ab[2] * ap[0] - ab[0] * ap[2],
        ab[0] * ap[1] - ab[1] * ap[0],
    ];
    let length = (ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]).sqrt();
    if length <= 0.0 {
        return f64::INFINITY;
    }
    (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / length
}

fn build_face(points: &[[f64; 3]]) -> Option<Shape> {
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        let start = ffi::gp::new_point(a[0], a[1], a[2]);
        let end = ffi::gp::new_point(b[0], b[1], b[2]);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_gp_Pnt_gp_Pnt(&start, &end);
        if !edge.IsDone() {
            return None;
        }
        wire.pin_mut().add_edge(edge.pin_mut().Edge());
    }
    if !wire.IsDone() {
        return None;
    }
    let mut face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(wire.pin_mut().Wire(), true);
    if !face.IsDone() {
        return None;
    }
    Some(clone_shape(face.pin_mut().Shape()))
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

fn wire_diagonal(wire: &ffi::topo_ds::TopoDS_Wire) -> f64 {
    match bounding_box(ffi::topo_ds::cast_wire_to_shape(wire)) {
        Some((min, max)) => {
            let span = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
            (span[0] * span[0] + span[1] * span[1] + span[2] * span[2]).sqrt()
        }
        None => 0.0,
    }
}
