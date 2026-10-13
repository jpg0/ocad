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

fn extent(mesh: &Mesh, axis: usize) -> (f64, f64) {
    mesh.vertices
        .iter()
        .map(|v| v[axis])
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        })
}

fn annulus(angle: f64) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [2.0, 10.0],
                center: false,
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [2.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::RotateExtrude {
                child: 2,
                angle,
                segments: 0,
            },
        ),
    ]);
    Tree { nodes, root: 3 }
}

const ANNULUS_VOLUME: f64 = 12.0 * 10.0 * PI;

#[test]
fn square_revolves_into_a_closed_annulus() {
    let evaluation = realize(&annulus(360.0));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty(), "the revolution is empty");
    assert!(is_closed(mesh), "a revolved square is not closed");
    let got = signed_volume(mesh);
    assert!(
        (got - ANNULUS_VOLUME).abs() / ANNULUS_VOLUME < 0.01,
        "volume {got} vs expected {ANNULUS_VOLUME}"
    );
}

#[test]
fn the_annulus_spans_its_radius_and_height() {
    let evaluation = realize(&annulus(360.0));
    let mesh = &evaluation.mesh;
    for axis in 0..2 {
        let (lo, hi) = extent(mesh, axis);
        assert!((lo + 4.0).abs() < 0.01, "axis {axis} low is {lo}");
        assert!((hi - 4.0).abs() < 0.01, "axis {axis} high is {hi}");
    }
    let (lo, hi) = extent(mesh, 2);
    assert!(lo.abs() < 1e-6, "low z is {lo}");
    assert!((hi - 10.0).abs() < 1e-6, "high z is {hi}");
}

#[test]
fn a_ninety_degree_revolution_is_a_quarter_of_the_annulus() {
    let evaluation = realize(&annulus(90.0));
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "a quarter-revolved square is not closed");
    let expected = ANNULUS_VOLUME / 4.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_full_or_non_positive_angle_revolves_all_the_way() {
    for angle in [0.0, -45.0, 360.0, 720.0] {
        let evaluation = realize(&annulus(angle));
        let mesh = &evaluation.mesh;
        assert!(is_closed(mesh), "angle {angle} is not closed");
        let got = signed_volume(mesh);
        assert!(
            (got - ANNULUS_VOLUME).abs() / ANNULUS_VOLUME < 0.01,
            "angle {angle} gave volume {got} vs expected {ANNULUS_VOLUME}"
        );
    }
}

#[test]
fn a_profile_crossing_the_axis_is_refused() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [4.0, 4.0],
                center: true,
            },
        ),
        (
            2,
            Op::RotateExtrude {
                child: 1,
                angle: 360.0,
                segments: 0,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    assert!(
        kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 }).is_err(),
        "a profile that crosses the Z axis must be refused"
    );
}

#[test]
fn a_profile_out_of_the_xy_plane_is_refused() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [2.0, 10.0],
                center: false,
            },
        ),
        (
            2,
            Op::Rotate {
                child: 1,
                angles: [90.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::RotateExtrude {
                child: 2,
                angle: 360.0,
                segments: 0,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 3 };
    assert!(
        kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 }).is_err(),
        "a profile outside the XY plane must be refused"
    );
}
