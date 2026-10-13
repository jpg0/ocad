#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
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

fn extent(mesh: &Mesh) -> [f64; 3] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
}

fn centered_cube_affine(matrix: [f64; 12]) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [10.0, 10.0, 10.0],
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [-5.0, -5.0, -5.0],
            },
        ),
        (3, Op::Affine { child: 2, matrix }),
    ]);
    Tree { nodes, root: 3 }
}

const IDENTITY: [f64; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

#[test]
fn a_shear_keeps_the_solid_closed_and_its_volume() {
    let shear = [1.0, 0.5, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let evaluation = realize(&centered_cube_affine(shear));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a sheared cube is not closed");
    let volume = signed_volume(mesh);
    assert!(
        (volume - 1000.0).abs() / 1000.0 < 1e-6,
        "a shear changed the volume to {volume}"
    );
    let got = extent(mesh);
    for (axis, expected) in [(0, 15.0), (1, 10.0), (2, 10.0)] {
        assert!(
            (got[axis] - expected).abs() < 1e-6,
            "axis {axis} extent is {}, expected {expected}",
            got[axis]
        );
    }
}

#[test]
fn the_identity_matrix_reproduces_the_cube() {
    let evaluation = realize(&centered_cube_affine(IDENTITY));
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    let volume = signed_volume(mesh);
    assert!(
        (volume - 1000.0).abs() / 1000.0 < 1e-6,
        "the identity changed the volume to {volume}"
    );
    for (axis, value) in extent(mesh).iter().enumerate() {
        assert!(
            (value - 10.0).abs() < 1e-6,
            "axis {axis} extent is {value}, expected 10"
        );
    }
}

#[test]
fn a_singular_matrix_is_rejected() {
    let collapsed = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    let error = kernel_host::realize_with(
        Backend::Occt,
        &centered_cube_affine(collapsed),
        Tessellation { deg: 5.0 },
    )
    .expect_err("a singular matrix must be rejected");
    let message = format!("{error}");
    assert!(message.contains("singular"), "{message}");
    assert!(message.contains("affine()"), "{message}");
}

#[test]
fn a_non_finite_matrix_is_rejected() {
    let infinite = [
        1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        f64::INFINITY,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ];
    let error = kernel_host::realize_with(
        Backend::Occt,
        &centered_cube_affine(infinite),
        Tessellation { deg: 5.0 },
    )
    .expect_err("a non-finite matrix must be rejected");
    let message = format!("{error}");
    assert!(message.contains("finite"), "{message}");
}
