#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, NodeId, OffsetJoin, Op, Tessellation, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn xy_area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            let cross = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            cross.abs() / 2.0
        })
        .sum()
}

fn xy_bounds(mesh: &Mesh) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for v in &mesh.vertices {
        for axis in 0..2 {
            min[axis] = min[axis].min(v[axis]);
            max[axis] = max[axis].max(v[axis]);
        }
    }
    (min, max)
}

fn polygon_tree(points: Vec<[f64; 2]>, delta: f64, join: OffsetJoin) -> Tree {
    let nodes = BTreeMap::from([
        (1, Op::Polygon { points }),
        (
            2,
            Op::Offset {
                child: 1,
                delta,
                segments: 0,
                join,
            },
        ),
    ]);
    Tree { nodes, root: 2 }
}

fn offset_square(delta: f64, join: OffsetJoin) -> Tree {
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
            Op::Offset {
                child: 1,
                delta,
                segments: 0,
                join,
            },
        ),
    ]);
    Tree { nodes, root: 2 }
}

#[test]
fn offset_grows_a_centered_square() {
    let evaluation = realize(&offset_square(2.0, OffsetJoin::Sharp));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    let expected = 14.0 * 14.0;
    let got = xy_area(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "area {got} vs expected {expected}"
    );
    let (min, max) = xy_bounds(mesh);
    assert!(
        (min[0] + 7.0).abs() < 1e-6 && (max[0] - 7.0).abs() < 1e-6,
        "x bounds {min:?}..{max:?}"
    );
    assert!(
        (min[1] + 7.0).abs() < 1e-6 && (max[1] - 7.0).abs() < 1e-6,
        "y bounds {min:?}..{max:?}"
    );
}

#[test]
fn offset_shrinks_a_centered_square() {
    let evaluation = realize(&offset_square(-3.0, OffsetJoin::Sharp));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    let expected = 4.0 * 4.0;
    let got = xy_area(mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "area {got} vs expected {expected}"
    );
    let (min, max) = xy_bounds(mesh);
    assert!(
        (min[0] + 2.0).abs() < 1e-6 && (max[0] - 2.0).abs() < 1e-6,
        "x bounds {min:?}..{max:?}"
    );
    assert!(
        (min[1] + 2.0).abs() < 1e-6 && (max[1] - 2.0).abs() < 1e-6,
        "y bounds {min:?}..{max:?}"
    );
}

#[test]
fn a_round_join_rounds_the_corners_a_sharp_join_keeps() {
    let mesh = realize(&offset_square(2.0, OffsetJoin::Round)).mesh;
    assert!(!mesh.triangles.is_empty());
    let expected = 196.0 - (4.0 - std::f64::consts::PI) * 4.0;
    let got = xy_area(&mesh);
    assert!(
        (got - expected).abs() / expected < 0.01,
        "area {got} vs expected {expected}"
    );
    let (min, max) = xy_bounds(&mesh);
    assert!(
        (min[0] + 7.0).abs() < 1e-3 && (max[0] - 7.0).abs() < 1e-3,
        "x bounds {min:?}..{max:?}"
    );
    assert!(
        (min[1] + 7.0).abs() < 1e-3 && (max[1] - 7.0).abs() < 1e-3,
        "y bounds {min:?}..{max:?}"
    );
}

#[test]
fn a_round_join_removes_the_corner_material_a_sharp_join_adds() {
    let sharp = xy_area(&realize(&offset_square(2.0, OffsetJoin::Sharp)).mesh);
    let round = xy_area(&realize(&offset_square(2.0, OffsetJoin::Round)).mesh);
    let removed = sharp - round;
    let analytic = (4.0 - std::f64::consts::PI) * 4.0;
    assert!(
        removed >= analytic && removed < 3.6,
        "the round join removed {removed} of the sharp join's corners, against {analytic} \
         analytically: an arc inscribed in each corner removes at least that much, and a \
         well-tessellated one removes no more"
    );
}

#[test]
fn a_chamfer_join_is_refused_by_name() {
    let error = kernel_host::realize_with(
        Backend::Occt,
        &offset_square(2.0, OffsetJoin::Chamfer),
        Tessellation { deg: 5.0 },
    )
    .expect_err("the OCCT backend has no chamfer join");
    let message = format!("{error}");
    assert!(message.contains("chamfer"), "{message}");
    assert!(
        message.contains("MakeOffset"),
        "the refusal should name the OCCT call it cannot honour: {message}"
    );
}

fn drip_tray_profile() -> Vec<[f64; 2]> {
    let inner_length = 166.0;
    let spout_radius = 7.0;
    let thickness = 2.0;
    let spout_height = 10.0;
    let base = -35.0;
    let shoulder = spout_radius - thickness;
    let mut points = vec![[0.0, base], [inner_length, base]];
    let steps = (inner_length / 0.5) as i64;
    for i in 0..=steps {
        let x = inner_length - i as f64 * 0.5;
        let distance = (x - inner_length / 2.0).abs();
        let z = if distance <= shoulder {
            spout_height + spout_radius - (shoulder * shoulder - distance * distance).sqrt()
        } else {
            spout_height
                + spout_radius
                + (distance - shoulder) * (25.0 - (spout_height + spout_radius))
                    / (inner_length / 2.0 - shoulder)
        };
        points.push([x, z]);
    }
    points
}

