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

fn assert_bounds(mesh: &Mesh, expected_min: [f64; 3], expected_max: [f64; 3]) {
    let (min, max) = bounds(mesh);
    for axis in 0..3 {
        assert!(
            (min[axis] - expected_min[axis]).abs() < 1e-6,
            "min {axis} is {} not {}",
            min[axis],
            expected_min[axis]
        );
        assert!(
            (max[axis] - expected_max[axis]).abs() < 1e-6,
            "max {axis} is {} not {}",
            max[axis],
            expected_max[axis]
        );
    }
}

fn assert_volume(mesh: &Mesh, expected: f64, tolerance: f64) {
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected.abs() < tolerance,
        "volume {got} vs expected {expected}"
    );
}

fn extrusion(
    child: Op,
    height: f64,
    center: bool,
    twist: f64,
    scale: [f64; 2],
    slices: u32,
) -> Tree {
    let nodes = BTreeMap::from([
        (1, child),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height,
                center,
                twist,
                scale,
                slices,
            },
        ),
    ]);
    Tree { nodes, root: 2 }
}

fn pair(child: Op, height: f64, scale: [f64; 2]) -> Tree {
    extrusion(child, height, false, 0.0, scale, 0)
}

fn square(size: [f64; 2], center: bool) -> Op {
    Op::Square { size, center }
}

fn refusal(tree: &Tree) -> String {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 })
        .expect_err("this extrusion must be refused")
        .to_string()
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
                scale: [1.0, 1.0],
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
                scale: [1.0, 1.0],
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
                scale: [1.0, 1.0],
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
fn circle_with_at_most_eight_segments_is_a_polygon() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 5.0,
                segments: 8,
            },
        ),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 20.0,
                center: false,
                twist: 0.0,
                scale: [1.0, 1.0],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    let expected = 2.0 * 2.0_f64.sqrt() * 25.0 * 20.0;
    assert!((signed_volume(mesh) - expected).abs() < 1e-6);
}

#[test]
fn circle_above_eight_segments_stays_analytic() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Circle {
                radius: 5.0,
                segments: 9,
            },
        ),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 20.0,
                center: false,
                twist: 0.0,
                scale: [1.0, 1.0],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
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
                scale: [1.0, 1.0],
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

#[test]
fn scaled_extrusion_matches_openscad() {
    let tree = extrusion(square([4.0, 4.0], false), 10.0, false, 0.0, [0.5, 0.5], 0);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "a scaled extrusion is not closed");
    assert_bounds(mesh, [0.0, 0.0, 0.0], [4.0, 4.0, 10.0]);
    let expected = 10.0 / 3.0 * (16.0 + 4.0 + 8.0);
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn scaled_extrusion_scales_about_the_origin() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [4.0, 4.0],
                center: false,
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [10.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::LinearExtrude {
                child: 2,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [0.5, 0.5],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 3 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [5.0, 0.0, 0.0], [14.0, 4.0, 10.0]);
    let expected = 10.0 / 3.0 * (16.0 + 4.0 + 8.0);
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_unit_scale_is_the_plain_prism() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [4.0, 4.0],
                center: false,
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [10.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::LinearExtrude {
                child: 2,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [1.0, 1.0],
                slices: 5,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 3 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [10.0, 0.0, 0.0], [14.0, 4.0, 10.0]);
    let expected = 16.0 * 10.0;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_scaled_extrusion_carries_its_hole() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Square {
                size: [10.0, 10.0],
                center: false,
            },
        ),
        (
            2,
            Op::Square {
                size: [4.0, 4.0],
                center: false,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [3.0, 3.0, 0.0],
            },
        ),
        (4, Op::Difference { left: 1, right: 3 }),
        (
            5,
            Op::LinearExtrude {
                child: 4,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [0.5, 0.5],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 5 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    let expected = 10.0 / 3.0 * (100.0 + 25.0 + 50.0) - 10.0 / 3.0 * (16.0 + 4.0 + 8.0);
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_scaled_extrusion_can_be_centered() {
    let tree = extrusion(square([20.0, 6.0], false), 10.0, true, 0.0, [0.9, 0.9], 0);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, -5.0], [20.0, 6.0, 5.0]);
    let expected = 10.0 / 3.0 * (120.0 + 97.2 + 108.0);
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "volume {got} vs expected {expected}"
    );
}

#[test]
fn a_per_axis_scale_matches_openscad() {
    let tree = pair(square([4.0, 4.0], false), 10.0, [0.5, 1.0]);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "a per-axis scaled extrusion is not closed");
    assert_bounds(mesh, [0.0, 0.0, 0.0], [4.0, 4.0, 10.0]);
    assert_volume(mesh, 120.0, 1e-9);
}

