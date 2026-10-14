#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn refuse(tree: &Tree) -> String {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 })
        .expect_err("expected the polyhedron to be refused")
        .to_string()
}

fn polyhedron(points: Vec<[f64; 3]>, faces: Vec<Vec<u32>>) -> Tree {
    Tree {
        nodes: BTreeMap::from([(1, Op::Polyhedron { points, faces })]),
        root: 1,
    }
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    edges.values().all(|c| c % 2 == 0)
}

fn assert_volume(tree: &Tree, expected: f64, tolerance: f64) {
    let mesh = realize(tree).mesh;
    assert!(
        !mesh.triangles.is_empty(),
        "the polyhedron produced no triangles"
    );
    assert!(is_closed(&mesh), "the polyhedron is not closed");
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < tolerance,
        "volume {got} vs expected {expected}"
    );
}

fn tetrahedron() -> Tree {
    polyhedron(
        vec![
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![0, 3, 2]],
    )
}

fn cube_points() -> Vec<[f64; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ]
}

fn cube_quads() -> Vec<Vec<u32>> {
    vec![
        vec![0, 1, 2, 3],
        vec![4, 5, 1, 0],
        vec![7, 6, 5, 4],
        vec![5, 6, 2, 1],
        vec![6, 7, 3, 2],
        vec![7, 4, 0, 3],
    ]
}

