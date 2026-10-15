use std::f64::consts::SQRT_2;

use kernel_host::geometry::{Op, Tree};
use scad_import::{tree, Diag, Phase};

fn shape(src: &str) -> scad_import::Shape {
    scad_import::import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn root_tree(src: &str) -> Tree {
    tree::to_tree(&shape(src))
}

fn op(t: &Tree, id: u64) -> Op {
    t.nodes
        .get(&id)
        .cloned()
        .unwrap_or_else(|| panic!("the tree has no node {id}"))
}

fn root_op(src: &str) -> Op {
    let t = root_tree(src);
    op(&t, t.root)
}

fn circle(t: &Tree, id: u64) -> (f64, u32) {
    match op(t, id) {
        Op::Circle { radius, segments } => (radius, segments),
        other => panic!("expected a Circle, got {other:?}"),
    }
}

fn diag(src: &str) -> Diag {
    match scad_import::import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn polygon(src: &str) -> Vec<[f64; 2]> {
    polygon_at(&root_tree(src), root_tree(src).root)
}

fn polygon_at(t: &Tree, id: u64) -> Vec<[f64; 2]> {
    match op(t, id) {
        Op::Polygon { points } => points,
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

fn assert_path(got: &[[f64; 2]], want: &[[f64; 2]]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g[0] - w[0]).abs() < 1e-9 && (g[1] - w[1]).abs() < 1e-9,
            "point {i}: {g:?} != {w:?} in {got:?}"
        );
    }
}

#[test]
fn rect_is_a_centered_square_of_the_given_size() {
    match root_op("rect([10, 20]);") {
        Op::Square { size, center } => {
            assert_eq!(size, [10.0, 20.0]);
            assert!(center, "BOSL2's rect() is centered");
        }
        other => panic!("expected a Square, got {other:?}"),
    }
    let j = json("rect([10, 20]);");
    assert!(j.contains(r#""type":"Square","size":[10.0,20.0]"#), "{j}");
    assert!(!j.contains("Translate"), "{j}");

    match root_op("rect(5);") {
        Op::Square { size, .. } => assert_eq!(size, [5.0, 5.0]),
        other => panic!("expected a Square, got {other:?}"),
    }
    match root_op("rect();") {
        Op::Square { size, .. } => assert_eq!(size, [1.0, 1.0]),
        other => panic!("expected a Square, got {other:?}"),
    }
    match root_op("rect([10, 20], center=false);") {
        Op::Square { size, center } => {
            assert_eq!(size, [10.0, 20.0]);
            assert!(!center);
        }
        other => panic!("expected a Square, got {other:?}"),
    }
}

#[test]
fn rect_anchor_translates_by_minus_the_anchor_times_the_half_size() {
    let t = root_tree("rect([10, 20], anchor=[0, -1]);");
    match op(&t, t.root) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [0.0, 10.0, 0.0]);
            match op(&t, child) {
                Op::Square { size, center } => {
                    assert_eq!(size, [10.0, 20.0]);
                    assert!(center);
                }
                other => panic!("expected a Square, got {other:?}"),
            }
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 20], anchor=[-1, 1]);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => assert_eq!(offset, [5.0, -10.0, 0.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 20], anchor=[0, 0]);");
    assert!(
        matches!(op(&t, t.root), Op::Square { .. }),
        "a centered anchor needs no translate"
    );
}

#[test]
fn rect_spin_rotates_about_z_after_the_anchor() {
    let t = root_tree("rect([10, 20], anchor=[0, -1], spin=30);");
    match op(&t, t.root) {
        Op::Rotate { child, angles } => {
            assert_eq!(angles, [0.0, 0.0, 30.0]);
            match op(&t, child) {
                Op::Translate { offset, .. } => assert_eq!(offset, [0.0, 10.0, 0.0]),
                other => panic!("expected a Translate, got {other:?}"),
            }
        }
        other => panic!("expected a Rotate, got {other:?}"),
    }
}