#[test]
fn a_dense_polygon_offsets_inward_with_a_sharp_join() {
    let points = drip_tray_profile();
    assert_eq!(points.len(), 335);
    let mesh = realize(&polygon_tree(points, -2.0, OffsetJoin::Sharp)).mesh;
    let got = xy_area(&mesh);
    let openscad = 8317.428601905456;
    assert!(
        (got - openscad).abs() / openscad < 1e-6,
        "area {got} against OpenSCAD's offset(delta = -2) of {openscad}: a mitered inward offset \
         of a contour whose straight runs are sampled into near-collinear segments"
    );
}

#[test]
fn a_dense_polygon_offsets_inward_with_a_round_join() {
    let mesh = realize(&polygon_tree(drip_tray_profile(), -2.0, OffsetJoin::Round)).mesh;
    let got = xy_area(&mesh);
    let openscad = 8317.47849429689;
    assert!(
        (got - openscad).abs() / openscad < 1e-4,
        "area {got} against OpenSCAD's offset(r = -2) of {openscad}"
    );
}

fn square(origin: [f64; 2], size: f64) -> Vec<[f64; 2]> {
    vec![
        origin,
        [origin[0] + size, origin[1]],
        [origin[0] + size, origin[1] + size],
        [origin[0], origin[1] + size],
    ]
}

fn offset_with_hole(delta: f64, join: OffsetJoin) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Polygon {
                points: square([0.0, 0.0], 40.0),
            },
        ),
        (
            2,
            Op::Polygon {
                points: square([15.0, 15.0], 10.0),
            },
        ),
        (3, Op::Difference { left: 1, right: 2 }),
        (
            4,
            Op::Offset {
                child: 3,
                delta,
                segments: 0,
                join,
            },
        ),
    ]);
    Tree { nodes, root: 4 }
}

#[test]
fn a_region_with_a_hole_offsets_outward_with_a_sharp_join() {
    let mesh = realize(&offset_with_hole(2.0, OffsetJoin::Sharp)).mesh;
    let got = xy_area(&mesh);
    let openscad = 44.0 * 44.0 - 6.0 * 6.0;
    assert!(
        (got - openscad).abs() / openscad < 1e-6,
        "area {got} against OpenSCAD's offset(delta = 2) of {openscad}: the 40 square grows to 44 \
         and its 10 square hole shrinks to 6"
    );
}

#[test]
fn a_region_with_a_hole_offsets_outward_with_a_round_join() {
    let mesh = realize(&offset_with_hole(2.0, OffsetJoin::Round)).mesh;
    let got = xy_area(&mesh);
    let openscad = 1895.2425702810292;
    assert!(
        (got - openscad).abs() / openscad < 1e-3,
        "area {got} against OpenSCAD's offset(r = 2) of {openscad}"
    );
    let sharp = xy_area(&realize(&offset_with_hole(2.0, OffsetJoin::Sharp)).mesh);
    assert!(
        got < sharp,
        "the round join should round the corners off the sharp join's {sharp}, not grow them to \
         {got}"
    );
}

fn offset_union_of_overlapping_squares(delta: f64, join: OffsetJoin) -> Tree {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Polygon {
                points: square([0.0, 0.0], 10.0),
            },
        ),
        (
            2,
            Op::Polygon {
                points: square([5.0, 5.0], 10.0),
            },
        ),
        (3, Op::Union { left: 1, right: 2 }),
        (
            4,
            Op::Offset {
                child: 3,
                delta,
                segments: 0,
                join,
            },
        ),
    ]);
    Tree { nodes, root: 4 }
}

#[test]
fn an_offset_of_a_region_occt_left_unmerged_covers_the_whole_region() {
    let mesh = realize(&offset_union_of_overlapping_squares(2.0, OffsetJoin::Sharp)).mesh;
    let got = xy_area(&mesh);
    let openscad = 311.0;
    assert!(
        (got - openscad).abs() / openscad < 1e-6,
        "area {got} against OpenSCAD's offset(delta = 2) of the union of the overlapping 10 \
         squares, which is {openscad}: OCCT returns that union as several unmerged coplanar faces, \
         and offsetting only one of them would cover a fraction of the region"
    );
}

fn dog_bone() -> Vec<[f64; 2]> {
    vec![
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [14.0, 4.0],
        [14.0, 0.0],
        [24.0, 0.0],
        [24.0, 10.0],
        [14.0, 10.0],
        [14.0, 6.0],
        [10.0, 6.0],
        [10.0, 10.0],
        [0.0, 10.0],
    ]
}

#[test]
fn an_offset_that_splits_into_disjoint_outlines_is_refused() {
    let error = kernel_host::realize_with(
        Backend::Occt,
        &polygon_tree(dog_bone(), -3.0, OffsetJoin::Sharp),
        Tessellation { deg: 5.0 },
    )
    .expect_err("shrinking the 2mm bridge by 3 should split the dog bone in two");
    let message = format!("{error}");
    assert!(
        message.contains("disjoint"),
        "the refusal should name what it cannot represent: {message}"
    );
}