fn cube_triangles() -> Vec<Vec<u32>> {
    cube_quads()
        .iter()
        .flat_map(|face| {
            (1..face.len() - 1)
                .map(|i| vec![face[0], face[i], face[i + 1]])
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn a_tetrahedron_has_the_volume_its_faces_describe() {
    assert_volume(&tetrahedron(), 1.0 / 6.0, 1e-6);
}

#[test]
fn a_unit_cube_of_triangles_has_volume_one() {
    assert_volume(&polyhedron(cube_points(), cube_triangles()), 1.0, 1e-6);
}

#[test]
fn a_unit_cube_of_quad_faces_has_volume_one() {
    assert_volume(&polyhedron(cube_points(), cube_quads()), 1.0, 1e-6);
}

#[test]
fn a_concave_polygon_face_encloses_only_its_outline() {
    let mut points = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [1.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
    ];
    let mut faces = vec![vec![0, 1, 2, 3, 4, 5]];
    for point in &points.clone() {
        points.push([point[0], point[1], 1.0]);
    }
    faces.push(vec![11, 10, 9, 8, 7, 6]);
    for i in 0..6u32 {
        let next = (i + 1) % 6;
        faces.push(vec![6 + i, 6 + next, next, i]);
    }
    assert_volume(&polyhedron(points, faces), 3.0, 1e-6);
}

#[test]
fn points_that_repeat_are_one_vertex() {
    let points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 1.0],
        [1.0, 1.0, 1.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [1.0, 1.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let faces = vec![
        vec![0, 1, 2, 3],
        vec![4, 5, 6, 7],
        vec![8, 9, 10, 11],
        vec![12, 13, 14, 15],
        vec![16, 17, 18, 19],
        vec![20, 21, 22, 23],
    ];
    assert_volume(&polyhedron(points, faces), 1.0, 1e-6);
}

#[test]
fn either_winding_gives_the_same_enclosed_solid() {
    let reversed = cube_quads()
        .into_iter()
        .map(|face| face.into_iter().rev().collect())
        .collect();
    assert_volume(&polyhedron(cube_points(), reversed), 1.0, 1e-6);
}

#[test]
fn a_polyhedron_unions_with_a_primitive_as_a_solid() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Polyhedron {
                points: cube_points(),
                faces: cube_quads(),
            },
        ),
        (
            2,
            Op::Cube {
                size: [1.0, 1.0, 1.0],
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [0.5, 0.5, 0.5],
            },
        ),
        (4, Op::Union { left: 1, right: 3 }),
    ]);
    let mesh = realize(&Tree { nodes, root: 4 }).mesh;
    assert!(
        is_closed(&mesh),
        "the union of a polyhedron and a cube is not closed"
    );
    let expected = 2.0 - 0.125;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-6,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn points_a_float_noise_apart_are_one_vertex() {
    let mut points = cube_points();
    points.push([0.0, 1e-16, 0.0]);
    let mut faces = cube_quads();
    faces[0] = vec![8, 1, 2, 3];
    assert_volume(&polyhedron(points, faces), 1.0, 1e-6);
}

#[test]
fn a_face_that_repeats_a_point_in_a_row_is_collapsed() {
    let mut faces = cube_quads();
    faces[0] = vec![0, 0, 1, 2, 3];
    assert_volume(&polyhedron(cube_points(), faces), 1.0, 1e-6);
}

fn bowtie_prism(corners: [[f64; 2]; 4], arc_radius: f64) -> Tree {
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut bottom: Vec<u32> = Vec::new();
    let mut top: Vec<u32> = Vec::new();

    let push = |points: &mut Vec<[f64; 3]>, point: [f64; 3]| {
        points.push(point);
        points.len() as u32 - 1
    };

    bottom.push(push(&mut points, [corners[0][0], corners[0][1], 0.0]));
    for _ in 0..6 {
        bottom.push(push(&mut points, [corners[1][0], corners[1][1], 0.0]));
    }
    bottom.push(push(&mut points, [corners[2][0], corners[2][1], 0.0]));
    bottom.push(push(&mut points, [corners[3][0], corners[3][1], 0.0]));

    top.push(push(&mut points, [corners[0][0], corners[0][1], 0.2]));
    for step in 0..6 {
        let angle = std::f64::consts::TAU * step as f64 / 6.0;
        top.push(push(
            &mut points,
            [
                corners[1][0] + arc_radius * angle.cos(),
                corners[1][1] + arc_radius * angle.sin(),
                0.2,
            ],
        ));
    }
    top.push(push(&mut points, [corners[2][0], corners[2][1], 0.2]));
    top.push(push(&mut points, [corners[3][0], corners[3][1], 0.2]));

    let mut faces: Vec<Vec<u32>> = vec![bottom.clone(), top.iter().rev().copied().collect()];
    for i in 0..bottom.len() {
        let next = (i + 1) % bottom.len();
        faces.push(vec![top[i], top[next], bottom[next], bottom[i]]);
    }
    polyhedron(points, faces)
}

fn bowtie_corners() -> [[f64; 2]; 4] {
    [[0.0, 0.0], [6.0, 0.0], [0.0, 4.0], [4.0, 4.0]]
}

fn pinched_bowtie_corners(pinch: f64) -> [[f64; 2]; 4] {
    [[0.0, 0.0], [6.0, 0.0], [0.0, 4.0], [3.0, 2.0 + pinch]]
}

#[test]
fn a_self_intersecting_cap_with_coincident_points_still_meshes() {
    assert_volume(&bowtie_prism(bowtie_corners(), 1e-4), 0.8, 1e-4);
}

#[test]
fn a_cap_that_crosses_itself_by_a_hair_still_meshes() {
    assert_volume(&bowtie_prism(pinched_bowtie_corners(1e-6), 1e-4), 1.2, 1e-4);
}

#[test]
fn an_open_point_set_is_refused() {
    let message = refuse(&polyhedron(
        vec![
            [0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3]],
    ));
    assert!(message.contains("not closed"), "{message}");
}

#[test]
fn an_edge_shared_by_three_faces_is_refused() {
    let mut faces = cube_quads();
    faces.push(vec![0, 1, 4]);
    let message = refuse(&polyhedron(cube_points(), faces));
    assert!(message.contains("not a manifold"), "{message}");
}

#[test]
fn a_face_wound_against_its_neighbours_is_refused() {
    let mut faces = cube_quads();
    faces[0] = vec![3, 2, 1, 0];
    let message = refuse(&polyhedron(cube_points(), faces));
    assert!(message.contains("wound inconsistently"), "{message}");
}

#[test]
fn a_duplicate_face_is_refused() {
    let mut faces = cube_quads();
    faces.push(vec![0, 1, 2, 3]);
    let message = refuse(&polyhedron(cube_points(), faces));
    assert!(message.contains("duplicates"), "{message}");
}

#[test]
fn a_degenerate_face_is_refused() {
    let message = refuse(&polyhedron(
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        vec![vec![0, 1, 2], vec![0, 1, 3], vec![1, 2, 3], vec![0, 3, 2]],
    ));
    assert!(message.contains("degenerate"), "{message}");
}

#[test]
fn a_face_with_fewer_than_three_indices_is_refused() {
    let mut faces = cube_quads();
    faces[0] = vec![0, 1];
    let message = refuse(&polyhedron(cube_points(), faces));
    assert!(message.contains("at least three"), "{message}");
}

#[test]
fn an_out_of_range_index_is_refused() {
    let mut faces = cube_quads();
    faces[0] = vec![0, 1, 2, 9];
    let message = refuse(&polyhedron(cube_points(), faces));
    assert!(message.contains("out of range"), "{message}");
}
