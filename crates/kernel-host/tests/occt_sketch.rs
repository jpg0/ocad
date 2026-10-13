#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;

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

#[test]
fn square_extrudes_to_a_closed_box() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [20.0, 10.0],
                center: false,
            },
        ),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 5.0,
                center: false,
                twist: 0.0,
                scale: 1.0,
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "an extruded square is not closed");
    let expected = 20.0 * 10.0 * 5.0;
    assert!((signed_volume(mesh) - expected).abs() / expected < 1e-6);
}

#[test]
fn centered_square_extrudes_about_the_origin() {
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
            Op::LinearExtrude {
                child: 1,
                height: 4.0,
                center: true,
                twist: 0.0,
                scale: 1.0,
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    let zs: Vec<f64> = mesh.vertices.iter().map(|v| v[2]).collect();
    let lo = zs.iter().cloned().fold(f64::INFINITY, f64::min);
    let hi = zs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    assert!((lo + 2.0).abs() < 1e-6, "low z is {lo}");
    assert!((hi - 2.0).abs() < 1e-6, "high z is {hi}");
}

#[test]
fn circle_extrudes_to_a_cylinder_volume() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 5.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 20.0,
                center: false,
                twist: 0.0,
                scale: 1.0,
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "an extruded circle is not closed");
    let expected = PI * 25.0 * 20.0;
    assert!((signed_volume(mesh) - expected).abs() / expected < 0.01);
}

#[test]
fn sketch_can_be_differenced_by_a_solid() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [20.0, 20.0],
                center: true,
            },
        ),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 5.0,
                center: false,
                twist: 0.0,
                scale: 1.0,
                slices: 0,
            },
        ),
        (
            3,
            Op::Cylinder {
                radius: 3.0,
                height: 20.0,
                segments: 0,
            },
        ),
        (4, Op::Difference { left: 2, right: 3 }),
    ]);
    let evaluation = realize(&Tree { nodes, root: 4 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    let expected = 20.0 * 20.0 * 5.0 - PI * 9.0 * 5.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "volume {got} vs expected {expected}"
    );
}
