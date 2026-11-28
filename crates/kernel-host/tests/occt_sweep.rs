#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{
    Mesh, Op, Profile2D, SpineCurve, SweepCap, SweepSpine, Tessellation, Tree,
};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn sweep_tree(profile: Vec<[f64; 2]>, spine: Vec<[f64; 3]>, closed: bool, caps: SweepCap) -> Tree {
    let nodes = BTreeMap::from([(
        1,
        Op::Sweep {
            profile: Profile2D::Points(profile),
            spine: SweepSpine::Points(spine),
            closed,
            caps,
        },
    )]);
    Tree { nodes, root: 1 }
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
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    (lo, hi)
}

fn polygon(radius: f64, sides: usize) -> Vec<[f64; 2]> {
    (0..sides)
        .map(|i| {
            let a = std::f64::consts::TAU * (i as f64) / (sides as f64);
            [radius * a.cos(), radius * a.sin()]
        })
        .collect()
}

fn arc(radius: f64, from: f64, to: f64, points: usize) -> Vec<[f64; 3]> {
    (0..points)
        .map(|i| {
            let t = from + (to - from) * (i as f64) / ((points - 1) as f64);
            [radius * t.cos(), radius * t.sin(), 0.0]
        })
        .collect()
}

fn corpus_profile() -> Vec<[f64; 2]> {
    polygon(2.75, 60)
}

fn corpus_spine() -> Vec<[f64; 3]> {
    arc(13.5, 0.0, std::f64::consts::PI, 30)
}

fn failure(tree: &Tree) -> String {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 })
        .expect_err("expected the sweep to be refused")
        .to_string()
}

#[test]
fn a_square_swept_along_a_straight_spine_is_a_closed_box() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Flat,
    );
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a capped sweep is not closed");
    let expected = 10.0 * 10.0 * 20.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-6,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_square_swept_along_a_straight_spine_spans_both_ends() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Flat,
    );
    let mesh = &realize(&tree).mesh;
    let (lo, hi) = bounds(mesh);
    assert!((lo[2]).abs() < 1e-6, "the sweep starts at z {}", lo[2]);
    assert!((hi[2] - 20.0).abs() < 1e-6, "the sweep ends at z {}", hi[2]);
    assert!((hi[0] - lo[0] - 10.0).abs() < 1e-6);
    assert!((hi[1] - lo[1] - 10.0).abs() < 1e-6);
}

