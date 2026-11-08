#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Op, Tessellation, Tree};
use std::collections::{BTreeMap, BTreeSet};

fn holed_plate() -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [40.0, 40.0, 4.0],
            },
        ),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [-20.0, -20.0, 0.0],
            },
        ),
        (
            3,
            Op::Cylinder {
                radius: 1.0,
                height: 8.0,
                segments: 0,
            },
        ),
        (
            4,
            Op::Translate {
                child: 3,
                offset: [0.0, 0.0, -2.0],
            },
        ),
        (
            5,
            Op::Difference {
                left: 2,
                right: 4,
            },
        ),
    ]);
    Tree { nodes, root: 5 }
}

fn rim_vertices(deg: f64) -> usize {
    let evaluation =
        kernel_host::realize_with(Backend::Occt, &holed_plate(), Tessellation { deg })
            .expect("realize");
    let mut unique = BTreeSet::new();
    for vertex in &evaluation.mesh.vertices {
        if (vertex[2] - 4.0).abs() > 1e-6 {
            continue;
        }
        let radius = (vertex[0] * vertex[0] + vertex[1] * vertex[1]).sqrt();
        if (radius - 1.0).abs() > 0.02 {
            continue;
        }
        unique.insert((
            (vertex[0] * 1e6).round() as i64,
            (vertex[1] * 1e6).round() as i64,
        ));
    }
    unique.len()
}

#[test]
fn deg_controls_the_hole_rim_density() {
    let at_fifteen = rim_vertices(15.0);
    assert!(
        at_fifteen >= 24,
        "deg 15 put {at_fifteen} vertices around a 1 mm hole rim, expected at least 24"
    );
    let at_five = rim_vertices(5.0);
    assert!(
        at_five >= 72,
        "deg 5 put {at_five} vertices around a 1 mm hole rim, expected at least 72"
    );
}