#[test]
fn a_per_axis_scale_is_about_the_origin() {
    let nodes = BTreeMap::from([
        (1, square([4.0, 4.0], false)),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [10.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::LinearExtrude {
                child: 2,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [0.5, 1.0],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 3 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [5.0, 0.0, 0.0], [14.0, 4.0, 10.0]);
    assert_volume(mesh, 120.0, 1e-9);
}

#[test]
fn a_per_axis_scale_carries_its_hole() {
    let nodes = BTreeMap::from([
        (1, square([10.0, 10.0], false)),
        (2, square([4.0, 4.0], false)),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [3.0, 3.0, 0.0],
            },
        ),
        (4, Op::Difference { left: 1, right: 3 }),
        (
            5,
            Op::LinearExtrude {
                child: 4,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [0.5, 1.0],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 5 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    assert_volume(mesh, 630.0, 1e-9);
}

#[test]
fn a_per_axis_scale_can_be_centered() {
    let tree = extrusion(square([4.0, 4.0], false), 10.0, true, 0.0, [0.5, 1.5], 0);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, -5.0], [4.0, 6.0, 5.0]);
    assert_volume(mesh, 440.0 / 3.0, 1e-9);
}

#[test]
fn a_per_axis_scale_carries_a_curved_section() {
    let tree = pair(
        Op::Circle {
            radius: 5.0,
            segments: 0,
        },
        10.0,
        [0.5, 1.0],
    );
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_volume(mesh, PI * 25.0 * 10.0 * 0.75, 0.01);
}

#[test]
fn a_zero_component_collapses_a_curved_section_to_a_line() {
    let tree = pair(
        Op::Circle {
            radius: 5.0,
            segments: 0,
        },
        10.0,
        [0.5, 0.0],
    );
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_volume(mesh, PI * 25.0 * 10.0 * (0.25 + 0.5 / 3.0), 0.01);
}

#[test]
fn a_zero_component_collapses_the_top_to_a_line() {
    let tree = pair(square([4.0, 4.0], false), 10.0, [0.5, 0.0]);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "a collapsed extrusion is not closed");
    assert_bounds(mesh, [0.0, 0.0, 0.0], [4.0, 4.0, 10.0]);
    assert_volume(mesh, 200.0 / 3.0, 1e-9);
}

#[test]
fn a_negative_component_is_clamped_to_zero() {
    let tree = pair(square([4.0, 4.0], false), 10.0, [-1.0, 1.0]);
    let evaluation = realize(&tree);
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, 0.0], [4.0, 4.0, 10.0]);
    assert_volume(mesh, 80.0, 1e-9);
}

#[test]
fn a_both_axes_zero_scale_is_refused() {
    let tree = pair(square([4.0, 4.0], false), 10.0, [0.0, 0.0]);
    let error = refusal(&tree);
    assert!(
        error.contains("collapses the section to a point"),
        "{error}"
    );
}

#[test]
fn a_both_axes_negative_scale_is_refused() {
    let tree = pair(square([4.0, 4.0], false), 10.0, [-0.5, -0.5]);
    let error = refusal(&tree);
    assert!(
        error.contains("collapses the section to a point"),
        "{error}"
    );
}

#[test]
fn a_per_axis_zero_hole_collapses_with_the_section() {
    let nodes = BTreeMap::from([
        (1, square([10.0, 10.0], false)),
        (2, square([4.0, 4.0], false)),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [3.0, 3.0, 0.0],
            },
        ),
        (4, Op::Difference { left: 1, right: 3 }),
        (
            5,
            Op::LinearExtrude {
                child: 4,
                height: 10.0,
                center: false,
                twist: 0.0,
                scale: [0.5, 0.0],
                slices: 0,
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 5 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    let outer = 10.0 * 10.0 * (1.0 + 0.25 + 0.0);
    let inner = 4.0 * 4.0 * (1.0 + 0.25 + 0.0);
    assert_volume(mesh, 10.0 / 3.0 * (outer - inner), 1e-9);
}

#[test]
fn a_twist_is_refused() {
    let tree = extrusion(square([4.0, 4.0], false), 10.0, false, 90.0, [1.0, 1.0], 8);
    let error = refusal(&tree);
    assert!(
        error.contains("does not implement linear_extrude() twist"),
        "{error}"
    );
}

#[test]
fn a_twisted_per_axis_scale_is_refused() {
    let tree = extrusion(square([4.0, 4.0], false), 10.0, false, 90.0, [0.5, 1.0], 8);
    let error = refusal(&tree);
    assert!(
        error.contains("does not implement linear_extrude() twist"),
        "{error}"
    );
}

#[test]
fn the_magnifica_v4_ledge_taper_matches_openscad() {
    let nodes = BTreeMap::from([
        (1, square([87.5, 95.0], false)),
        (
            2,
            Op::LinearExtrude {
                child: 1,
                height: 3.0,
                center: false,
                twist: 0.0,
                scale: [1.0, 1.0],
                slices: 0,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [0.0, 0.0, 7.0],
            },
        ),
        (4, square([87.52, 95.02], false)),
        (
            5,
            Op::LinearExtrude {
                child: 4,
                height: 3.02,
                center: false,
                twist: 0.0,
                scale: [81.48 / 87.52, 88.98 / 95.02],
                slices: 0,
            },
        ),
        (
            6,
            Op::Translate {
                child: 5,
                offset: [0.0, 0.0, 6.99],
            },
        ),
        (7, Op::Difference { left: 3, right: 6 }),
        (
            8,
            Op::Translate {
                child: 7,
                offset: [51.75, 134.5, 0.0],
            },
        ),
    ]);
    let evaluation = realize(&Tree { nodes, root: 8 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh));
    assert_bounds(mesh, [51.75, 134.5, 7.0], [139.25, 229.5, 10.0]);
    assert_volume(mesh, 1606.5, 1e-9);
}
