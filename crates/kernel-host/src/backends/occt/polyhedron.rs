use anyhow::{bail, Result};
use opencascade_sys as ffi;
use std::collections::{HashMap, HashSet};

use super::{clone_shape, Shape};

const WELD_TOLERANCE: f64 = 1e-12;
const AREA_TOLERANCE: f64 = 1e-12;
const PLANE_TOLERANCE: f64 = 1e-7;
const SIMPLE_TOLERANCE: f64 = 1e-9;
const VOLUME_TOLERANCE: f64 = 1e-6;

pub(crate) fn polyhedron(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Result<Shape> {
    if points.is_empty() {
        bail!("polyhedron() needs at least one point");
    }
    for (index, point) in points.iter().enumerate() {
        if !point.iter().all(|component| component.is_finite()) {
            bail!("polyhedron() point {index} is not a finite [x, y, z] triple");
        }
    }
    if faces.is_empty() {
        bail!("polyhedron() needs at least one face");
    }

    let (vertices, remap) = weld_points(points)?;
    let faces = collapse(points.len(), faces, &remap)?;
    let faces = validate(&vertices, &faces)?;
    let faces = orient(&vertices, faces)?;
    let solid = build(&vertices, &faces)?;
    verify(&vertices, &faces, &solid)?;
    Ok(solid)
}

fn weld_points(points: &[[f64; 3]]) -> Result<(Vec<[f64; 3]>, Vec<u32>)> {
    let scale = points
        .iter()
        .flat_map(|point| point.iter())
        .fold(0.0f64, |largest, component| largest.max(component.abs()));
    if scale == 0.0 {
        bail!("polyhedron() needs points that are not all at the origin");
    }
    let tolerance = WELD_TOLERANCE * scale;

    let mut parent: Vec<u32> = (0..points.len() as u32).collect();
    let mut cells: HashMap<[i64; 3], Vec<u32>> = HashMap::new();
    for (index, point) in points.iter().enumerate() {
        let index = index as u32;
        let cell = cell_of(*point, tolerance);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let neighbour = [cell[0] + dx, cell[1] + dy, cell[2] + dz];
                    if let Some(occupants) = cells.get(&neighbour) {
                        for other in occupants {
                            if close(points[*other as usize], *point, tolerance) {
                                union(&mut parent, *other, index);
                            }
                        }
                    }
                }
            }
        }
        cells.entry(cell).or_default().push(index);
    }

    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut ids: HashMap<u32, u32> = HashMap::new();
    let mut remap: Vec<u32> = Vec::with_capacity(points.len());
    for index in 0..points.len() as u32 {
        let root = find(&mut parent, index);
        let next = vertices.len() as u32;
        let id = *ids.entry(root).or_insert_with(|| {
            vertices.push(points[root as usize]);
            next
        });
        remap.push(id);
    }
    Ok((vertices, remap))
}

fn cell_of(point: [f64; 3], tolerance: f64) -> [i64; 3] {
    [
        (point[0] / tolerance).floor() as i64,
        (point[1] / tolerance).floor() as i64,
        (point[2] / tolerance).floor() as i64,
    ]
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    (a[0] - b[0]).abs() <= tolerance
        && (a[1] - b[1]).abs() <= tolerance
        && (a[2] - b[2]).abs() <= tolerance
}

fn find(parent: &mut [u32], index: u32) -> u32 {
    let mut root = index;
    while parent[root as usize] != root {
        root = parent[root as usize];
    }
    let mut walk = index;
    while parent[walk as usize] != root {
        let next = parent[walk as usize];
        parent[walk as usize] = root;
        walk = next;
    }
    root
}

fn union(parent: &mut [u32], a: u32, b: u32) {
    let (root_a, root_b) = (find(parent, a), find(parent, b));
    if root_a != root_b {
        parent[root_b as usize] = root_a;
    }
}

