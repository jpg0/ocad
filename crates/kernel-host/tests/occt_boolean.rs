#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, NodeId, OffsetJoin, Op, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::{Duration, Instant};

const BUDGET: Duration = Duration::from_secs(60);

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn mesh_area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cross = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / 2.0
        })
        .sum()
}

fn boundary_edge_count(mesh: &Mesh) -> usize {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    edges.values().filter(|count| **count == 1).count()
}

fn corners(mesh: &Mesh) -> Vec<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = mesh.vertices.iter().map(|v| [v[0], v[1]]).collect();
    points.sort_by(|a, b| a.partial_cmp(b).expect("finite corners"));
    points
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
fn an_empty_intersection_is_reported_and_the_rest_of_the_model_renders() {
    let tree = Tree {
        nodes: BTreeMap::from([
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
                    offset: [100.0, 0.0, 0.0],
                },
            ),
            (3, Op::Intersection { left: 1, right: 2 }),
            (4, Op::Union { left: 1, right: 3 }),
        ]),
        root: 4,
    };
    let evaluation = realize(&tree);

    assert!(
        !evaluation.mesh.triangles.is_empty(),
        "the operand the intersection does not touch has to render"
    );
    assert_eq!(
        evaluation.degradations.len(),
        1,
        "the empty intersection has to be reported once: {:?}",
        evaluation.degradations
    );
    let degradation = &evaluation.degradations[0];
    assert_eq!(degradation.kind, "empty-boolean");
    assert_eq!(degradation.op, "intersection");
    assert_eq!(degradation.node.as_deref(), Some("1/2"));
    assert!(
        !degradation.wrong_geometry,
        "an intersection that clips nothing is not wrong geometry"
    );
    assert!(
        degradation.message.contains("no faces"),
        "the report does not say what happened: {}",
        degradation.message
    );
}

#[test]
fn an_empty_intersection_at_the_root_is_an_evaluation_rather_than_a_refusal() {
    let tree = Tree {
        nodes: BTreeMap::from([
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
                    offset: [100.0, 0.0, 0.0],
                },
            ),
            (3, Op::Intersection { left: 1, right: 2 }),
        ]),
        root: 3,
    };
    let evaluation = realize(&tree);

    assert!(
        evaluation.mesh.triangles.is_empty(),
        "nothing overlaps, so there is nothing to mesh"
    );
    assert_eq!(
        evaluation.degradations.len(),
        1,
        "the empty result still has to be reported: {:?}",
        evaluation.degradations
    );
}

#[test]
fn an_empty_union_is_still_refused_loudly() {
    let mut nodes = BTreeMap::from([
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
                offset: [100.0, 0.0, 0.0],
            },
        ),
        (3, Op::Intersection { left: 1, right: 2 }),
    ]);
    nodes.insert(4, Op::Union { left: 3, right: 3 });
    let result = kernel_host::realize_with(
        Backend::Occt,
        &Tree { nodes, root: 4 },
        Tessellation { deg: 5.0 },
    );

    let message = result
        .expect_err("an empty union must not come back as an analytic evaluation")
        .to_string();
    assert!(
        message.contains("union"),
        "the refusal does not name the operation: {message}"
    );
    assert!(
        message.contains("no faces"),
        "the refusal does not say the result is empty: {message}"
    );
}

#[test]
fn the_clamshell_cut_removes_the_part_of_the_inner_hull_it_contains() {
    let mut nodes = clamshell_nodes();
    nodes.insert(100, Op::Difference { left: 5, right: 13 });
    nodes.insert(101, Op::Intersection { left: 5, right: 13 });
    let started = Instant::now();
    let outer = realize(&Tree {
        nodes: nodes.clone(),
        root: 5,
    });
    let common = realize(&Tree {
        nodes: nodes.clone(),
        root: 101,
    });
    let cut = realize(&Tree { nodes, root: 100 });
    let elapsed = started.elapsed();

    assert!(!cut.mesh.triangles.is_empty(), "the clamshell cut is empty");
    assert!(is_closed(&cut.mesh), "the clamshell cut is not closed");
    let outer_volume = signed_volume(&outer.mesh);
    let common_volume = signed_volume(&common.mesh);
    let got = signed_volume(&cut.mesh);
    let expected = outer_volume - common_volume;
    assert!(
        (got - expected).abs() / expected < 0.001,
        "the clamshell cut encloses {got}, not the {expected} of the {outer_volume} outer hull \
         minus the {common_volume} of the inner shape that lies inside it"
    );
    assert!(
        elapsed < BUDGET,
        "the clamshell cut took {elapsed:?}, over the {BUDGET:?} budget"
    );
}