#[test]
fn a_circle_swept_along_a_curved_spine_is_closed_and_non_empty() {
    let tree = sweep_tree(corpus_profile(), corpus_spine(), false, SweepCap::Flat);
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a capped curved sweep is not closed");
    let area = 0.5 * 60.0 * 2.75 * 2.75 * (std::f64::consts::TAU / 60.0).sin();
    let spine = corpus_spine();
    let length: f64 = (0..spine.len() - 1)
        .map(|i| {
            let a = spine[i];
            let b = spine[i + 1];
            ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt()
        })
        .sum();
    let expected = area * length;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_curved_sweep_matches_openscad_flat_caps() {
    let tree = sweep_tree(corpus_profile(), corpus_spine(), false, SweepCap::Flat);
    let mesh = &realize(&tree).mesh;
    let (lo, hi) = bounds(mesh);
    assert!((lo[0] + 16.25).abs() < 0.01, "min x is {}", lo[0]);
    assert!((hi[0] - 16.25).abs() < 0.01, "max x is {}", hi[0]);
    assert!((lo[1] + 0.0009).abs() < 0.01, "min y is {}", lo[1]);
    assert!((hi[1] - 16.2262).abs() < 0.05, "max y is {}", hi[1]);
    assert!((lo[2] + 2.75).abs() < 1e-6, "min z is {}", lo[2]);
    assert!((hi[2] - 2.75).abs() < 1e-6, "max z is {}", hi[2]);
    let openscad = 1003.8188;
    let got = signed_volume(mesh);
    assert!(
        (got - openscad).abs() / openscad < 0.01,
        "volume {got} vs OpenSCAD's {openscad}"
    );
}

#[test]
fn a_curved_sweep_matches_openscad_rounded_caps() {
    let tree = sweep_tree(
        corpus_profile(),
        corpus_spine(),
        false,
        SweepCap::Rounded(1.0),
    );
    let mesh = &realize(&tree).mesh;
    assert!(is_closed(mesh), "a rounded-cap sweep is not closed");
    let (lo, hi) = bounds(mesh);
    assert!((lo[0] + 16.25).abs() < 0.01, "min x is {}", lo[0]);
    assert!((hi[0] - 16.25).abs() < 0.01, "max x is {}", hi[0]);
    assert!((lo[1] + 1.0006).abs() < 0.01, "min y is {}", lo[1]);
    assert!((hi[1] - 16.2262).abs() < 0.05, "max y is {}", hi[1]);
    assert!((lo[2] + 2.75).abs() < 1e-6, "min z is {}", lo[2]);
    assert!((hi[2] - 2.75).abs() < 1e-6, "max z is {}", hi[2]);
    let openscad = 1044.3903;
    let got = signed_volume(mesh);
    assert!(
        (got - openscad).abs() / openscad < 0.01,
        "volume {got} vs OpenSCAD's {openscad}"
    );
}

#[test]
fn a_straight_sweep_matches_openscad_rounded_caps() {
    let tree = sweep_tree(
        vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Rounded(1.0),
    );
    let mesh = &realize(&tree).mesh;
    assert!(is_closed(mesh));
    let (lo, hi) = bounds(mesh);
    assert!((lo[2] + 1.0).abs() < 1e-6, "the cap starts at z {}", lo[2]);
    assert!((hi[2] - 21.0).abs() < 1e-6, "the cap ends at z {}", hi[2]);
    let openscad = 2183.4788;
    let got = signed_volume(mesh);
    assert!(
        (got - openscad).abs() / openscad < 0.001,
        "volume {got} vs OpenSCAD's {openscad}"
    );
}

#[test]
fn a_rounded_cap_is_taller_than_a_flat_one() {
    let flat = realize(&sweep_tree(
        corpus_profile(),
        corpus_spine(),
        false,
        SweepCap::Flat,
    ))
    .mesh;
    let rounded = realize(&sweep_tree(
        corpus_profile(),
        corpus_spine(),
        false,
        SweepCap::Rounded(1.0),
    ))
    .mesh;
    let flat_bounds = bounds(&flat);
    let rounded_bounds = bounds(&rounded);
    assert!((rounded_bounds.0[1] - flat_bounds.0[1] + 1.0).abs() < 0.05);
    assert!(signed_volume(&rounded) > signed_volume(&flat));
}

#[test]
fn caps_none_leaves_the_sweep_open() {
    let capped = realize(&sweep_tree(
        corpus_profile(),
        corpus_spine(),
        false,
        SweepCap::Flat,
    ))
    .mesh;
    let open = realize(&sweep_tree(
        corpus_profile(),
        corpus_spine(),
        false,
        SweepCap::None,
    ))
    .mesh;
    assert!(is_closed(&capped), "a capped sweep is not closed");
    assert!(!is_closed(&open), "an uncapped sweep is closed");
    assert!(open.triangles.len() < capped.triangles.len());
}

#[test]
fn a_repeated_spine_point_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        vec![
            [0.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
        ],
        false,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("spine"), "{message}");
    assert!(message.contains("index"), "{message}");
}

#[test]
fn a_spine_that_crosses_itself_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        vec![
            [0.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [10.0, 0.0, 0.0],
            [0.0, 10.0, 0.0],
        ],
        false,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("spine"), "{message}");
    assert!(message.contains("crosses itself"), "{message}");
}

#[test]
fn a_spine_that_doubles_back_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [3.0, 0.0, 0.0]],
        false,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("spine"), "{message}");
    assert!(
        message.contains("doubles back") || message.contains("visits the point"),
        "{message}"
    );
}

#[test]
fn a_closed_sweep_with_caps_is_refused_by_name() {
    let tree = sweep_tree(
        polygon(2.0, 12),
        arc(10.0, 0.0, std::f64::consts::PI, 20),
        true,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("closed"), "{message}");
    assert!(message.contains("caps"), "{message}");
}

#[test]
fn a_closed_spine_sweep_is_closed_without_caps() {
    let tree = sweep_tree(
        polygon(1.0, 16),
        arc(6.0, 0.0, std::f64::consts::TAU, 40),
        true,
        SweepCap::None,
    );
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a closed-spine sweep is not closed");
}

#[test]
fn a_two_point_profile_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("profile"), "{message}");
    assert!(message.contains("three points"), "{message}");
}

#[test]
fn a_flat_profile_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Flat,
    );
    let message = failure(&tree);
    assert!(message.contains("profile"), "{message}");
    assert!(message.contains("area"), "{message}");
}