fn mesh_volume(mesh: &Mesh) -> f64 {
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
        .sum::<f64>()
        .abs()
}

const PLATE_HEIGHT: f64 = 0.11;

fn stacked_holed_plates(lower_delta: f64, upper_delta: f64, gap: f64) -> (Tree, Tree, Tree) {
    let plate = |offset: NodeId, extrude: NodeId, delta: f64| {
        [
            (
                offset,
                Op::Offset {
                    child: 4,
                    delta,
                    segments: 0,
                    join: OffsetJoin::Round,
                },
            ),
            (
                extrude,
                Op::LinearExtrude {
                    child: offset,
                    height: PLATE_HEIGHT,
                    center: false,
                    twist: 0.0,
                    scale: [1.0, 1.0],
                    slices: 0,
                },
            ),
        ]
    };
    let mut nodes = BTreeMap::from([
        (
            1,
            Op::Polygon {
                points: square([0.0, 0.0], 40.0),
            },
        ),
        (
            2,
            Op::Circle {
                radius: 3.0,
                segments: 0,
            },
        ),
        (
            3,
            Op::Translate {
                child: 2,
                offset: [20.0, 20.0, 0.0],
            },
        ),
        (4, Op::Difference { left: 1, right: 3 }),
        (
            9,
            Op::Translate {
                child: 8,
                offset: [0.0, 0.0, gap],
            },
        ),
        (10, Op::Union { left: 6, right: 9 }),
    ]);
    nodes.extend(plate(5, 6, lower_delta));
    nodes.extend(plate(7, 8, upper_delta));
    (
        Tree {
            nodes: nodes.clone(),
            root: 6,
        },
        Tree {
            nodes: nodes.clone(),
            root: 9,
        },
        Tree { nodes, root: 10 },
    )
}

#[test]
fn a_negative_offset_of_a_region_with_a_hole_leaves_the_hole_seam_vertex_sharp() {
    let (lower, upper, union) = stacked_holed_plates(-2.0, -0.5, 1.6);
    let lower_volume = mesh_volume(&realize(&lower).mesh);
    let upper_volume = mesh_volume(&realize(&upper).mesh);
    let analytic = PLATE_HEIGHT * (36.0f64.powi(2) - 25.0 * std::f64::consts::PI);
    assert!(
        (lower_volume - analytic).abs() / analytic < 1e-2,
        "the plate offset inward by 2 encloses {lower_volume}, against the analytic {analytic} of \
         the 36 square less its 5 circle: a region with a hole has to offset into a region with a \
         hole"
    );
    assert!(
        upper_volume > lower_volume,
        "offsetting the same region by 0.5 leaves a larger plate than offsetting it by 2, but the \
         plates enclose {upper_volume} and {lower_volume}"
    );
    let fused = realize(&union);
    let got = mesh_volume(&fused.mesh);
    let expected = lower_volume + upper_volume;
    assert!(
        (got - expected).abs() / expected < 1e-4,
        "fusing the two plates 1.6 apart encloses {got}, against {expected} for the two plates \
         alone: OCCT gives the hole of a negatively offset region a vertex tolerance of about 0.75 \
         of the region's diagonal, and one within a few units of the other plate's vertices makes \
         it treat them as coincident, collapsing the union to a shell that bounds nothing"
    );
}

#[test]
fn a_sharp_inward_offset_of_a_region_with_a_hole_is_refused_rather_than_crashing() {
    let tree = offset_with_hole(-0.2, OffsetJoin::Sharp);
    match kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 }) {
        Err(error) => assert!(
            format!("{error}").contains("sharp (mitered) inward offset of a region with a hole"),
            "the refusal has to name the construct, but said: {error}"
        ),
        Ok(_) => panic!(
            "OCCT segfaults inside BRepOffsetAPI_MakeOffset::Perform on a sharp inward offset of a \
             region with a hole, so this has to be refused before the call"
        ),
    }
}

#[test]
fn a_round_inward_offset_of_a_region_with_a_hole_is_still_worked_out() {
    let evaluation = realize(&offset_with_hole(-0.2, OffsetJoin::Round));
    assert!(
        !evaluation.mesh.triangles.is_empty(),
        "the round join is the one OCCT handles for an inward offset of a region with a hole, so \
         it must keep working"
    );
}

#[test]
fn an_analytic_circle_offsets_inward_without_crashing() {
    let tree = Tree {
        nodes: BTreeMap::from([
            (
                1,
                Op::Circle {
                    radius: 1.0,
                    segments: 30,
                },
            ),
            (
                2,
                Op::Offset {
                    child: 1,
                    delta: -0.5,
                    segments: 10,
                    join: OffsetJoin::Round,
                },
            ),
        ]),
        root: 2,
    };
    let mesh = realize(&tree).mesh;
    let got = xy_area(&mesh);
    let expected = std::f64::consts::PI * 0.25;
    assert!(
        (got - expected).abs() / expected < 1e-2,
        "area {got} against circle of radius 0.5 ({expected})"
    );
}