fn two_squares(second: [f64; 3]) -> Tree {
    Tree {
        nodes: BTreeMap::from([
            (
                1,
                Op::Square {
                    size: [10.0, 10.0],
                    center: false,
                },
            ),
            (
                2,
                Op::Translate {
                    child: 1,
                    offset: second,
                },
            ),
            (3, Op::Union { left: 1, right: 2 }),
        ]),
        root: 3,
    }
}

#[test]
fn overlapping_coplanar_faces_fuse_into_one_face() {
    let mesh = realize(&two_squares([5.0, 5.0, 0.0])).mesh;

    let expected = 175.0;
    let got = mesh_area(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "the fused area is {got}, not the {expected} of the two 10x10 squares overlapping in a 5x5"
    );
    assert_eq!(
        mesh.vertices.len(),
        8,
        "a single L-shaped face has eight corners; {} vertices means OCCT left the boolean's \
         coplanar faces unmerged",
        mesh.vertices.len()
    );
    assert_eq!(
        mesh.triangles.len(),
        6,
        "an eight-corner face triangulates to exactly six triangles"
    );
    assert_eq!(
        boundary_edge_count(&mesh),
        8,
        "the fused face's outline is one eight-edge loop"
    );
    let expected_corners = [
        [0.0, 0.0],
        [0.0, 10.0],
        [5.0, 10.0],
        [5.0, 15.0],
        [10.0, 0.0],
        [10.0, 5.0],
        [15.0, 5.0],
        [15.0, 15.0],
    ];
    for corner in &corners(&mesh) {
        assert!(
            expected_corners
                .iter()
                .any(|c| (c[0] - corner[0]).abs() < 1e-9 && (c[1] - corner[1]).abs() < 1e-9),
            "corner {corner:?} is not on the fused outline, so the faces were not merged"
        );
    }
}

#[test]
fn abutting_coplanar_faces_fuse_into_one_rectangle() {
    let mesh = realize(&two_squares([10.0, 0.0, 0.0])).mesh;

    assert!(
        (mesh_area(&mesh) - 200.0).abs() < 1e-9,
        "the fused area is not the 200 of a 20x10 rectangle"
    );
    assert_eq!(
        mesh.vertices.len(),
        4,
        "a single 20x10 face has four corners; two unmerged 10x10 faces would leave six"
    );
    assert_eq!(
        mesh.triangles.len(),
        2,
        "a rectangle triangulates to exactly two triangles; four means the two squares stayed \
         separate faces"
    );
}

#[test]
fn a_solid_boolean_result_is_left_as_the_boolean_built_it() {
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
                offset: [5.0, 5.0, 0.0],
            },
        ),
        (3, Op::Union { left: 1, right: 2 }),
    ]);
    let mesh = realize(&Tree { nodes, root: 3 }).mesh;

    assert!(
        (signed_volume(&mesh) - 1750.0).abs() / 1750.0 < 1e-9,
        "the union of the overlapping cubes is not the 1750 of two 10-cubes sharing a 5x5x10 block"
    );
    assert_eq!(
        mesh.vertices.len(),
        20,
        "unifying same-domain faces is for coplanar results only; this solid came back with the \
         {} vertices the boolean itself produced, so the scoping held",
        mesh.vertices.len()
    );
    assert_eq!(mesh.triangles.len(), 36);
    assert!(
        is_closed(&mesh),
        "the solid union is not closed, so the scoping did not merely skip a repair"
    );
}

