#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn projected_area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            let ab = [b[0] - a[0], b[1] - a[1]];
            let ac = [c[0] - a[0], c[1] - a[1]];
            (ab[0] * ac[1] - ab[1] * ac[0]).abs() / 2.0
        })
        .sum()
}

fn max_abs_z(mesh: &Mesh) -> f64 {
    mesh.vertices.iter().map(|v| v[2].abs()).fold(0.0, f64::max)
}

#[test]
fn sphere_projection_is_a_flat_disk() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Sphere {
                radius: 10.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::Projection {
                child: 1,
                cut: true,
            },
        ),
    ]);
    let mesh = realize(&Tree { nodes, root: 2 }).mesh;
    assert!(!mesh.triangles.is_empty(), "the projection is empty");
    assert!(max_abs_z(&mesh) <= 1e-6, "the projection is not planar");
    let expected = PI * 100.0;
    let got = projected_area(&mesh);
    assert!(
        (got - expected).abs() / expected < 0.02,
        "area {got} vs expected {expected}"
    );
}

#[test]
fn cube_projection_is_a_square() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [20.0, 20.0, 20.0],
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [-10.0, -10.0, -10.0],
            },
        ),
        (
            3,
            Op::Projection {
                child: 2,
                cut: true,
            },
        ),
    ]);
    let mesh = realize(&Tree { nodes, root: 3 }).mesh;
    assert!(!mesh.triangles.is_empty(), "the projection is empty");
    assert!(max_abs_z(&mesh) <= 1e-6, "the projection is not planar");
    let got = projected_area(&mesh);
    assert!((got - 400.0).abs() / 400.0 < 1e-6, "area {got} vs 400");
}

#[test]
fn silhouette_projection_is_rejected() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Sphere {
                radius: 10.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::Projection {
                child: 1,
                cut: false,
            },
        ),
    ]);
    let result = kernel_host::realize_with(
        Backend::Occt,
        &Tree { nodes, root: 2 },
        Tessellation { deg: 5.0 },
    );
    assert!(result.is_err(), "projection(cut = false) should be refused");
}
