#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, NodeId, Op, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(60);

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

fn clamshell_nodes() -> BTreeMap<NodeId, Op> {
    BTreeMap::from([
        (
            1,
            Op::Sphere {
                radius: 35.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::Sphere {
                radius: 17.5,
                segments: 0,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [0.0, 0.0, 147.5],
            },
        ),
        (4, Op::Union { left: 1, right: 3 }),
        (5, Op::Hull { child: 4 }),
        (
            6,
            Op::Sphere {
                radius: 15.0,
                segments: 0,
            },
        ),
        (
            7,
            Op::Translate {
                child: 6,
                offset: [0.0, 25.0, -35.0],
            },
        ),
        (
            8,
            Op::Sphere {
                radius: 33.0,
                segments: 0,
            },
        ),
        (
            9,
            Op::Sphere {
                radius: 15.5,
                segments: 0,
            },
        ),
        (
            10,
            Op::Translate {
                child: 9,
                offset: [0.0, 0.0, 145.5],
            },
        ),
        (11, Op::Union { left: 8, right: 10 }),
        (12, Op::Hull { child: 11 }),
        (13, Op::Union { left: 7, right: 12 }),
    ])
}

#[test]
fn cube_minus_cylinder_stays_analytic_and_closed() {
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
    let evaluation = realize(&Tree { nodes, root: 4 });
    let mesh = &evaluation.mesh;

    assert!(!mesh.triangles.is_empty(), "the bore is empty");
    assert!(is_closed(mesh), "the bored cube is not closed");
    let expected = 8000.0 - PI * 25.0 * 20.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "volume {got} differs from analytic {expected}"
    );
    assert_eq!(evaluation.fidelity.as_str(), "analytic");
    assert!(evaluation.degradations.is_empty());
}

#[test]
fn near_coincident_hull_cut_removes_the_nested_hull() {
    let nodes = clamshell_nodes();
    let started = Instant::now();
    let outer = realize(&Tree {
        nodes: nodes.clone(),
        root: 5,
    });
    let inner = realize(&Tree {
        nodes: nodes.clone(),
        root: 12,
    });
    let mut nodes = nodes;
    nodes.insert(100, Op::Difference { left: 5, right: 12 });
    let cut = realize(&Tree { nodes, root: 100 });
    let elapsed = started.elapsed();

    assert!(
        !cut.mesh.triangles.is_empty(),
        "the near-coincident cut is empty"
    );
    assert!(
        is_closed(&cut.mesh),
        "the near-coincident cut is not closed"
    );
    let expected = signed_volume(&outer.mesh) - signed_volume(&inner.mesh);
    let got = signed_volume(&cut.mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "shell volume {got} differs from {expected}"
    );
    assert_eq!(cut.fidelity.as_str(), "analytic");
    assert!(
        elapsed < BUDGET,
        "the near-coincident cut took {elapsed:?}, over the {BUDGET:?} budget"
    );
}

#[test]
fn a_boolean_that_leaves_nothing_is_refused_loudly() {
    let mut nodes = clamshell_nodes();
    nodes.insert(100, Op::Difference { left: 5, right: 5 });
    let started = Instant::now();
    let result = kernel_host::realize_with(
        Backend::Occt,
        &Tree { nodes, root: 100 },
        Tessellation { deg: 5.0 },
    );
    let elapsed = started.elapsed();

    let message = result
        .expect_err("an empty boolean result must not come back as an analytic evaluation")
        .to_string();
    assert!(
        message.contains("difference"),
        "the refusal does not name the operation: {message}"
    );
    assert!(
        message.contains("no faces"),
        "the refusal does not say the result is empty: {message}"
    );
    assert!(
        elapsed < BUDGET,
        "the refusal took {elapsed:?}, over the {BUDGET:?} budget"
    );
}

#[test]
#[ignore = "OCCT 7.8 needs minutes to give up on the clamshell cut; run with --ignored to confirm the refusal"]
fn the_clamshell_cut_is_refused_rather_than_silently_empty() {
    let mut nodes = clamshell_nodes();
    nodes.insert(100, Op::Difference { left: 5, right: 13 });
    let started = Instant::now();
    let result = kernel_host::realize_with(
        Backend::Occt,
        &Tree { nodes, root: 100 },
        Tessellation { deg: 5.0 },
    );
    let elapsed = started.elapsed();

    let message = result
        .expect_err("the clamshell cut must not come back as an analytic evaluation")
        .to_string();
    assert!(
        message.contains("difference of nodes 5 and 13"),
        "the refusal does not locate the operation: {message}"
    );
    assert!(
        elapsed < Duration::from_secs(600),
        "the refusal took {elapsed:?}"
    );
}