fn holed_region() -> BTreeMap<NodeId, Op> {
    BTreeMap::from([
        (
            1,
            Op::Square {
                size: [20.0, 35.0],
                center: false,
            },
        ),
        (
            2,
            Op::Circle {
                radius: 5.0,
                segments: 0,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [10.0, 17.5, 0.0],
            },
        ),
        (4, Op::Difference { left: 1, right: 3 }),
    ])
}

fn plate(
    nodes: &mut BTreeMap<NodeId, Op>,
    region: NodeId,
    delta: f64,
    z: f64,
    id: NodeId,
) -> NodeId {
    nodes.insert(
        id,
        Op::Offset {
            child: region,
            delta,
            segments: 0,
            join: OffsetJoin::Round,
        },
    );
    nodes.insert(
        id + 1,
        Op::LinearExtrude {
            child: id,
            height: 0.11,
            center: false,
            twist: 0.0,
            scale: [1.0, 1.0],
            slices: 0,
        },
    );
    nodes.insert(
        id + 2,
        Op::Translate {
            child: id + 1,
            offset: [0.0, 0.0, z],
        },
    );
    id + 2
}

#[test]
fn a_negative_offset_of_a_hole_does_not_poison_the_next_boolean() {
    let mut nodes = holed_region();
    let near = plate(&mut nodes, 4, -0.2, 0.1, 100);
    let far = plate(&mut nodes, 4, -0.2, 1.6, 200);
    nodes.insert(
        300,
        Op::Union {
            left: near,
            right: far,
        },
    );

    let fused = realize(&Tree { nodes, root: 300 }).mesh;
    assert!(
        is_closed(&fused),
        "the union of the two plates is not closed"
    );
    let expected = 2.0 * 65.478376;
    let got = signed_volume(&fused);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "two thin plates 1.5 apart fuse into {got}, not twice OpenSCAD's 65.478376 plate: a \
         negative offset of a region with a hole leaves the hole's seam vertex fuzzy over most of \
         the region, which makes the next boolean treat the plates' vertices as coincident and \
         collapse their union to a shell that encloses nothing"
    );

    let mut nodes = holed_region();
    let plate_id = plate(&mut nodes, 4, -0.2, 0.0, 100);
    nodes.insert(
        200,
        Op::Cube {
            size: [10.0, 10.0, 1.0],
        },
    );
    nodes.insert(
        201,
        Op::Intersection {
            left: plate_id,
            right: 200,
        },
    );

    let cut = realize(&Tree { nodes, root: 201 }).mesh;
    assert!(
        is_closed(&cut),
        "the intersection with the cube is not closed"
    );
    assert!(
        !cut.triangles.is_empty(),
        "the plate overlaps the cube, so the intersection cannot be empty"
    );
}

#[test]
fn the_poisoned_boolean_only_collapses_when_the_plates_are_close() {
    let mut nodes = holed_region();
    let first = plate(&mut nodes, 4, -0.2, 0.1, 100);
    let second = plate(&mut nodes, 4, -0.2, 200.1, 200);
    nodes.insert(
        300,
        Op::Union {
            left: first,
            right: second,
        },
    );

    let far = realize(&Tree { nodes, root: 300 }).mesh;
    assert!(is_closed(&far), "the far-apart union is not closed");
    let expected = 2.0 * 65.478376;
    let got = signed_volume(&far);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "the far-apart union is {got}, not twice OpenSCAD's 65.478376 plate"
    );

    let mut nodes = holed_region();
    let first = plate(&mut nodes, 4, 0.0, 0.1, 100);
    let second = plate(&mut nodes, 4, 0.0, 1.6, 200);
    nodes.insert(
        300,
        Op::Union {
            left: first,
            right: second,
        },
    );

    let unoffset = realize(&Tree { nodes, root: 300 }).mesh;
    assert!(is_closed(&unoffset), "the un-offset union is not closed");
    let expected = 2.0 * 68.580964;
    let got = signed_volume(&unoffset);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "the un-offset union is {got}, not twice OpenSCAD's 68.580964 plate"
    );
}

