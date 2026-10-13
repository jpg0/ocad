#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, OffsetJoin, Op, Tessellation, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn xy_area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            cross.abs() / 2.0
        })
        .sum()
}

fn xy_bounds(mesh: &Mesh) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for v in &mesh.vertices {
        for axis in 0..2 {
            min[axis] = min[axis].min(v[axis]);
            max[axis] = max[axis].max(v[axis]);
        }
    }
    (min, max)
}

fn offset_square(delta: f64) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [10.0, 10.0],
                center: true,
            },
        ),
        (
            2,
            Op::Offset {
                child: 1,
                delta,
                segments: 0,
                join: OffsetJoin::Sharp,
            },
        ),
    ]);
    Tree { nodes, root: 2 }
}

#[test]
fn offset_grows_a_centered_square() {
    let evaluation = realize(&offset_square(2.0));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    let expected = 14.0 * 14.0;
    let got = xy_area(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "area {got} vs expected {expected}"
    );
    let (min, max) = xy_bounds(mesh);
    assert!(
        (min[0] + 7.0).abs() < 1e-6 && (max[0] - 7.0).abs() < 1e-6,
        "x bounds {min:?}..{max:?}"
    );
    assert!(
        (min[1] + 7.0).abs() < 1e-6 && (max[1] - 7.0).abs() < 1e-6,
        "y bounds {min:?}..{max:?}"
    );
}

#[test]
fn offset_shrinks_a_centered_square() {
    let evaluation = realize(&offset_square(-3.0));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    let expected = 4.0 * 4.0;
    let got = xy_area(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "area {got} vs expected {expected}"
    );
    let (min, max) = xy_bounds(mesh);
    assert!(
        (min[0] + 2.0).abs() < 1e-6 && (max[0] - 2.0).abs() < 1e-6,
        "x bounds {min:?}..{max:?}"
    );
    assert!(
        (min[1] + 2.0).abs() < 1e-6 && (max[1] - 2.0).abs() < 1e-6,
        "y bounds {min:?}..{max:?}"
    );
}
