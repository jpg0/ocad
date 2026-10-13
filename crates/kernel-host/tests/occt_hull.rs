#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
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

fn boundary_is_closed(mesh: &Mesh) -> bool {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    let boundary: Vec<(u32, u32)> = edges
        .iter()
        .filter(|(_, count)| *count % 2 == 1)
        .map(|(edge, _)| *edge)
        .collect();
    if boundary.is_empty() {
        return false;
    }
    let mut degree: BTreeMap<u32, usize> = BTreeMap::new();
    for (a, b) in &boundary {
        *degree.entry(*a).or_default() += 1;
        *degree.entry(*b).or_default() += 1;
    }
    degree.len() == boundary.len() && degree.values().all(|d| *d == 2)
}

fn bounds(mesh: &Mesh, axis: usize) -> (f64, f64) {
    mesh.vertices
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), vertex| {
            (lo.min(vertex[axis]), hi.max(vertex[axis]))
        })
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

fn area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]))
        })
        .sum::<f64>()
        .abs()
}

fn two_circles_and_a_square() -> Tree {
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
            Op::Translate {
                child: 1,
                offset: [10.0, 0.0, 0.0],
            },
        ),
        (
            3,
            Op::Circle {
                radius: 2.0,
                segments: 0,
            },
        ),
        (
            4,
            Op::Square {
                size: [4.0, 4.0],
                center: true,
            },
        ),
        (
            5,
            Op::Translate {
                child: 4,
                offset: [20.0, 20.0, 0.0],
            },
        ),
        (6, Op::Union { left: 3, right: 5 }),
        (7, Op::Union { left: 6, right: 2 }),
        (8, Op::Hull { child: 7 }),
    ]);
    Tree { nodes, root: 8 }
}

#[test]
fn planar_hull_wraps_two_circles_and_a_square() {
    let evaluation = realize(&two_circles_and_a_square());
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(
        mesh.vertices.iter().all(|v| v[2].abs() <= 1e-6),
        "the hull of planar input is not planar"
    );
    assert!(
        boundary_is_closed(mesh),
        "the hull outline is not a closed loop"
    );

    let (x0, x1) = bounds(mesh, 0);
    let (y0, y1) = bounds(mesh, 1);
    assert!((x0 + 2.0).abs() < 0.05, "min x is {x0}");
    assert!((x1 - 22.0).abs() < 1e-6, "max x is {x1}");
    assert!((y0 + 2.0).abs() < 0.05, "min y is {y0}");
    assert!((y1 - 22.0).abs() < 1e-6, "max y is {y1}");

    let hull_area = area(mesh);
    let union_area = 2.0 * PI * 4.0 + 16.0;
    let box_area = (x1 - x0) * (y1 - y0);
    assert!(
        hull_area >= union_area,
        "hull area {hull_area} is below the union area {union_area}"
    );
    assert!(
        hull_area <= box_area,
        "hull area {hull_area} exceeds the bounding box area {box_area}"
    );
}

#[test]
fn planar_hull_of_two_disjoint_squares_is_their_convex_wrapper() {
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
            Op::Square {
                size: [2.0, 2.0],
                center: true,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [10.0, 0.0, 0.0],
            },
        ),
        (4, Op::Union { left: 1, right: 3 }),
        (5, Op::Hull { child: 4 }),
    ]);
    let evaluation = realize(&Tree { nodes, root: 5 });
    let mesh = &evaluation.mesh;
    assert!(boundary_is_closed(mesh));
    let (x0, x1) = bounds(mesh, 0);
    let (y0, y1) = bounds(mesh, 1);
    assert!((x0 + 2.0).abs() < 1e-6, "min x is {x0}");
    assert!((x1 - 11.0).abs() < 1e-6, "max x is {x1}");
    assert!((y0 + 2.0).abs() < 1e-6, "min y is {y0}");
    assert!((y1 - 2.0).abs() < 1e-6, "max y is {y1}");
    let hull_area = area(mesh);
    let union_area = 16.0 + 4.0;
    let box_area = (x1 - x0) * (y1 - y0);
    assert!(
        hull_area >= union_area,
        "hull area {hull_area} is too small"
    );
    assert!(hull_area <= box_area, "hull area {hull_area} is too large");
}

