use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use kernel_host::kernel::Evaluation;
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn realize(tree: &Tree) -> Evaluation {
    kernel_host::realize(tree, Tessellation { deg: 15.0 }).expect("realize")
}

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
        (4, Op::Difference { left: 2, right: 3 }),
    ]);
    Tree { nodes, root: 4 }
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
fn cube_minus_cylinder_bore_is_correct_closed_and_analytic() {
    let evaluation = realize(&cube_minus_cylinder());
    let mesh = &evaluation.mesh;

    assert!(!mesh.triangles.is_empty(), "kernel produced an empty mesh");

    let expected = 8000.0 - PI * 25.0 * 20.0;
    let got = signed_volume(mesh);
    let error = (got - expected).abs() / expected;
    assert!(
        error < 0.01,
        "volume {got:.3} differs from analytic {expected:.3} by {:.3}%",
        error * 100.0
    );

    assert!(is_closed(mesh), "mesh surface is not closed");

    assert_eq!(
        evaluation.fidelity.as_str(),
        "analytic",
        "boolean silently degraded: {:?}",
        evaluation.degradations
    );
    assert!(evaluation.degradations.is_empty());
}

#[test]
fn failed_boolean_is_an_error_not_a_dropped_cut() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [1.0, 1.0, 1.0],
            },
        ),
        (2, Op::Difference { left: 1, right: 99 }),
    ]);
    let tree = Tree { nodes, root: 2 };
    assert!(
        kernel_host::realize(&tree, Tessellation { deg: 15.0 }).is_err(),
        "a dangling operand must error"
    );
}

#[cfg(feature = "vcad")]
#[test]
fn subset_mirrors_vcad_ir_vocabulary() {
    use vcad_ir::CsgOp;

    let cube = Op::Cube {
        size: [1.0, 2.0, 3.0],
    };
    assert!(matches!(cube.to_csg_op(), Some(CsgOp::Cube { .. })));

    let cylinder = Op::Cylinder {
        radius: 1.0,
        height: 2.0,
        segments: 0,
    };
    assert!(matches!(cylinder.to_csg_op(), Some(CsgOp::Cylinder { .. })));

    let sphere = Op::Sphere {
        radius: 1.0,
        segments: 0,
    };
    assert!(matches!(sphere.to_csg_op(), Some(CsgOp::Sphere { .. })));

    for op in [
        Op::Union { left: 1, right: 2 },
        Op::Difference { left: 1, right: 2 },
        Op::Intersection { left: 1, right: 2 },
    ] {
        assert!(matches!(
            op.to_csg_op(),
            Some(CsgOp::Union { .. } | CsgOp::Difference { .. } | CsgOp::Intersection { .. })
        ));
    }

    let translate = Op::Translate {
        child: 1,
        offset: [1.0, 2.0, 3.0],
    };
    assert!(matches!(translate.to_csg_op(), Some(CsgOp::Translate { .. })));

    let rotate = Op::Rotate {
        child: 1,
        angles: [0.0, 0.0, 45.0],
    };
    assert!(matches!(rotate.to_csg_op(), Some(CsgOp::Rotate { .. })));

    let scale = Op::Scale {
        child: 1,
        factor: [1.0, 1.0, 2.0],
    };
    assert!(matches!(scale.to_csg_op(), Some(CsgOp::Scale { .. })));

    let square = Op::Square {
        size: [1.0, 1.0],
        center: false,
    };
    assert!(matches!(square.to_csg_op(), None));
    assert!(matches!(Op::Hull { child: 1 }.to_csg_op(), None));
}

fn max_radius_at(mesh: &Mesh, z: f64) -> f64 {
    mesh.vertices
        .iter()
        .filter(|v| (v[2] - z).abs() < 0.5)
        .map(|v| (v[0] * v[0] + v[1] * v[1]).sqrt())
        .fold(0.0, f64::max)
}

#[test]
fn widening_cone_keeps_its_bottom_and_top_radii() {
    let tree = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::Cone {
                radius_bottom: 2.0,
                radius_top: 10.0,
                height: 10.0,
                segments: 0,
            },
        )]),
        root: 1,
    };
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    let bottom = max_radius_at(mesh, 0.0);
    let top = max_radius_at(mesh, 10.0);
    assert!(
        (bottom - 2.0).abs() < 0.5,
        "bottom radius is {bottom}, want 2"
    );
    assert!((top - 10.0).abs() < 0.5, "top radius is {top}, want 10");
}

#[test]
fn zero_bottom_radius_cone_is_correct_and_closed() {
    let tree = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::Cone {
                radius_bottom: 0.0,
                radius_top: 5.0,
                height: 10.0,
                segments: 0,
            },
        )]),
        root: 1,
    };
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    let expected = PI * 25.0 * 10.0 / 3.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.02,
        "volume {got:.3} differs from analytic {expected:.3}"
    );
    assert!(is_closed(mesh), "cone mesh is not closed");
    assert!((max_radius_at(mesh, 10.0) - 5.0).abs() < 0.5);
}