fn collapse(points: usize, faces: &[Vec<u32>], remap: &[u32]) -> Result<Vec<Vec<u32>>> {
    let mut out: Vec<Vec<u32>> = Vec::with_capacity(faces.len());
    for (index, face) in faces.iter().enumerate() {
        if face.len() < 3 {
            bail!(
                "polyhedron() face {index} has {} indices; a face needs at least three",
                face.len()
            );
        }
        let mut welded: Vec<u32> = Vec::with_capacity(face.len());
        for vertex in face {
            if *vertex as usize >= points {
                bail!(
                    "polyhedron() face {index} refers to point {vertex}, which is out of range for \
                     the {points} points given"
                );
            }
            let merged = remap[*vertex as usize];
            if welded.last() != Some(&merged) {
                welded.push(merged);
            }
        }
        while welded.len() > 1 && welded.first() == welded.last() {
            welded.pop();
        }
        let mut distinct: Vec<u32> = Vec::with_capacity(welded.len());
        let mut repeated = false;
        for vertex in welded {
            if distinct.contains(&vertex) {
                repeated = true;
            } else {
                distinct.push(vertex);
            }
        }
        if distinct.len() < 3 {
            continue;
        }
        if repeated {
            bail!(
                "polyhedron() face {index} visits a point twice; its points are not the corners of \
                 a simple polygon"
            );
        }
        out.push(distinct);
    }
    if out.is_empty() {
        bail!("polyhedron() has no face with three distinct points");
    }
    Ok(out)
}

fn validate(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Result<Vec<Vec<u32>>> {
    let mut seen: HashSet<Vec<u32>> = HashSet::new();
    for (index, face) in faces.iter().enumerate() {
        if degenerate(points, face) {
            bail!("polyhedron() face {index} is degenerate: its points enclose no area");
        }
        if !seen.insert(canonical(face)) {
            bail!("polyhedron() face {index} duplicates an earlier face");
        }
    }
    check_edges(faces)?;
    Ok(faces.to_vec())
}

fn degenerate(points: &[[f64; 3]], face: &[u32]) -> bool {
    let middle = centroid(points, face);
    let extent = face
        .iter()
        .map(|vertex| norm(sub(points[*vertex as usize], middle)))
        .fold(0.0f64, f64::max)
        * 2.0;
    norm(newell(points, face)) <= AREA_TOLERANCE * extent * extent
}

fn canonical(face: &[u32]) -> Vec<u32> {
    let start = face
        .iter()
        .enumerate()
        .min_by_key(|(_, vertex)| **vertex)
        .map(|(index, _)| index)
        .unwrap_or(0);
    face.iter()
        .cycle()
        .skip(start)
        .take(face.len())
        .copied()
        .collect()
}

fn check_edges(faces: &[Vec<u32>]) -> Result<()> {
    let mut edges: HashMap<(u32, u32), (usize, usize)> = HashMap::new();
    for face in faces {
        for i in 0..face.len() {
            let a = face[i];
            let b = face[(i + 1) % face.len()];
            if a == b {
                continue;
            }
            let slot = edges.entry((a.min(b), a.max(b))).or_insert((0, 0));
            if a < b {
                slot.0 += 1;
            } else {
                slot.1 += 1;
            }
        }
    }
    let mut keys: Vec<(u32, u32)> = edges.keys().copied().collect();
    keys.sort_unstable();
    for (a, b) in keys {
        let (forward, backward) = edges[&(a, b)];
        let uses = forward + backward;
        if uses < 2 {
            bail!(
                "polyhedron() is not closed: the edge between points {a} and {b} is used by one \
                 face, so the faces do not enclose a solid"
            );
        }
        if uses > 2 {
            bail!(
                "polyhedron() is not a manifold: the edge between points {a} and {b} is shared by \
                 {uses} faces"
            );
        }
        if forward == 2 || backward == 2 {
            bail!(
                "polyhedron() is wound inconsistently: the two faces around the edge between \
                 points {a} and {b} run the same way, so one of them inverts the solid"
            );
        }
    }
    Ok(())
}

fn orient(points: &[[f64; 3]], faces: Vec<Vec<u32>>) -> Result<Vec<Vec<u32>>> {
    let volume = mesh_volume(points, &faces);
    if !volume.is_finite() || volume == 0.0 {
        bail!("polyhedron() encloses no volume");
    }
    if volume < 0.0 {
        Ok(faces
            .into_iter()
            .map(|face| face.into_iter().rev().collect())
            .collect())
    } else {
        Ok(faces)
    }
}

fn mesh_volume(points: &[[f64; 3]], faces: &[Vec<u32>]) -> f64 {
    let mut volume = 0.0;
    for face in faces {
        for i in 1..face.len().saturating_sub(1) {
            volume += tetrahedron(
                points[face[0] as usize],
                points[face[i] as usize],
                points[face[i + 1] as usize],
            );
        }
    }
    volume
}

fn tetrahedron(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> f64 {
    (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]))
        / 6.0
}

