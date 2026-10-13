#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn extent(mesh: &Mesh) -> [f64; 3] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
}

fn centre(mesh: &Mesh) -> [f64; 3] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ]
}

fn centered_cube_resize(size: [f64; 3], auto: [bool; 3]) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [10.0, 10.0, 10.0],
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [-5.0, -5.0, -5.0],
            },
        ),
        (
            3,
            Op::Resize {
                child: 2,
                size,
                auto,
            },
        ),
    ]);
    Tree { nodes, root: 3 }
}

#[test]
fn auto_axes_follow_the_fixed_factor() {
    let tree = centered_cube_resize([20.0, 1.0, 1.0], [false, true, true]);
    let evaluation = realize(&tree);
    let got = extent(&evaluation.mesh);
    for (axis, value) in got.iter().enumerate() {
        assert!(
            (value - 20.0).abs() < 1e-6,
            "axis {axis} extent is {value}, expected 20"
        );
    }
    let middle = centre(&evaluation.mesh);
    for (axis, value) in middle.iter().enumerate() {
        assert!(
            value.abs() < 1e-6,
            "axis {axis} centre is {value}, expected 0"
        );
    }
}

#[test]
fn auto_axis_uses_the_geometric_mean_of_fixed_factors() {
    let tree = centered_cube_resize([20.0, 5.0, 1.0], [false, false, true]);
    let evaluation = realize(&tree);
    let got = extent(&evaluation.mesh);
    for (axis, value, expected) in [(0, got[0], 20.0), (1, got[1], 5.0), (2, got[2], 10.0)] {
        assert!(
            (value - expected).abs() < 1e-6,
            "axis {axis} extent is {value}, expected {expected}"
        );
    }
}

#[test]
fn explicit_axes_are_exact_and_centred() {
    let tree = centered_cube_resize([20.0, 5.0, 1.0], [false, false, false]);
    let evaluation = realize(&tree);
    let got = extent(&evaluation.mesh);
    for (axis, value, expected) in [(0, got[0], 20.0), (1, got[1], 5.0), (2, got[2], 1.0)] {
        assert!(
            (value - expected).abs() < 1e-6,
            "axis {axis} extent is {value}, expected {expected}"
        );
    }
    let middle = centre(&evaluation.mesh);
    for (axis, value) in middle.iter().enumerate() {
        assert!(
            value.abs() < 1e-6,
            "axis {axis} centre is {value}, expected 0"
        );
    }
}