#[test]
fn rect_passes_children_through_in_its_own_frame() {
    let j = json("translate([0, 0, 0]) rect([10, 10]) circle(r=1);");
    assert!(j.contains(r#""type":"Union""#), "{j}");
    assert!(j.contains(r#""type":"Square""#), "{j}");
    assert!(j.contains(r#""type":"Circle""#), "{j}");
}

#[test]
fn rect_refuses_unknown_anchors_lengths_and_arguments() {
    let d = diag("rect(10, anchor=[0.5, 0]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("rect(10, anchor=BOTTOM);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("rect(10, anchor=[0, 0, 1]);");
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("rect(10, rounding=-2);");
    assert!(d.message.contains("rounding"), "{}", d.message);

    let d = diag("rect(10, chamfer=-2);");
    assert!(d.message.contains("chamfer"), "{}", d.message);

    let d = diag("rect(10, fillet=2);");
    assert!(d.message.contains("fillet"), "{}", d.message);

    let d = diag("rect([0, 10]);");
    assert!(d.message.contains("size"), "{}", d.message);
}

#[test]
fn rect_rounds_the_corners_with_bosl2s_own_point_list() {
    assert_path(
        &polygon("rect([10, 10], rounding=1);"),
        &[
            [5.0, -4.0],
            [4.0, -5.0],
            [-4.0, -5.0],
            [-5.0, -4.0],
            [-5.0, 4.0],
            [-4.0, 5.0],
            [4.0, 5.0],
            [5.0, 4.0],
        ],
    );
    assert_path(
        &polygon("rect([10, 20], rounding=[1, 0, 0, 1]);"),
        &[
            [5.0, -9.0],
            [4.0, -10.0],
            [-5.0, -10.0],
            [-5.0, 10.0],
            [4.0, 10.0],
            [5.0, 9.0],
        ],
    );
    assert_path(
        &polygon("rect([10, 20], rounding=[0, 0, 5, 0]);"),
        &[
            [5.0, -10.0],
            [0.0, -10.0],
            [-1.913417161825, -9.619397662556],
            [-3.535533905933, -8.535533905933],
            [-4.619397662556, -6.913417161825],
            [-5.0, -5.0],
            [-5.0, 10.0],
            [5.0, 10.0],
        ],
    );
    assert_path(
        &polygon("rect([10, 10], rounding=2, $fn=16);"),
        &[
            [5.0, -3.0],
            [4.847759065023, -3.76536686473],
            [4.414213562373, -4.414213562373],
            [3.76536686473, -4.847759065023],
            [3.0, -5.0],
            [-3.0, -5.0],
            [-3.76536686473, -4.847759065023],
            [-4.414213562373, -4.414213562373],
            [-4.847759065023, -3.76536686473],
            [-5.0, -3.0],
            [-5.0, 3.0],
            [-4.847759065023, 3.76536686473],
            [-4.414213562373, 4.414213562373],
            [-3.76536686473, 4.847759065023],
            [-3.0, 5.0],
            [3.0, 5.0],
            [3.76536686473, 4.847759065023],
            [4.414213562373, 4.414213562373],
            [4.847759065023, 3.76536686473],
            [5.0, 3.0],
        ],
    );
    assert_path(
        &polygon("rect([4, 4], rounding=2);"),
        &[
            [2.0, 0.0],
            [SQRT_2, -SQRT_2],
            [0.0, -2.0],
            [-SQRT_2, -SQRT_2],
            [-2.0, 0.0],
            [-SQRT_2, SQRT_2],
            [0.0, 2.0],
            [SQRT_2, SQRT_2],
        ],
    );
}

#[test]
fn rect_chamfers_the_corners_with_bosl2s_own_point_list() {
    assert_path(
        &polygon("rect([10, 10], chamfer=1);"),
        &[
            [5.0, -4.0],
            [4.0, -5.0],
            [-4.0, -5.0],
            [-5.0, -4.0],
            [-5.0, 4.0],
            [-4.0, 5.0],
            [4.0, 5.0],
            [5.0, 4.0],
        ],
    );
    assert_path(
        &polygon("rect([10, 10], chamfer=[1, 2, 3, 4]);"),
        &[
            [5.0, -1.0],
            [1.0, -5.0],
            [-2.0, -5.0],
            [-5.0, -2.0],
            [-5.0, 3.0],
            [-3.0, 5.0],
            [4.0, 5.0],
            [5.0, 4.0],
        ],
    );
}

#[test]
fn rect_selects_a_rounding_or_chamfer_at_each_corner() {
    assert_path(
        &polygon("rect([10, 10], rounding=[1, 0, 2, 0], chamfer=[0, 1, 0, 2]);"),
        &[
            [5.0, -3.0],
            [3.0, -5.0],
            [-3.0, -5.0],
            [-4.414213562373, -4.414213562373],
            [-5.0, -3.0],
            [-5.0, 4.0],
            [-4.0, 5.0],
            [4.0, 5.0],
            [5.0, 4.0],
        ],
    );
    let mixed =
        polygon("rect([40, 30], rounding=[5, 0, 10, 0], chamfer=[0, 8, 0, 15], $fa=1, $fs=1);");
    assert_eq!(mixed.len(), 30, "{mixed:?}");
    assert_path(
        &mixed[..5],
        &[
            [20.0, 0.0],
            [5.0, -15.0],
            [-10.0, -15.0],
            [-10.980171403296, -14.951847266722],
            [-11.950903220161, -14.807852804032],
        ],
    );
    assert_path(
        &mixed[22..],
        &[
            [15.975451610081, 14.903926402016],
            [16.913417161825, 14.619397662556],
            [17.777851165098, 14.157348061513],
            [18.535533905933, 13.535533905933],
            [19.157348061513, 12.777851165098],
            [19.619397662556, 11.913417161825],
            [19.903926402016, 10.975451610081],
            [20.0, 10.0],
        ],
    );
    let deep = polygon("rect([10, 10], rounding=[6, 0, 0, 0]);");
    assert_eq!(deep.len(), 9, "{deep:?}");
    assert_path(&deep[..3], &[[5.0, -5.0], [-5.0, -5.0], [-5.0, 5.0]]);
}

#[test]
fn rect_samples_rounded_corners_with_the_general_settings() {
    assert_eq!(polygon("rect([10, 10], rounding=1);").len(), 8);
    assert_eq!(polygon("rect([10, 10], rounding=1, $fn=3);").len(), 8);
    assert_eq!(polygon("rect([10, 10], rounding=1, $fn=6);").len(), 12);
    assert_eq!(polygon("rect([10, 10], rounding=2, $fn=16);").len(), 20);
    assert_eq!(polygon("$fn = 16; rect([10, 10], rounding=2);").len(), 20);
    assert_eq!(polygon("rect([10, 10], rounding=1, $fs=0.5);").len(), 16);
    assert_eq!(polygon("rect([10, 10], rounding=1, $fa=30);").len(), 8);
    assert_path(
        &polygon("rect([10, 10], rounding=2, $fa=1, $fs=1);"),
        &[
            [5.0, -3.0],
            [4.732050807569, -4.0],
            [4.0, -4.732050807569],
            [3.0, -5.0],
            [-3.0, -5.0],
            [-4.0, -4.732050807569],
            [-4.732050807569, -4.0],
            [-5.0, -3.0],
            [-5.0, 3.0],
            [-4.732050807569, 4.0],
            [-4.0, 4.732050807569],
            [-3.0, 5.0],
            [3.0, 5.0],
            [4.0, 4.732050807569],
            [4.732050807569, 4.0],
            [5.0, 3.0],
        ],
    );
}

#[test]
fn rect_places_a_rounded_path_by_its_anchor_and_atype() {
    let t = root_tree("rect([10, 10], rounding=1, anchor=[1, 1]);");
    match op(&t, t.root) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [-5.0, -5.0, 0.0]);
            assert_eq!(polygon_at(&t, child).len(), 8);
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 10], rounding=1, atype=\"perim\", anchor=[1, 1]);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => assert_eq!(offset, [-4.5, -4.5, 0.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 10], chamfer=[1, 2, 3, 4], atype=\"perim\", anchor=[1, 1]);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => assert_eq!(offset, [-4.5, -4.5, 0.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 10], rounding=2, atype=\"perim\", anchor=[1, 1], $fn=16);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => {
            assert_eq!(offset, [-4.414213562373095, -4.414213562373095, 0.0])
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 20], rounding=[0, 0, 5, 0], atype=\"perim\", anchor=[-1, -1]);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => {
            assert_eq!(offset, [3.5355339059327378, 8.535533905932738, 0.0])
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 10], rounding=1, atype=\"perim\", anchor=[1, 0]);");
    match op(&t, t.root) {
        Op::Translate { offset, .. } => assert_eq!(offset, [-5.0, 0.0, 0.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }

    let t = root_tree("rect([10, 10], rounding=1, anchor=[1, 1], spin=45);");
    match op(&t, t.root) {
        Op::Rotate { child, angles } => {
            assert_eq!(angles, [0.0, 0.0, 45.0]);
            match op(&t, child) {
                Op::Translate { offset, .. } => assert_eq!(offset, [-5.0, -5.0, 0.0]),
                other => panic!("expected a Translate, got {other:?}"),
            }
        }
        other => panic!("expected a Rotate, got {other:?}"),
    }

    let j = json("rect([10, 10], rounding=1) circle(r=1);");
    assert!(j.contains(r#""type":"Union""#), "{j}");
    assert!(j.contains(r#""type":"Polygon""#), "{j}");
    assert!(j.contains(r#""type":"Circle""#), "{j}");
}

#[test]
fn rect_center_false_places_the_rounded_path_between_the_origin_and_size() {
    let t = root_tree("rect([10, 10], rounding=1, center=false);");
    match op(&t, t.root) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [5.0, 5.0, 0.0]);
            assert_path(
                &polygon_at(&t, child),
                &[
                    [5.0, -4.0],
                    [4.0, -5.0],
                    [-4.0, -5.0],
                    [-5.0, -4.0],
                    [-5.0, 4.0],
                    [-4.0, 5.0],
                    [4.0, 5.0],
                    [5.0, 4.0],
                ],
            );
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let d = diag("rect([10, 10], rounding=1, center=false, anchor=[0, -1]);");
    assert!(d.message.contains("anchor"), "{}", d.message);
}

#[test]
fn rect_refuses_what_bosl2_rejects() {
    let d = diag("rect([10, 10], rounding=6);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("width"), "{}", d.message);

    let d = diag("rect([20, 10], rounding=[6, 0, 0, 6]);");
    assert!(d.message.contains("height"), "{}", d.message);

    let d = diag("rect([10, 10], rounding=1, chamfer=1);");
    assert!(
        d.message
            .contains("Cannot specify chamfer and rounding at the same corner"),
        "{}",
        d.message
    );

    let d = diag("rect([10, 10], rounding=[1, 0, 0]);");
    assert!(d.message.contains("four-entry"), "{}", d.message);

    let d = diag("rect([10, 10], rounding=[1, 2, 3, 4, 5]);");
    assert!(d.message.contains("5 entries"), "{}", d.message);

    let d = diag("rect([10, 10], rounding=1, edges=[TOP]);");
    assert!(d.message.contains("edges"), "{}", d.message);
    assert!(
        d.message.contains("[X+Y+, X-Y+, X-Y-, X+Y-]"),
        "{}",
        d.message
    );

    let d = diag("rect([10, 10], rounding=1, except=[0, -1, 0]);");
    assert!(d.message.contains("except"), "{}", d.message);

    let d = diag("rect([10, 10], rounding=1, corner_flip=true);");
    assert!(d.message.contains("corner_flip"), "{}", d.message);

    let d = diag("rect([10, 10], rounding=1, atype=\"edge\");");
    assert!(d.message.contains("atype"), "{}", d.message);
}

#[test]
fn ring_is_the_difference_of_two_circles() {
    let t = root_tree("ring(r1=5, r2=7);");
    match op(&t, t.root) {
        Op::Difference { left, right } => {
            assert_eq!(circle(&t, left), (7.0, 0));
            assert_eq!(circle(&t, right), (5.0, 0));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }

    let j = json("ring(r1=5, r2=7);");
    assert!(j.contains(r#""type":"Difference""#), "{j}");
    assert!(j.contains(r#""type":"Circle","radius":7.0"#), "{j}");
    assert!(j.contains(r#""type":"Circle","radius":5.0"#), "{j}");

    let t = root_tree("ring(d1=10, d2=16);");
    match op(&t, t.root) {
        Op::Difference { left, right } => {
            assert_eq!(circle(&t, left), (8.0, 0));
            assert_eq!(circle(&t, right), (5.0, 0));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }

    let t = root_tree("ring(id=10, od=16);");
    match op(&t, t.root) {
        Op::Difference { left, right } => {
            assert_eq!(circle(&t, left), (8.0, 0));
            assert_eq!(circle(&t, right), (5.0, 0));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }
}

#[test]
fn ring_takes_a_radius_plus_width_and_a_segment_count() {
    let t = root_tree("ring(r=5, ring_width=2);");
    match op(&t, t.root) {
        Op::Difference { left, right } => {
            assert_eq!(circle(&t, left), (7.0, 0));
            assert_eq!(circle(&t, right), (5.0, 0));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }

    let t = root_tree("ring(r1=5, r2=7, n=32);");
    match op(&t, t.root) {
        Op::Difference { left, right } => {
            assert_eq!(circle(&t, left), (7.0, 32));
            assert_eq!(circle(&t, right), (5.0, 32));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }

    let t = root_tree("$fn = 16; ring(r1=5, r2=7);");
    match op(&t, t.root) {
        Op::Difference { left, .. } => assert_eq!(circle(&t, left).1, 16),
        other => panic!("expected a Difference, got {other:?}"),
    }

    let t = root_tree("ring(r1=5, r2=7, spin=45);");
    assert!(matches!(op(&t, t.root), Op::Rotate { .. }));
}

#[test]
fn ring_refuses_what_it_cannot_build() {
    let d = diag("ring(r1=5, r2=7, full=false);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("full"), "{}", d.message);

    let d = diag("ring(r1=5, r2=7, start=45);");
    assert!(d.message.contains("start"), "{}", d.message);

    let d = diag("ring(points=[[0, 0], [3, 3], [5, 2]], ring_width=2);");
    assert!(d.message.contains("points"), "{}", d.message);

    let d = diag("ring(r1=5, r2=7, cp=[1, 1]);");
    assert!(d.message.contains("cp"), "{}", d.message);

    let d = diag("ring(r1=6);");
    assert!(d.message.contains("r1"), "{}", d.message);

    let d = diag("ring(r1=5, r2=7, bob=1);");
    assert!(d.message.contains("bob"), "{}", d.message);
}

#[test]
fn ring_angle_builds_a_partial_ring_as_one_polygon() {
    let points = polygon("ring(r=10, ring_width=-4, angle=90);");
    let radius = |p: &[f64; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt();
    assert_eq!(points.len(), 13, "{points:?}");
    assert_eq!(points.iter().filter(|p| radius(p) > 8.0).count(), 8);
    for p in &points {
        assert!(
            (radius(p) - 10.0).abs() < 1e-9 || (radius(p) - 6.0).abs() < 1e-9,
            "{p:?} is on neither edge of the ring"
        );
        let degrees = p[1].atan2(p[0]).to_degrees();
        assert!(
            (-1e-9..=90.0 + 1e-9).contains(&degrees),
            "{p:?} is outside the swept quarter"
        );
    }
    let xs: Vec<f64> = points.iter().map(|p| p[0]).collect();
    let ys: Vec<f64> = points.iter().map(|p| p[1]).collect();
    assert!((xs.iter().cloned().fold(f64::INFINITY, f64::min)).abs() < 1e-9);
    assert!((ys.iter().cloned().fold(f64::INFINITY, f64::min)).abs() < 1e-9);
    assert!((xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - 10.0).abs() < 1e-9);
    assert!((ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max) - 10.0).abs() < 1e-9);
}

#[test]
fn ring_angle_and_the_ring_function_build_the_same_points() {
    assert_eq!(
        json("ring(r=10, ring_width=-4, angle=90);"),
        json("polygon(ring(r=10, ring_width=-4, angle=90));")
    );
    assert_eq!(
        json("ring(r1=6, r2=10, angle=[30, 167]);"),
        json("polygon(ring(r1=6, r2=10, angle=[30, 167]));")
    );
}

#[test]
fn ring_angle_of_a_full_turn_is_the_full_ring() {
    let full = json("ring(r=10, ring_width=-4);");
    assert!(full.contains(r#""type":"Difference""#), "{full}");
    for src in [
        "ring(r=10, ring_width=-4, angle=360);",
        "ring(r=10, ring_width=-4, angle=[0, 360]);",
        "ring(r=10, ring_width=-4, angle=[10, 370]);",
        "ring(r=10, ring_width=-4, angle=360, full=false);",
    ] {
        assert_eq!(json(src), full, "{src}");
    }
}

#[test]
fn ring_angle_sweeps_from_start_and_follows_its_sign() {
    let points = polygon("ring(r=10, ring_width=-4, angle=90, start=45);");
    for p in &points {
        let degrees = p[1].atan2(p[0]).to_degrees();
        assert!(
            (44.999..=135.001).contains(&degrees),
            "{p:?} is outside the swept quarter"
        );
    }

    let points = polygon("ring(r=10, ring_width=-4, angle=[30, 167]);");
    for p in &points {
        let degrees = p[1].atan2(p[0]).to_degrees();
        assert!(
            (29.999..=167.001).contains(&degrees),
            "{p:?} is outside the swept arc"
        );
    }

    let points = polygon("ring(r=10, ring_width=-4, angle=-90);");
    let ys: Vec<f64> = points.iter().map(|p| p[1]).collect();
    assert!(ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max).abs() < 1e-9);
    assert!((ys.iter().cloned().fold(f64::INFINITY, f64::min) + 10.0).abs() < 1e-9);

    let points = polygon("ring(r=10, ring_width=4, angle=90);");
    let radius = |p: &[f64; 2]| (p[0] * p[0] + p[1] * p[1]).sqrt();
    assert!(points
        .iter()
        .all(|p| (radius(p) - 10.0).abs() < 1e-9 || (radius(p) - 14.0).abs() < 1e-9));

    let points = polygon("ring(r=10, ring_width=-4, angle=90, n=8);");
    assert_eq!(points.len(), 16);

    assert!(matches!(
        root_op("ring(r=10, ring_width=-4, angle=90, spin=90);"),
        Op::Rotate { .. }
    ));
}

#[test]
fn ring_angle_refuses_what_it_cannot_build() {
    let d = diag("ring(r=10, ring_width=-4, angle=0);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("non-zero"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=400);");
    assert!(d.message.contains("full turn"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=[0, 400]);");
    assert!(d.message.contains("full turn"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=[45, 135], start=45);");
    assert!(d.message.contains("start"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=90, cw=true);");
    assert!(d.message.contains("cw"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=90, anchor=[1, 1]);");
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=90, cp=[3, 4]);");
    assert!(d.message.contains("cp"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-10, angle=90);");
    assert!(d.message.contains("inner radius"), "{}", d.message);

    let d = diag("ring(r=10, ring_width=-4, angle=0.01);");
    assert!(d.message.contains("collinear"), "{}", d.message);
}

#[test]
fn ellipse_samples_the_boundary_as_a_polygon() {
    let points = polygon("ellipse([4, 2]);");
    assert!(points.len() > 5, "got {} points", points.len());
    for p in &points {
        let (x, y) = (p[0] / 4.0, p[1] / 2.0);
        assert!(
            (x * x + y * y - 1.0).abs() < 1e-9,
            "{p:?} is not on the ellipse"
        );
    }
    assert_eq!(json("ellipse([4, 2]);"), json("ellipse(r=[4, 2]);"));
    assert_eq!(json("ellipse([4, 2]);"), json("ellipse(d=[8, 4]);"));
    assert_eq!(json("ellipse([4, 2]);"), json("ellipse(rx=4, ry=2);"));
}

#[test]
fn ellipse_anchor_and_refusals() {
    let t = root_tree("ellipse([4, 2], anchor=[0, -1]);");
    match op(&t, t.root) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [0.0, 2.0, 0.0]);
            assert!(matches!(op(&t, child), Op::Polygon { .. }));
        }
        other => panic!("expected a Translate, got {other:?}"),
    }

    let d = diag("ellipse([4, 2], uniform=true);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("uniform"), "{}", d.message);

    let d = diag("ellipse([0, 2]);");
    assert!(d.message.contains("radii"), "{}", d.message);

    let d = diag("ellipse([4, 2], rx=4);");
    assert!(d.message.contains("rx"), "{}", d.message);
}

#[test]
fn round_corners_replaces_each_corner_with_an_arc() {
    let src = "round_corners(points=[[0, 0], [10, 0], [10, 10], [0, 10]], radius=1);";
    let points = polygon(src);
    assert_eq!(points.len(), 12, "{points:?}");
    for p in &points {
        assert!(
            p[0] >= -1e-9 && p[0] <= 10.0 + 1e-9 && p[1] >= -1e-9 && p[1] <= 10.0 + 1e-9,
            "{p:?} left the original outline"
        );
    }

    let many =
        polygon("$fn = 32; round_corners(points=[[0, 0], [10, 0], [10, 10], [0, 10]], radius=1);");
    assert_eq!(many.len(), 32);

    let cut = polygon("round_corners(points=[[0, 0], [10, 0], [10, 10], [0, 10]], cut=1);");
    assert!(cut.len() > 4, "{cut:?}");

    let chamfer = polygon(
        "round_corners(points=[[0, 0], [10, 0], [10, 10], [0, 10]], method=\"chamfer\", cut=1);",
    );
    assert_eq!(chamfer.len(), 8, "{chamfer:?}");

    assert_eq!(
        json("round_corners(points=[[0, 0], [10, 0], [10, 10], [0, 10]], radius=1);"),
        json("round_corners(path=[[0, 0], [10, 0], [10, 10], [0, 10]], radius=1);")
    );
}

#[test]
fn round_corners_leaves_an_open_paths_ends_alone() {
    let path = "[[0, 0], [10, 0], [10, 10], [0, 10]]";
    let open = polygon(&format!(
        "round_corners(points={path}, radius=1, closed=false);"
    ));
    assert!(open.first().is_some_and(|p| *p == [0.0, 0.0]), "{open:?}");
    assert!(open.last().is_some_and(|p| *p == [0.0, 10.0]), "{open:?}");
}

#[test]
fn round_corners_refuses_what_it_cannot_round() {
    let path = "[[0, 0], [10, 0], [10, 10], [0, 10]]";
    let d = diag(&format!("round_corners(points={path}, radius=6);"));
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("too big"), "{}", d.message);

    let d = diag(&format!(
        "round_corners(points={path}, method=\"smooth\", joint=1);"
    ));
    assert!(d.message.contains("smooth"), "{}", d.message);

    let d = diag(&format!("round_corners(points={path});"));
    assert!(d.message.contains("radius"), "{}", d.message);

    let d = diag(&format!("round_corners(points={path}, radius=1, cut=1);"));
    assert!(d.message.contains("one of"), "{}", d.message);

    let d = diag("round_corners(points=[[0, 0], [1, 1], [2, 2]], radius=1);");
    assert!(d.message.contains("turns back on itself"), "{}", d.message);
}

#[test]
fn arc_and_os_circle_are_refused_by_name() {
    let d = diag("arc(r=5, angle=[0, 90]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("arc()"), "{}", d.message);

    let d = diag("os_circle(r=2);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("os_circle()"), "{}", d.message);
}