fn build(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Result<Shape> {
    let builder = ffi::b_rep::BRep_Builder_new();
    let topods = ffi::b_rep::BRep_Builder_upcast_to_topods_builder(&builder);
    let mut shell = ffi::topo_ds::TopoDS_Shell_new();
    topods.MakeShell(shell.pin_mut());
    let mut shell_shape = ffi::topo_ds::TopoDS_Shell_as_shape(shell);

    let mut edges: HashMap<(u32, u32), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> = HashMap::new();
    let mut vertices: HashMap<u32, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>> = HashMap::new();
    for (index, face) in faces.iter().enumerate() {
        for piece in face_pieces(points, face) {
            let shape = piece_face(points, &piece, index, &mut edges, &mut vertices)?;
            topods.Add(shell_shape.pin_mut(), &shape);
        }
    }

    let mut solid = ffi::b_rep_builder_api::BRepBuilderAPI_MakeSolid_new(
        ffi::topo_ds::TopoDS::Shell(&shell_shape),
    );
    if !solid.IsDone() {
        bail!("OCCT could not build a solid from the polyhedron's faces");
    }
    let shape = clone_shape(solid.pin_mut().Shape());
    if shape.ShapeType() != ffi::top_abs::TopAbs_ShapeEnum::TopAbs_SOLID {
        bail!("OCCT built a polyhedron that is not a solid");
    }
    Ok(shape)
}

fn face_pieces(points: &[[f64; 3]], face: &[u32]) -> Vec<Vec<u32>> {
    if is_planar(points, face) && is_simple(points, face) {
        return vec![face.to_vec()];
    }
    (1..face.len() - 1)
        .map(|i| vec![face[0], face[i], face[i + 1]])
        .collect()
}

fn is_simple(points: &[[f64; 3]], face: &[u32]) -> bool {
    if face.len() < 4 {
        return true;
    }
    let normal = newell(points, face);
    if norm(normal) == 0.0 {
        return true;
    }
    let middle = centroid(points, face);
    let scale = face
        .iter()
        .map(|vertex| norm(sub(points[*vertex as usize], middle)))
        .fold(0.0f64, f64::max);
    if scale == 0.0 {
        return true;
    }
    let axis = dominant_axis(normal);
    let flat: Vec<[f64; 2]> = face
        .iter()
        .map(|vertex| project(points[*vertex as usize], axis))
        .collect();
    let area = SIMPLE_TOLERANCE * scale * scale;
    let slack = SIMPLE_TOLERANCE * scale;
    for i in 0..flat.len() {
        for j in i + 1..flat.len() {
            if (i + 1) % flat.len() == j || (j + 1) % flat.len() == i {
                continue;
            }
            if segments_cross(
                flat[i],
                flat[(i + 1) % flat.len()],
                flat[j],
                flat[(j + 1) % flat.len()],
                area,
                slack,
            ) {
                return false;
            }
        }
    }
    true
}

fn dominant_axis(normal: [f64; 3]) -> usize {
    let magnitude = [normal[0].abs(), normal[1].abs(), normal[2].abs()];
    if magnitude[0] >= magnitude[1] && magnitude[0] >= magnitude[2] {
        0
    } else if magnitude[1] >= magnitude[2] {
        1
    } else {
        2
    }
}

fn project(point: [f64; 3], axis: usize) -> [f64; 2] {
    match axis {
        0 => [point[1], point[2]],
        1 => [point[2], point[0]],
        _ => [point[0], point[1]],
    }
}

fn segments_cross(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
    area: f64,
    slack: f64,
) -> bool {
    let ab_c = orientation(a, b, c);
    let ab_d = orientation(a, b, d);
    let cd_a = orientation(c, d, a);
    let cd_b = orientation(c, d, b);
    if straddles(ab_c, ab_d, area) && straddles(cd_a, cd_b, area) {
        return true;
    }
    (ab_c.abs() <= area && within(a, b, c, slack))
        || (ab_d.abs() <= area && within(a, b, d, slack))
        || (cd_a.abs() <= area && within(c, d, a, slack))
        || (cd_b.abs() <= area && within(c, d, b, slack))
}

fn orientation(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn straddles(first: f64, second: f64, area: f64) -> bool {
    (first > area && second < -area) || (first < -area && second > area)
}

fn within(a: [f64; 2], b: [f64; 2], point: [f64; 2], slack: f64) -> bool {
    point[0] >= a[0].min(b[0]) - slack
        && point[0] <= a[0].max(b[0]) + slack
        && point[1] >= a[1].min(b[1]) - slack
        && point[1] <= a[1].max(b[1]) + slack
}

fn is_planar(points: &[[f64; 3]], face: &[u32]) -> bool {
    let normal = newell(points, face);
    let magnitude = norm(normal);
    if magnitude == 0.0 {
        return true;
    }
    let unit = [
        normal[0] / magnitude,
        normal[1] / magnitude,
        normal[2] / magnitude,
    ];
    let middle = centroid(points, face);
    let scale = face
        .iter()
        .map(|vertex| norm(sub(points[*vertex as usize], middle)))
        .fold(0.0f64, f64::max);
    let tolerance = PLANE_TOLERANCE * scale.max(1e-12);
    face.iter()
        .all(|vertex| dot(sub(points[*vertex as usize], middle), unit).abs() <= tolerance)
}

fn newell(points: &[[f64; 3]], face: &[u32]) -> [f64; 3] {
    let mut normal = [0.0; 3];
    for i in 0..face.len() {
        let a = points[face[i] as usize];
        let b = points[face[(i + 1) % face.len()] as usize];
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    normal
}

fn centroid(points: &[[f64; 3]], face: &[u32]) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for vertex in face {
        sum = add(sum, points[*vertex as usize]);
    }
    scale_point(sum, 1.0 / face.len() as f64)
}

fn piece_face(
    points: &[[f64; 3]],
    piece: &[u32],
    index: usize,
    edges: &mut HashMap<(u32, u32), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>>,
    vertices: &mut HashMap<u32, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> Result<Shape> {
    let piece = forward_piece(piece);
    let mut wire = ffi::b_rep_builder_api::BRepBuilderAPI_MakeWire_new();
    for i in 0..piece.len() {
        let from = piece[i];
        let to = piece[(i + 1) % piece.len()];
        wire.pin_mut()
            .add_edge(shared_edge(points, from, to, edges, vertices)?);
    }
    if !wire.IsDone() {
        bail!("OCCT could not build a wire for polyhedron face {index}");
    }
    let mut face =
        ffi::b_rep_builder_api::BRepBuilderAPI_MakeFace_wire(wire.pin_mut().Wire(), true);
    if !face.IsDone() {
        bail!("OCCT could not build polyhedron face {index}; its points are not coplanar");
    }
    Ok(clone_shape(face.pin_mut().Shape()))
}

fn forward_piece(piece: &[u32]) -> Vec<u32> {
    let start = (0..piece.len()).find(|i| piece[*i] < piece[(*i + 1) % piece.len()]);
    match start {
        Some(start) => piece
            .iter()
            .cycle()
            .skip(start)
            .take(piece.len())
            .copied()
            .collect(),
        None => piece.to_vec(),
    }
}

fn shared_edge<'a>(
    points: &[[f64; 3]],
    from: u32,
    to: u32,
    edges: &'a mut HashMap<(u32, u32), cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>>,
    vertices: &mut HashMap<u32, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> Result<&'a ffi::topo_ds::TopoDS_Edge> {
    let key = (from.min(to), from.max(to));
    if let std::collections::hash_map::Entry::Vacant(slot) = edges.entry(key) {
        let start = shared_vertex(points, key.0, vertices);
        let end = shared_vertex(points, key.1, vertices);
        let mut edge = ffi::b_rep_builder_api::BRepBuilderAPI_MakeEdge_vertex_vertex(&start, &end);
        if !edge.IsDone() {
            bail!("OCCT could not build the polyhedron edge between points {from} and {to}");
        }
        slot.insert(ffi::topo_ds::TopoDS_Edge_to_owned(edge.pin_mut().Edge()));
    }
    Ok(&edges[&key])
}

fn shared_vertex(
    points: &[[f64; 3]],
    index: u32,
    vertices: &mut HashMap<u32, cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex>>,
) -> cxx::UniquePtr<ffi::topo_ds::TopoDS_Vertex> {
    if let std::collections::hash_map::Entry::Vacant(slot) = vertices.entry(index) {
        let at = ffi::gp::new_point(
            points[index as usize][0],
            points[index as usize][1],
            points[index as usize][2],
        );
        let mut vertex = ffi::b_rep_builder_api::BRepBuilderAPI_MakeVertex_gp_Pnt(&at);
        slot.insert(ffi::topo_ds::TopoDS_Vertex_to_owned(
            vertex.pin_mut().Vertex(),
        ));
    }
    ffi::topo_ds::TopoDS_Vertex_to_owned(&vertices[&index])
}

fn verify(
    points: &[[f64; 3]],
    faces: &[Vec<u32>],
    solid: &ffi::topo_ds::TopoDS_Shape,
) -> Result<()> {
    let want = mesh_volume(points, faces).abs();
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::VolumeProperties(solid, props.pin_mut(), false, false, false);
    let got = props.Mass();
    if !got.is_finite() || got <= 0.0 {
        bail!(
            "OCCT built a solid of volume {got} from the polyhedron's faces; the faces describe a \
             solid of volume {want}, so the solid is inverted or empty"
        );
    }
    if (got - want).abs() > VOLUME_TOLERANCE * want {
        bail!(
            "the polyhedron solid encloses {got} but its faces describe {want}; refusing a solid \
             that does not match its faces"
        );
    }
    Ok(())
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

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod topology_tests {
    use super::*;
    use crate::backends::occt::{open_edges, shape_count};

    fn prism() -> (Vec<[f64; 3]>, Vec<Vec<u32>>) {
        let points = vec![
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 4.0, 0.0],
            [0.0, 4.0, 0.0],
            [0.0, 0.0, 4.0],
            [4.0, 0.0, 4.0],
            [4.0, 4.0, 4.0],
            [0.0, 4.0, 4.0],
        ];
        let faces = vec![
            vec![3, 2, 1, 0],
            vec![4, 5, 6, 7],
            vec![0, 1, 5, 4],
            vec![1, 2, 6, 5],
            vec![2, 3, 7, 6],
            vec![3, 0, 4, 7],
        ];
        (points, faces)
    }

    fn closed_volume(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
        let mut props = ffi::g_prop::GProps_new();
        ffi::b_rep_g_prop::BRepGProp::VolumeProperties(shape, props.pin_mut(), true, false, false);
        props.Mass()
    }

    #[test]
    fn the_polyhedron_of_a_prism_is_a_connected_shell() {
        let (points, faces) = prism();
        let solid = polyhedron(&points, &faces).expect("the polyhedron of a 4-gon prism");
        let (open, edges) = open_edges(&solid);
        let face_count = shape_count(&solid, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
        let vertices = shape_count(&solid, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_VERTEX);

        assert_eq!(
            (face_count, edges, vertices, open),
            (6, 12, 8, 0),
            "a 4-gon prism is six quads over twelve edges and eight corners, with every edge shared \
             by exactly two faces. Anything else is a face soup, and a soup poisons every boolean \
             downstream."
        );
        let volume = closed_volume(&solid);
        assert!(
            (volume - 64.0).abs() < 1e-9,
            "the prism's shell encloses {volume}, not the 64 of a 4x4x4 prism; a shell whose faces \
             share no edges bounds nothing, and OCCT reports 0 for it"
        );
    }
}