fn spout(bevel_cube_offset: [f64; 3]) -> Tree {
    Tree {
        nodes: BTreeMap::from([
            (
                60,
                Op::Cylinder {
                    radius: 7.0,
                    height: 35.0,
                    segments: 0,
                },
            ),
            (
                47,
                Op::Cylinder {
                    radius: 5.0,
                    height: 36.0,
                    segments: 0,
                },
            ),
            (
                61,
                Op::Cube {
                    size: [28.0, 14.0, 37.0],
                },
            ),
            (
                62,
                Op::Translate {
                    child: 61,
                    offset: [-14.0, 0.0, -1.0],
                },
            ),
            (
                63,
                Op::Union {
                    left: 47,
                    right: 62,
                },
            ),
            (
                64,
                Op::Cube {
                    size: [100.0, 100.0, 100.0],
                },
            ),
            (
                65,
                Op::Translate {
                    child: 64,
                    offset: bevel_cube_offset,
                },
            ),
            (
                66,
                Op::Rotate {
                    child: 65,
                    angles: [-45.0, 0.0, 0.0],
                },
            ),
            (
                67,
                Op::Translate {
                    child: 66,
                    offset: [0.0, 0.0, 24.0],
                },
            ),
            (
                68,
                Op::Union {
                    left: 63,
                    right: 67,
                },
            ),
            (
                69,
                Op::Difference {
                    left: 60,
                    right: 68,
                },
            ),
        ]),
        root: 69,
    }
}

#[test]
fn a_spout_bevel_cut_that_swallows_the_tube_is_refused() {
    let message = kernel_host::realize_with(
        Backend::Occt,
        &spout([-50.0, -50.0, -50.0]),
        Tessellation { deg: 5.0 },
    )
    .expect_err("the centred bevel cube encloses the whole tube, so the difference is empty")
    .to_string();
    assert!(
        message.contains("difference of nodes 60 and 68"),
        "the refusal does not locate the operation: {message}"
    );
    assert!(
        message.contains("no faces"),
        "the refusal does not say the result is empty: {message}"
    );
}

#[test]
fn the_anchored_spout_bevel_cut_matches_openscad() {
    let evaluation = realize(&spout([-50.0, -50.0, 0.0]));
    let mesh = &evaluation.mesh;

    assert!(is_closed(mesh), "the spout is not closed");
    let expected = 1047.159617;
    let got = signed_volume(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "the spout is {got}, not OpenSCAD's {expected} for \
         magnifica drip tray v2's spout() with the bevel cuboid anchored at BOTTOM"
    );
    assert_eq!(evaluation.fidelity.as_str(), "analytic");
}

fn plate_with_a_polyhedron_standing_on_it(bottom: f64) -> Tree {
    Tree {
        nodes: BTreeMap::from([
            (
                1,
                Op::Cube {
                    size: [10.0, 10.0, 2.0],
                },
            ),
            (
                2,
                Op::Polyhedron {
                    points: vec![
                        [8.0, 5.0, bottom],
                        [5.0, 8.0, bottom],
                        [2.0, 5.0, bottom],
                        [5.0, 2.0, bottom],
                        [8.0, 5.0, 4.0],
                        [5.0, 8.0, 4.0],
                        [2.0, 5.0, 4.0],
                        [5.0, 2.0, 4.0],
                    ],
                    faces: vec![
                        vec![3, 2, 1, 0],
                        vec![4, 5, 6, 7],
                        vec![0, 1, 5, 4],
                        vec![1, 2, 6, 5],
                        vec![2, 3, 7, 6],
                        vec![3, 0, 4, 7],
                    ],
                },
            ),
            (3, Op::Union { left: 1, right: 2 }),
        ]),
        root: 3,
    }
}

#[test]
fn a_union_of_a_coplanar_polyhedron_keeps_its_volume() {
    let mesh = realize(&plate_with_a_polyhedron_standing_on_it(2.0)).mesh;

    assert!(is_closed(&mesh), "the coplanar union is not closed");
    let expected = 236.0;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "the union of a 10x10x2 plate and an 18-area polyhedron standing exactly on its top face \
         is {got}, not the {expected} of 200 plus the polyhedron's 36; a polyhedron whose faces \
         share edges fuses through an exactly-touching contact like any other solid, so sinking it \
         half a millimetre into the plate is no longer needed"
    );
}