#[test]
fn a_rounded_cap_on_a_concave_profile_is_refused_by_name() {
    let tree = sweep_tree(
        vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [5.0, 3.0],
            [0.0, 10.0],
        ],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Rounded(1.0),
    );
    let message = failure(&tree);
    assert!(message.contains("convex"), "{message}");
    assert!(message.contains("profile"), "{message}");
}

#[test]
fn a_rounded_cap_taller_than_the_profile_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Rounded(1.5),
    );
    let message = failure(&tree);
    assert!(message.contains("cap"), "{message}");
    assert!(message.contains("profile"), "{message}");
}

#[test]
fn a_rounded_cap_of_zero_height_is_refused_by_name() {
    let tree = sweep_tree(
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
        vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]],
        false,
        SweepCap::Rounded(0.0),
    );
    let message = failure(&tree);
    assert!(message.contains("cap"), "{message}");
    assert!(message.contains("height"), "{message}");
}

#[test]
fn a_node_circle_profile_swept_along_an_arc_spine_is_closed_and_matches_torus_volume() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 2.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::Sweep {
                profile: Profile2D::Node(1),
                spine: SweepSpine::Curve(SpineCurve::Arc {
                    start: [10.0, 0.0, 0.0],
                    mid: [0.0, 10.0, 0.0],
                    end: [-10.0, 0.0, 0.0],
                }),
                closed: false,
                caps: SweepCap::Flat,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh));
    let expected = std::f64::consts::PI * 2.0 * 2.0 * std::f64::consts::PI * 10.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.02,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_node_circle_profile_swept_along_a_circle_spine_is_a_closed_torus() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 1.5,
                segments: 0,
            },
        ),
        (
            2,
            Op::Sweep {
                profile: Profile2D::Node(1),
                spine: SweepSpine::Curve(SpineCurve::Circle {
                    center: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    radius: 8.0,
                }),
                closed: true,
                caps: SweepCap::None,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh));
    let expected = 2.0 * std::f64::consts::PI * std::f64::consts::PI * 8.0 * 1.5 * 1.5;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.02,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_node_square_profile_with_rounded_caps_uses_fillet_caps() {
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
            Op::Sweep {
                profile: Profile2D::Node(1),
                spine: SweepSpine::Points(vec![[0.0, 0.0, 0.0], [0.0, 0.0, 20.0]]),
                closed: false,
                caps: SweepCap::Rounded(1.0),
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let mesh = &realize(&tree).mesh;
    assert!(is_closed(mesh));
    let (lo, hi) = bounds(mesh);
    assert!((lo[2] + 1.0).abs() < 1e-4, "min z {}", lo[2]);
    assert!((hi[2] - 21.0).abs() < 1e-4, "max z {}", hi[2]);
    let got = signed_volume(mesh);
    assert!(got > 2150.0 && got < 2200.0, "volume {got}");
}

#[test]
fn a_bspline_spine_sweep_is_closed_and_smooth() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 1.5,
                segments: 0,
            },
        ),
        (
            2,
            Op::Sweep {
                profile: Profile2D::Node(1),
                spine: SweepSpine::Curve(SpineCurve::BSpline {
                    points: vec![
                        [0.0, 0.0, 0.0],
                        [5.0, 4.0, 3.0],
                        [10.0, 0.0, 8.0],
                        [15.0, -4.0, 12.0],
                    ],
                }),
                closed: false,
                caps: SweepCap::Flat,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let mesh = &realize(&tree).mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh));
    assert!(signed_volume(mesh) > 100.0);
}

#[test]
fn a_node_circle_profile_swept_along_an_arc_with_rounded_caps_matches_openscad() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 2.75,
                segments: 60,
            },
        ),
        (
            2,
            Op::Sweep {
                profile: Profile2D::Node(1),
                spine: SweepSpine::Curve(SpineCurve::Arc {
                    start: [13.5, 0.0, 0.0],
                    mid: [0.0, 13.5, 0.0],
                    end: [-13.5, 0.0, 0.0],
                }),
                closed: false,
                caps: SweepCap::Rounded(1.0),
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let mesh = &realize(&tree).mesh;
    assert!(is_closed(mesh), "a rounded-cap arc sweep is not closed");
    let openscad = 1044.3903;
    let got = signed_volume(mesh);
    assert!(
        (got - openscad).abs() / openscad < 0.01,
        "volume {got} vs OpenSCAD's {openscad}"
    );
}
