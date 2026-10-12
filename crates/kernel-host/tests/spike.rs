//! End-to-end check of the boundary ADR-0002/0005 describe: a Geometry tree
//! with a primitive, a transform and a boolean realizes to a mesh whose volume
//! matches the analytic answer, whose surface is closed, and which reports
//! *analytic* fidelity (no silent degradation).
//!
//! This is the regression guard for ADR-0002/0004/0005.

use kernel_host::geometry::{Mesh, Op, Tree};
use kernel_host::realize::{realize, segments_for, to_mesh};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use vcad_ir::CsgOp;

/// Cube (20³) moved so a +Z cylinder bores fully through it.
///
/// Anchors, per ADR-0006 / `docs/geometry-tree.md`: `Cube` is corner-at-origin
/// and `Cylinder` spans `z ∈ [0, height]`, so the cube is translated to be
/// xy-centred while the 40-tall cylinder covers its `z ∈ [0, 20]` span.
fn cube_minus_cylinder() -> Tree {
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
                offset: [-10.0, -10.0, 0.0],
            },
        ),
        (
            3,
            Op::Cylinder {
                radius: 5.0,
                height: 40.0,
                segments: 0,
            },
        ),
        (
            4,
            Op::Difference {
                left: 2,
                right: 3,
            },
        ),
    ]);
    Tree { nodes, root: 4 }
}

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
fn cube_minus_cylinder_bore_is_correct_closed_and_analytic() {
    let evaluation = realize(&cube_minus_cylinder()).expect("realize");
    let mesh = to_mesh(&evaluation.solid.to_mesh(segments_for(15.0)));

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

    // The whole point of ADR-0005's fidelity field: a clean result must be
    // reported as such, so a *degraded* one is distinguishable.
    assert_eq!(
        evaluation.fidelity(),
        "analytic",
        "boolean silently degraded: {:?}",
        evaluation.degradations
    );
    assert!(evaluation.degradations.is_empty());
}

#[test]
fn failed_boolean_is_an_error_not_a_dropped_cut() {
    // A Difference whose operands do not exist must fail loudly, not return the
    // target unchanged as the infallible `difference` would.
    let nodes = BTreeMap::from([
        (1, Op::Cube { size: [1.0, 1.0, 1.0] }),
        (2, Op::Difference { left: 1, right: 99 }),
    ]);
    let tree = Tree { nodes, root: 2 };
    assert!(realize(&tree).is_err(), "a dangling operand must error");
}

#[test]
fn subset_mirrors_vcad_ir_vocabulary() {
    // The declared subset is only honest if it maps onto the real CsgOp
    // variants; a rename or shape change upstream should fail here.
    assert!(matches!(
        Op::Cube { size: [1.0, 2.0, 3.0] }.to_csg_op(),
        CsgOp::Cube { .. }
    ));
    assert!(matches!(
        Op::Cylinder { radius: 1.0, height: 2.0, segments: 0 }.to_csg_op(),
        CsgOp::Cylinder { .. }
    ));
    assert!(matches!(
        Op::Sphere { radius: 1.0, segments: 0 }.to_csg_op(),
        CsgOp::Sphere { .. }
    ));
    for op in [
        Op::Union { left: 1, right: 2 },
        Op::Difference { left: 1, right: 2 },
        Op::Intersection { left: 1, right: 2 },
    ] {
        assert!(matches!(
            op.to_csg_op(),
            CsgOp::Union { .. } | CsgOp::Difference { .. } | CsgOp::Intersection { .. }
        ));
    }
    assert!(matches!(
        Op::Translate { child: 1, offset: [1.0, 2.0, 3.0] }.to_csg_op(),
        CsgOp::Translate { .. }
    ));
    assert!(matches!(
        Op::Rotate { child: 1, angles: [0.0, 0.0, 45.0] }.to_csg_op(),
        CsgOp::Rotate { .. }
    ));
    assert!(matches!(
        Op::Scale { child: 1, factor: [1.0, 1.0, 2.0] }.to_csg_op(),
        CsgOp::Scale { .. }
    ));
}