#[test]
fn solid_hull_of_a_cube_reproduces_the_cube() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [2.0, 2.0, 2.0],
            },
        ),
        (2, Op::Hull { child: 1 }),
    ]);
    let evaluation = realize(&Tree { nodes, root: 2 });
    let mesh = &evaluation.mesh;
    assert!(is_closed(mesh), "the hull of a cube is not closed");
    let volume = signed_volume(mesh);
    assert!((volume - 8.0).abs() < 1e-6, "volume is {volume}");
    for axis in 0..3 {
        let (lo, hi) = bounds(mesh, axis);
        assert!(lo.abs() < 1e-6, "axis {axis} low is {lo}");
        assert!((hi - 2.0).abs() < 1e-6, "axis {axis} high is {hi}");
    }
}

#[test]
fn hull_refuses_a_planar_shape_off_the_z0_plane() {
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
            Op::Rotate {
                child: 1,
                angles: [90.0, 0.0, 0.0],
            },
        ),
        (3, Op::Hull { child: 2 }),
    ]);
    let result = kernel_host::realize_with(
        Backend::Occt,
        &Tree { nodes, root: 3 },
        Tessellation { deg: 5.0 },
    );
    assert!(result.is_err(), "a tilted planar hull should be refused");
    let message = result.unwrap_err().to_string();
    assert!(
        message.contains("not implemented"),
        "unexpected error: {message}"
    );
}

fn two_spheres() -> Tree {
    let radius = 3.0;
    let nodes = BTreeMap::from([
        (
            1,
            Op::Sphere {
                radius,
                segments: 0,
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
            Op::Sphere {
                radius,
                segments: 0,
            },
        ),
        (4, Op::Union { left: 3, right: 2 }),
        (5, Op::Hull { child: 4 }),
    ]);
    Tree { nodes, root: 5 }
}

#[test]
fn solid_hull_of_two_spheres_is_a_closed_solid() {
    let evaluation = realize(&two_spheres());
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "the hull of two spheres is not closed");
    let volume = signed_volume(mesh);
    assert!(
        volume > 0.0,
        "the hull of two spheres is inside out: volume {volume}"
    );
    let (x0, x1) = bounds(mesh, 0);
    let (y0, y1) = bounds(mesh, 1);
    assert!((x0 + 3.0).abs() < 0.1, "min x is {x0}");
    assert!((x1 - 13.0).abs() < 0.1, "max x is {x1}");
    assert!((y0 + 3.0).abs() < 0.1, "min y is {y0}");
    assert!((y1 - 3.0).abs() < 0.1, "max y is {y1}");
}

#[test]
fn solid_hull_volume_matches_the_sampled_point_cloud() {
    let evaluation = realize(&two_spheres());
    let mesh = &evaluation.mesh;
    let hull_volume = signed_volume(mesh);
    let radius = 3.0;
    let distance = 10.0;
    let capsule_volume =
        PI * radius * radius * distance + 4.0 / 3.0 * PI * radius * radius * radius;
    let union_volume = 2.0 * (4.0 / 3.0 * PI * radius * radius * radius);
    assert!(
        hull_volume <= capsule_volume * 1.001,
        "hull volume {hull_volume} exceeds the analytic capsule {capsule_volume}"
    );
    assert!(
        hull_volume >= union_volume,
        "hull volume {hull_volume} is below the union volume {union_volume}"
    );
    assert!(
        (hull_volume - capsule_volume).abs() / capsule_volume < 0.02,
        "hull volume {hull_volume} is far from the analytic capsule {capsule_volume}"
    );
}
