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

fn bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    (min, max)
}

fn centered_cube_blend(radius: f64, chamfer: bool) -> Tree {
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
            Op::EdgeBlend {
                child: 2,
                radius,
                chamfer,
            },
        ),
    ]);
    Tree { nodes, root: 3 }
}

#[test]
fn fillet_rounds_every_edge_of_a_cube() {
    let evaluation = realize(&centered_cube_blend(2.0, false));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a filleted cube is not closed");

    let volume = signed_volume(mesh);
    assert!(
        volume < 8000.0,
        "a fillet did not remove material: {volume}"
    );
    assert!(
        volume > 16.0 * 16.0 * 16.0,
        "a radius-2 fillet removed too much: {volume}"
    );

    let (min, max) = bounds(mesh);
    for axis in 0..3 {
        assert!(
            min[axis] >= -10.0 - 1e-6 && max[axis] <= 10.0 + 1e-6,
            "axis {axis} escapes the original bounds: [{}, {}]",
            min[axis],
            max[axis]
        );
    }
}

#[test]
fn chamfer_cuts_every_corner_of_a_cube() {
    let evaluation = realize(&centered_cube_blend(2.0, true));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a chamfered cube is not closed");

    let volume = signed_volume(mesh);
    assert!(
        volume < 8000.0,
        "a chamfer did not remove material: {volume}"
    );

    let (min, max) = bounds(mesh);
    for axis in 0..3 {
        assert!(
            (min[axis] + 10.0).abs() < 1e-6 && (max[axis] - 10.0).abs() < 1e-6,
            "axis {axis} changed the bounding box: [{}, {}]",
            min[axis],
            max[axis]
        );
    }

    let corner_tetrahedra = 8.0 * 2.0 * 2.0 * 2.0 / 6.0;
    let removed = 8000.0 - volume;
    assert!(
        removed >= corner_tetrahedra - 1e-6,
        "only {removed} removed, expected at least {corner_tetrahedra}"
    );
}

#[test]
fn oversized_fillet_is_an_error() {
    let tree = centered_cube_blend(20.0, false);
    let result = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 });
    assert!(result.is_err(), "an oversized fillet should be rejected");
}

#[test]
fn non_positive_radius_is_an_error() {
    let result = kernel_host::realize_with(
        Backend::Occt,
        &centered_cube_blend(0.0, false),
        Tessellation { deg: 5.0 },
    );
    assert!(result.is_err(), "a zero radius should be rejected");
}
