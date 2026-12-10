use anyhow::{bail, Result};
use opencascade_sys as ffi;
use std::collections::{HashMap, HashSet};

use super::{clone_shape, face_count, open_edges, sample_points, sketch, Shape};

const PLANAR_TOLERANCE: f64 = 1e-6;
const DUPLICATE_TOLERANCE: f64 = 1e-9;
const HULL_TOLERANCE: f64 = 1e-9;

pub(crate) fn hull(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Shape> {
    let points = sample_points(shape)?;
    if points.is_empty() {
        bail!("hull() needs a shape with points to hull");
    }
    if points
        .iter()
        .all(|point| point[2].abs() <= PLANAR_TOLERANCE)
    {
        planar_hull(&points)
    } else {
        solid_hull(&points)
    }
}

fn planar_hull(points: &[[f64; 3]]) -> Result<Shape> {
    let mut planar: Vec<[f64; 2]> = points.iter().map(|point| [point[0], point[1]]).collect();
    planar.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    planar.dedup_by(|a, b| {
        (a[0] - b[0]).abs() <= DUPLICATE_TOLERANCE && (a[1] - b[1]).abs() <= DUPLICATE_TOLERANCE
    });
    let outline = convex_hull_2d(&planar);
    if outline.len() < 3 {
        bail!("hull() of a planar shape needs non-collinear points");
    }
    sketch::polygon(&outline)
}

fn convex_hull_2d(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut lower: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &point in points {
        while lower.len() >= 2
            && cross_2d(lower[lower.len() - 2], lower[lower.len() - 1], point) <= 0.0
        {
            lower.pop();
        }
        lower.push(point);
    }
    let mut upper: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &point in points.iter().rev() {
        while upper.len() >= 2
            && cross_2d(upper[upper.len() - 2], upper[upper.len() - 1], point) <= 0.0
        {
            upper.pop();
        }
        upper.push(point);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn cross_2d(origin: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - origin[0]) * (b[1] - origin[1]) - (a[1] - origin[1]) * (b[0] - origin[0])
}

fn solid_hull(points: &[[f64; 3]]) -> Result<Shape> {
    let cloud = deduplicate(points);
    let triangles = convex_hull_3d(&cloud)?;
    build_solid(&cloud, &triangles)
}

fn deduplicate(points: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| {
        a[0].total_cmp(&b[0])
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
    });
    let mut cloud: Vec<[f64; 3]> = Vec::with_capacity(sorted.len());
    for point in sorted {
        let duplicate = cloud.last().is_some_and(|last| {
            (point[0] - last[0]).abs() <= DUPLICATE_TOLERANCE
                && (point[1] - last[1]).abs() <= DUPLICATE_TOLERANCE
                && (point[2] - last[2]).abs() <= DUPLICATE_TOLERANCE
        });
        if !duplicate {
            cloud.push(point);
        }
    }
    cloud
}

fn convex_hull_3d(points: &[[f64; 3]]) -> Result<Vec<[usize; 3]>> {
    if points.len() < 4 {
        bail!("hull() of a 3D shape needs at least four points");
    }
    let scale = extent(points).max(1.0);
    let length = HULL_TOLERANCE * scale;
    let area = length * scale;
    let volume = area * scale;

    let first = lowest(points);
    let second = farthest_point(points, first, length)?;
    let third = farthest_from_line(points, first, second, area)?;
    let fourth = farthest_from_plane(points, first, second, third, volume)?;

    let mut faces = initial_faces(points, first, second, third, fourth);
    let simplex = [first, second, third, fourth];
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|a, b| d2(points[*b], points[first]).total_cmp(&d2(points[*a], points[first])));

    for &index in &order {
        if simplex.contains(&index) {
            continue;
        }
        faces = add_point(points, &faces, index, length);
    }
    Ok(faces)
}