#[test]
fn the_same_union_keeps_its_volume_when_the_polyhedron_is_embedded() {
    let mesh = realize(&plate_with_a_polyhedron_standing_on_it(1.5)).mesh;

    assert!(is_closed(&mesh), "the embedded union is not closed");
    let expected = 236.0;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "the embedded union is {got}, not the {expected} of a 10x10x2 plate with an 18-area \
         polyhedron standing 2 deep on it; sinking the polyhedron half a millimetre into the \
         plate fuses the same two shapes correctly, so what the coplanar case hits is the \
         exactly-touching contact with a polyhedron, not the union itself"
    );
}

#[test]
fn a_coplanar_contact_between_two_proper_solids_still_fuses() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [10.0, 10.0, 2.0],
            },
        ),
        (
            2,
            Op::Cube {
                size: [2.0, 2.0, 2.0],
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [4.0, 4.0, 2.0],
            },
        ),
        (4, Op::Union { left: 1, right: 3 }),
    ]);
    let mesh = realize(&Tree { nodes, root: 4 }).mesh;

    assert!(is_closed(&mesh), "the standing cube's union is not closed");
    let expected = 208.0;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "the union of a plate and a cube resting exactly on its top face is {got}, not the \
         {expected} of 200 plus the cube's 8; two proper solids at an exactly-touching contact \
         fuse fine, which is why the coplanar Polyhedron above is the suspect and not the contact"
    );
}

fn a_hull_standing_on_a_plate() -> BTreeMap<NodeId, Op> {
    BTreeMap::from([
        (
            1,
            Op::Cube {
                size: [20.0, 20.0, 2.0],
            },
        ),
        (
            2,
            Op::Cube {
                size: [6.0, 6.0, 4.0],
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [0.0, 0.0, 6.0],
            },
        ),
        (4, Op::Union { left: 2, right: 3 }),
        (5, Op::Hull { child: 4 }),
        (
            6,
            Op::Translate {
                child: 5,
                offset: [7.0, 7.0, 1.5],
            },
        ),
        (7, Op::Union { left: 1, right: 6 }),
        (
            8,
            Op::Cube {
                size: [4.0, 4.0, 2.0],
            },
        ),
        (
            9,
            Op::Translate {
                child: 8,
                offset: [2.0, 2.0, -2.0],
            },
        ),
    ])
}

#[test]
fn a_union_of_a_hull_on_a_plate_keeps_both_volumes() {
    let nodes = a_hull_standing_on_a_plate();

    let plate_and_hull = realize(&Tree {
        nodes: nodes.clone(),
        root: 7,
    })
    .mesh;
    assert!(
        !plate_and_hull.triangles.is_empty() && is_closed(&plate_and_hull),
        "node 7 is a closed mesh on its own"
    );
    let expected = 1142.0;
    let got = signed_volume(&plate_and_hull);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "node 7 encloses {got}, not the {expected} of an 800 plate and a 360 hull overlapping in \
         a 6x6x0.5 block"
    );

    let clip = realize(&Tree {
        nodes: nodes.clone(),
        root: 9,
    })
    .mesh;
    assert!(
        !clip.triangles.is_empty() && is_closed(&clip),
        "node 9 is a closed mesh on its own"
    );
    assert!(
        (signed_volume(&clip) - 32.0).abs() < 1e-9,
        "node 9 encloses {}, not the 32 of a 4x4x2 clip",
        signed_volume(&clip)
    );

    let mut nodes = nodes;
    nodes.insert(10, Op::Union { left: 7, right: 9 });
    let mesh = realize(&Tree { nodes, root: 10 }).mesh;

    assert!(
        !mesh.triangles.is_empty(),
        "the union of the plate-and-hull with the clip is empty"
    );
    assert!(is_closed(&mesh), "the union is not closed");
    let expected = 1142.0 + 32.0;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-9,
        "the union of a closed 1142 plate-and-hull and a 32 clip resting exactly on the plate's \
         underside is {got}, not {expected}; the clip touches the plate's bottom face without \
         overlapping it, and the hull's faces now share edges, so the fuse of two solids that each \
         bound a volume keeps both"
    );
}
