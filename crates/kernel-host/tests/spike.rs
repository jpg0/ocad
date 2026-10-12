//! End-to-end check of the one case the spike exists to prove: a Geometry tree
//! with a primitive, a transform and a boolean realizes to a mesh whose volume
//! matches the analytic answer and whose surface is closed.
//!
//! This is the regression guard for ADR-0002/ADR-0004: if the boundary or the
//! vendored kernel breaks, this fails.

use kernel_host::geometry::Mesh;
use kernel_host::realize::{realize, segments_for, to_mesh};
use kernel_host::geometry::Node;
use std::collections::HashMap;
use std::f64::consts::PI;

/// Signed volume via the divergence theorem (sum of signed tetrahedra).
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

/// A closed surface has every edge shared an even number of times.
fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    edges.values().all(|c| c % 2 == 0)
}

#[test]
fn cube_minus_cylinder_bore_is_correct_and_closed() {
    // 20^3 cube repositioned so the +Z cylinder (z in [0,40]) bores fully
    // through the z in [0,20] cube. See docs/geometry-tree.md "Anchoring".
    let tree = Node::Difference {
        base: Box::new(Node::Translate {
            by: [-10.0, -10.0, 0.0],
            child: Box::new(Node::Cube {
                size: [20.0, 20.0, 20.0],
            }),
        }),
        subtract: vec![Node::Cylinder {
            radius: 5.0,
            height: 40.0,
        }],
    };

    let solid = realize(&tree).expect("realize");
    let mesh = to_mesh(&solid.to_mesh(segments_for(15.0)));

    assert!(!mesh.triangles.is_empty(), "kernel produced an empty mesh");

    let expected = 8000.0 - PI * 25.0 * 20.0;
    let got = signed_volume(&mesh);
    let error = (got - expected).abs() / expected;
    assert!(
        error < 0.01,
        "volume {got:.3} differs from analytic {expected:.3} by {:.3}%",
        error * 100.0
    );

    assert!(is_closed(&mesh), "mesh surface is not closed");
}