fn extent(points: &[[f64; 3]]) -> f64 {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    let d = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn lowest(points: &[[f64; 3]]) -> usize {
    let mut best = 0;
    for (index, point) in points.iter().enumerate() {
        if point[0].total_cmp(&points[best][0]).is_lt()
            || (point[0] == points[best][0] && point[1].total_cmp(&points[best][1]).is_lt())
            || (point[0] == points[best][0]
                && point[1] == points[best][1]
                && point[2].total_cmp(&points[best][2]).is_lt())
        {
            best = index;
        }
    }
    best
}

fn farthest_point(points: &[[f64; 3]], from: usize, tolerance: f64) -> Result<usize> {
    let mut best = from;
    let mut best_distance = 0.0;
    for (index, point) in points.iter().enumerate() {
        let distance = d2(*point, points[from]);
        if distance > best_distance {
            best_distance = distance;
            best = index;
        }
    }
    if best_distance.sqrt() <= tolerance {
        bail!("hull() needs points that are not all coincident");
    }
    Ok(best)
}

fn farthest_from_line(points: &[[f64; 3]], a: usize, b: usize, tolerance: f64) -> Result<usize> {
    let mut best = a;
    let mut best_area = 0.0;
    for (index, point) in points.iter().enumerate() {
        let normal = cross3(sub(points[b], points[a]), sub(*point, points[a]));
        let magnitude = norm(normal);
        if magnitude > best_area {
            best_area = magnitude;
            best = index;
        }
    }
    if best_area <= tolerance {
        bail!("hull() needs points that are not all collinear");
    }
    Ok(best)
}

fn farthest_from_plane(
    points: &[[f64; 3]],
    a: usize,
    b: usize,
    c: usize,
    tolerance: f64,
) -> Result<usize> {
    let normal = cross3(sub(points[b], points[a]), sub(points[c], points[a]));
    let mut best = a;
    let mut best_volume = 0.0;
    for (index, point) in points.iter().enumerate() {
        let volume = dot(normal, sub(*point, points[a])).abs();
        if volume > best_volume {
            best_volume = volume;
            best = index;
        }
    }
    if best_volume <= tolerance {
        bail!("hull() of a planar shape not lying in the z=0 plane is not implemented");
    }
    Ok(best)
}

fn initial_faces(points: &[[f64; 3]], a: usize, b: usize, c: usize, d: usize) -> Vec<[usize; 3]> {
    let indices = [a, b, c, d];
    let centroid = indices.iter().fold([0.0; 3], |sum, &i| add(sum, points[i]));
    let centroid = scale_point(centroid, 1.0 / 4.0);
    let mut faces = vec![[a, b, c], [a, b, d], [a, c, d], [b, c, d]];
    for face in &mut faces {
        let normal = triangle_normal(points[face[0]], points[face[1]], points[face[2]]);
        if dot(normal, sub(centroid, points[face[0]])) > 0.0 {
            face.swap(1, 2);
        }
    }
    faces
}

fn add_point(
    points: &[[f64; 3]],
    faces: &[[usize; 3]],
    index: usize,
    tolerance: f64,
) -> Vec<[usize; 3]> {
    let point = points[index];
    let mut visible: Vec<usize> = Vec::new();
    for (face_index, face) in faces.iter().enumerate() {
        let normal = triangle_normal(points[face[0]], points[face[1]], points[face[2]]);
        let magnitude = norm(normal);
        if magnitude == 0.0 {
            continue;
        }
        let distance = dot(normal, sub(point, points[face[0]])) / magnitude;
        if distance > tolerance {
            visible.push(face_index);
        }
    }
    if visible.is_empty() {
        return faces.to_vec();
    }
    let visible: HashSet<usize> = visible.into_iter().collect();
    let mut directed: HashMap<(usize, usize), ()> = HashMap::new();
    for &face_index in &visible {
        for (from, to) in triangle_edges(faces[face_index]) {
            directed.insert((from, to), ());
        }
    }
    let horizon: Vec<(usize, usize)> = directed
        .keys()
        .filter(|(from, to)| !directed.contains_key(&(*to, *from)))
        .copied()
        .collect();
    let mut result: Vec<[usize; 3]> = faces
        .iter()
        .enumerate()
        .filter(|(face_index, _)| !visible.contains(face_index))
        .map(|(_, face)| *face)
        .collect();
    for (from, to) in horizon {
        if triangle_area(points[from], points[to], point) > tolerance * tolerance {
            result.push([from, to, index]);
        }
    }
    result
}

fn build_solid(points: &[[f64; 3]], triangles: &[[usize; 3]]) -> Result<Shape> {
    let builder = ffi::b_rep::BRep_Builder_new();
    let topods = ffi::b_rep::BRep_Builder_upcast_to_topods_builder(&builder);
    let mut shell = ffi::topo_ds::TopoDS_Shell_new();
    topods.MakeShell(shell.pin_mut());
    let mut shell_shape = ffi::topo_ds::TopoDS_Shell_as_shape(shell);
    let mut edges: HashMap<(usize, usize), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> =
        HashMap::new();
    let mut vertices: HashMap<usize, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>> = HashMap::new();
    for triangle in triangles {
        let face = triangle_face(points, *triangle, &mut edges, &mut vertices)?;
        topods.Add(shell_shape.pin_mut(), &face);
    }
    let mut solid = ffi::b_rep_builder_api::BRepBuilderAPI_MakeSolid_new(
        ffi::topo_ds::TopoDS::Shell(&shell_shape),
    );
    if !solid.IsDone() {
        bail!("OCCT could not build a solid from the hull shell");
    }
    let result = clone_shape(solid.pin_mut().Shape());
    let mut unify = ffi::shape_upgrade::UnifySameDomain_new(&result, true, true, false);
    unify.pin_mut().build();
    let unified = unify.shape();
    if !unified.IsNull() && face_count(unified) > 0 && open_edges(unified).0 == 0 {
        return Ok(clone_shape(unified));
    }
    Ok(result)
}

fn triangle_face(
    points: &[[f64; 3]],
    triangle: [usize; 3],
    edges: &mut HashMap<(usize, usize), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>>,
    vertices: &mut HashMap<usize, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> Result<Shape> {
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    for (from, to) in triangle_edges(triangle) {
        wire.pin_mut()
            .add_edge(shared_edge(points, from, to, edges, vertices)?);
    }
    if !wire.IsDone() {
        bail!("OCCT could not build a hull triangle wire");
    }
    let mut face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(wire.pin_mut().Wire(), true);
    if !face.IsDone() {
        bail!("OCCT could not build a planar hull triangle");
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}

fn shared_edge<'a>(
    points: &[[f64; 3]],
    from: usize,
    to: usize,
    edges: &'a mut HashMap<(usize, usize), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>>,
    vertices: &mut HashMap<usize, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> Result<&'a ffi::topo_ds::TopoDS_Edge> {
    let key = (from.min(to), from.max(to));
    if let std::collections::hash_map::Entry::Vacant(slot) = edges.entry(key) {
        let start = shared_vertex(points, key.0, vertices);
        let end = shared_vertex(points, key.1, vertices);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_vertex_vertex(&start, &end);
        if !edge.IsDone() {
            bail!("OCCT could not build a hull triangle edge");
        }
        slot.insert(ffi::topo_ds::TopoDS_Edge_to_owned(edge.pin_mut().Edge()));
    }
    Ok(&edges[&key])
}

fn shared_vertex(
    points: &[[f64; 3]],
    index: usize,
    vertices: &mut HashMap<usize, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex> {
    if let std::collections::hash_map::Entry::Vacant(slot) = vertices.entry(index) {
        let at = point(points[index]);
        let mut vertex = ffi::b_rep_builder_api::BRepBuilderAPI_MakeVertex_gp_Pnt(&at);
        slot.insert(ffi::topo_ds::TopoDS_Vertex_to_owned(
            vertex.pin_mut().Vertex(),
        ));
    }
    ffi::topo_ds::TopoDS_Vertex_to_owned(&vertices[&index])
}

fn point(at: [f64; 3]) -> cxx::UniquePtr<ffi::gp::gp_Pnt> {
    ffi::gp::new_point(at[0], at[1], at[2])
}

fn triangle_edges(face: [usize; 3]) -> [(usize, usize); 3] {
    let edges = [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])];
    let start = edges.iter().position(|(from, to)| from < to).unwrap_or(0);
    [edges[start], edges[(start + 1) % 3], edges[(start + 2) % 3]]
}

fn triangle_normal(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    cross3(sub(b, a), sub(c, a))
}

fn triangle_area(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    0.5 * norm(triangle_normal(a, b, c))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale_point(a: [f64; 3], factor: f64) -> [f64; 3] {
    [a[0] * factor, a[1] * factor, a[2] * factor]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn d2(a: [f64; 3], b: [f64; 3]) -> f64 {
    dot(sub(a, b), sub(a, b))
}

#[cfg(test)]
mod topology_tests {
    use super::*;
    use crate::backends::occt::{open_edges, shape_count};

    fn cube(size: f64) -> Shape {
        let corner = ffi::gp::new_point(0.0, 0.0, 0.0);
        let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeBox_new(&corner, size, size, size);
        clone_shape(maker.pin_mut().Shape())
    }

    fn closed_volume(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
        let mut props = ffi::g_prop::GProps_new();
        ffi::b_rep_g_prop::BRepGProp::VolumeProperties(shape, props.pin_mut(), true, false, false);
        props.Mass()
    }

    #[test]
    fn the_hull_of_a_cube_is_a_connected_shell() {
        let solid = hull(&cube(4.0)).expect("the hull of a cube");
        let (open, edges) = open_edges(&solid);
        let faces = shape_count(&solid, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
        let vertices = shape_count(&solid, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_VERTEX);

        assert_eq!(
            (faces, edges, vertices, open),
            (6, 12, 8, 0),
            "the hull of a 4x4x4 cube unifies into six square faces over twelve edges and eight \
             corners, with every edge shared by exactly two faces."
        );
        let volume = closed_volume(&solid);
        assert!(
            (volume - 64.0).abs() < 1e-9,
            "the hull's shell encloses {volume}, not the 64 of a 4x4x4 cube; a shell whose faces \
             share no edges bounds nothing, and OCCT reports 0 for it"
        );
    }
}
