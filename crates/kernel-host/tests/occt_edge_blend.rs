#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{EdgeKind, EdgeSet, EdgeTreatment, Mesh, Op, Tessellation, Tree};
use std::collections::BTreeMap;

const TOP: EdgeSet = EdgeSet([
    [false, false, true, true],
    [false, false, true, true],
    [false, false, false, false],
]);
const BOTTOM: EdgeSet = EdgeSet([
    [true, true, false, false],
    [true, true, false, false],
    [false, false, false, false],
]);
const FRONT: EdgeSet = EdgeSet([
    [true, false, true, false],
    [false, false, false, false],
    [true, true, false, false],
]);
const Z_AXIS: EdgeSet = EdgeSet([[false; 4], [false; 4], [true; 4]]);
const BACK_RIGHT: EdgeSet = EdgeSet([
    [false, false, false, false],
    [false, false, false, false],
    [false, false, false, true],
]);

const OPEN_SCAD_WHOLE_FILLET: f64 = 907.668964;
const OPEN_SCAD_WHOLE_CHAMFER: f64 = 802.666667;
const OPEN_SCAD_ONE_EDGE_FILLET: f64 = 991.412672;
const OPEN_SCAD_ONE_EDGE_CHAMFER: f64 = 980.0;
const OPEN_SCAD_Z_EDGES_FILLET: f64 = 965.650686;
const OPEN_SCAD_Z_EDGES_CHAMFER: f64 = 920.0;
const OPEN_SCAD_TOP_AND_FRONT_FILLET: f64 = 945.637671;
const OPEN_SCAD_EXCEPT_BOTTOM_FILLET: f64 = 936.659825;
const OPEN_SCAD_TWO_SIZES: f64 = 901.806540;
const OPEN_SCAD_FILLET_AND_CHAMFER: f64 = 899.387096;
const OPEN_SCAD_TOP_AND_Z_AT_TWO: f64 = 936.659825;
const OPEN_SCAD_TOP_AND_Z_AT_THREE: f64 = 863.540135;

const CLOSE_ENOUGH: f64 = 0.05;

fn except_bottom() -> EdgeSet {
    EdgeSet::ALL.difference(BOTTOM)
}

fn top_and_front() -> EdgeSet {
    TOP.union(FRONT)
}

fn fillet(edges: EdgeSet, size: f64) -> EdgeTreatment {
    EdgeTreatment {
        edges,
        kind: EdgeKind::Fillet,
        size,
    }
}

fn chamfer(edges: EdgeSet, size: f64) -> EdgeTreatment {
    EdgeTreatment {
        edges,
        kind: EdgeKind::Chamfer,
        size,
    }
}

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn realize_fine(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 1.0 }).expect("realize")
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

fn matches_open_scad(volume: f64, open_scad: f64, what: &str) {
    assert!(
        (volume - open_scad).abs() < CLOSE_ENOUGH,
        "{what}: OCCT gives {volume}, OpenSCAD gives {open_scad}, a difference of {}",
        volume - open_scad
    );
}

fn blend_ten_cube(treatments: Vec<EdgeTreatment>, trimcorners: bool) -> Tree {
    let nodes = BTreeMap::from([
        (1, Op::Cube { size: [10.0; 3] }),
        (
            2,
            Op::Translate {
                child: 1,
                offset: [-5.0, -5.0, -5.0],
            },
        ),
        (
            3,
            Op::EdgeBlend {
                child: 2,
                treatments,
                trimcorners,
            },
        ),
    ]);
    Tree { nodes, root: 3 }
}

fn centered_ten_cube(treatments: Vec<EdgeTreatment>) -> Tree {
    blend_ten_cube(treatments, true)
}

fn centered_cube_blend(radius: f64, chamfered: bool) -> Tree {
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
                offset: [-10.0, -10.0, -10.0],
            },
        ),
        (
            3,
            Op::EdgeBlend {
                child: 2,
                treatments: vec![if chamfered {
                    chamfer(EdgeSet::ALL, radius)
                } else {
                    fillet(EdgeSet::ALL, radius)
                }],
                trimcorners: true,
            },
        ),
    ]);
    Tree { nodes, root: 3 }
}

#[test]
fn fillet_rounds_every_edge_of_a_cube() {
    let evaluation = realize(&centered_cube_blend(2.0, false));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a filleted cube is not closed");

    let volume = signed_volume(mesh);
    assert!(
        volume < 8000.0,
        "a fillet did not remove material: {volume}"
    );
    assert!(
        volume > 16.0 * 16.0 * 16.0,
        "a radius-2 fillet removed too much: {volume}"
    );

    let (min, max) = bounds(mesh);
    for axis in 0..3 {
        assert!(
            min[axis] >= -10.0 - 1e-6 && max[axis] <= 10.0 + 1e-6,
            "axis {axis} escapes the original bounds: [{}, {}]",
            min[axis],
            max[axis]
        );
    }
}

#[test]
fn chamfer_cuts_every_corner_of_a_cube() {
    let evaluation = realize(&centered_cube_blend(2.0, true));
    let mesh = &evaluation.mesh;
    assert!(!mesh.triangles.is_empty());
    assert!(is_closed(mesh), "a chamfered cube is not closed");

    let volume = signed_volume(mesh);
    assert!(
        volume < 8000.0,
        "a chamfer did not remove material: {volume}"
    );

    let (min, max) = bounds(mesh);
    for axis in 0..3 {
        assert!(
            (min[axis] + 10.0).abs() < 1e-6 && (max[axis] - 10.0).abs() < 1e-6,
            "axis {axis} changed the bounding box: [{}, {}]",
            min[axis],
            max[axis]
        );
    }

    let corner_tetrahedra = 8.0 * 2.0 * 2.0 * 2.0 / 6.0;
    let removed = 8000.0 - volume;
    assert!(
        removed >= corner_tetrahedra - 1e-6,
        "only {removed} removed, expected at least {corner_tetrahedra}"
    );
}

#[test]
fn oversized_fillet_is_an_error() {
    let tree = centered_cube_blend(20.0, false);
    let result = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 });
    assert!(result.is_err(), "an oversized fillet should be rejected");
}

#[test]
fn non_positive_radius_is_an_error() {
    let result = kernel_host::realize_with(
        Backend::Occt,
        &centered_cube_blend(0.0, false),
        Tessellation { deg: 5.0 },
    );
    assert!(result.is_err(), "a zero radius should be rejected");
}

#[test]
fn a_whole_solid_blend_matches_open_scad() {
    let filleted = realize_fine(&centered_ten_cube(vec![fillet(EdgeSet::ALL, 2.0)]));
    matches_open_scad(
        signed_volume(&filleted.mesh),
        OPEN_SCAD_WHOLE_FILLET,
        "cuboid(10, rounding=2)",
    );
    let chamfered = realize_fine(&centered_ten_cube(vec![chamfer(EdgeSet::ALL, 2.0)]));
    matches_open_scad(
        signed_volume(&chamfered.mesh),
        OPEN_SCAD_WHOLE_CHAMFER,
        "cuboid(10, chamfer=2)",
    );
}

#[test]
fn one_selected_edge_blends_only_that_edge() {
    let filleted = realize_fine(&centered_ten_cube(vec![fillet(BACK_RIGHT, 2.0)]));
    assert!(is_closed(&filleted.mesh), "a one-edge fillet is not closed");
    matches_open_scad(
        signed_volume(&filleted.mesh),
        OPEN_SCAD_ONE_EDGE_FILLET,
        "cuboid(10, rounding=2, edges=BACK+RIGHT)",
    );
    let chamfered = realize_fine(&centered_ten_cube(vec![chamfer(BACK_RIGHT, 2.0)]));
    matches_open_scad(
        signed_volume(&chamfered.mesh),
        OPEN_SCAD_ONE_EDGE_CHAMFER,
        "cuboid(10, chamfer=2, edges=BACK+RIGHT)",
    );
}

#[test]
fn an_axis_edge_set_blends_every_edge_along_that_axis() {
    let filleted = realize_fine(&centered_ten_cube(vec![fillet(Z_AXIS, 2.0)]));
    matches_open_scad(
        signed_volume(&filleted.mesh),
        OPEN_SCAD_Z_EDGES_FILLET,
        "cuboid(10, rounding=2, edges=\"Z\")",
    );
    let chamfered = realize_fine(&centered_ten_cube(vec![chamfer(Z_AXIS, 2.0)]));
    matches_open_scad(
        signed_volume(&chamfered.mesh),
        OPEN_SCAD_Z_EDGES_CHAMFER,
        "cuboid(10, chamfer=2, edges=\"Z\")",
    );
}

#[test]
fn two_faces_blend_the_edges_around_them_and_leave_the_rest_sharp() {
    let one_face = realize_fine(&centered_ten_cube(vec![fillet(TOP, 2.0)]));
    assert!(is_closed(&one_face.mesh), "a face selection is not closed");
    assert!(
        signed_volume(&one_face.mesh) > OPEN_SCAD_TOP_AND_FRONT_FILLET,
        "rounding one face removes less than rounding two: {}",
        signed_volume(&one_face.mesh)
    );
    let two_faces = realize_fine(&centered_ten_cube(vec![fillet(top_and_front(), 2.0)]));
    matches_open_scad(
        signed_volume(&two_faces.mesh),
        OPEN_SCAD_TOP_AND_FRONT_FILLET,
        "cuboid(10, rounding=2, edges=[TOP,FRONT])",
    );
}

#[test]
fn an_except_selection_leaves_the_excluded_edges_sharp() {
    let eight = realize_fine(&centered_ten_cube(vec![fillet(except_bottom(), 2.0)]));
    assert!(is_closed(&eight.mesh), "an eight-edge fillet is not closed");
    matches_open_scad(
        signed_volume(&eight.mesh),
        OPEN_SCAD_EXCEPT_BOTTOM_FILLET,
        "cuboid(10, rounding=2, except=BOTTOM)",
    );
}

#[test]
fn several_sets_with_different_sizes_blend_separately() {
    let two_sizes = realize_fine(&centered_ten_cube(vec![
        fillet(TOP, 2.0),
        fillet(BOTTOM, 3.0),
    ]));
    assert!(is_closed(&two_sizes.mesh), "a two-size blend is not closed");
    matches_open_scad(
        signed_volume(&two_sizes.mesh),
        OPEN_SCAD_TWO_SIZES,
        "cuboid(10, rounding=2, edges=TOP) unioned with cuboid(10, rounding=3, edges=BOTTOM)",
    );
}

#[test]
fn a_fillet_and_a_chamfer_that_do_not_meet_are_both_applied() {
    let mixed = realize_fine(&centered_ten_cube(vec![
        fillet(TOP, 2.0),
        chamfer(BOTTOM, 2.0),
    ]));
    assert!(is_closed(&mixed.mesh), "a mixed blend is not closed");
    matches_open_scad(
        signed_volume(&mixed.mesh),
        OPEN_SCAD_FILLET_AND_CHAMFER,
        "cuboid(10, rounding=2, edges=TOP) unioned with cuboid(10, chamfer=2, edges=BOTTOM)",
    );
}

#[test]
fn two_sizes_meeting_at_a_corner_bracket_the_open_scad_equal_radius_solids() {
    let both_two = realize_fine(&centered_ten_cube(vec![
        fillet(TOP, 2.0),
        fillet(Z_AXIS, 2.0),
    ]));
    matches_open_scad(
        signed_volume(&both_two.mesh),
        OPEN_SCAD_TOP_AND_Z_AT_TWO,
        "cuboid(10, rounding=2, edges=[\"Z\",TOP])",
    );
    let both_three = realize_fine(&centered_ten_cube(vec![
        fillet(TOP, 3.0),
        fillet(Z_AXIS, 3.0),
    ]));
    matches_open_scad(
        signed_volume(&both_three.mesh),
        OPEN_SCAD_TOP_AND_Z_AT_THREE,
        "cuboid(10, rounding=3, edges=[\"Z\",TOP])",
    );
    let mixed_radii = signed_volume(
        &realize_fine(&centered_ten_cube(vec![
            fillet(TOP, 2.0),
            fillet(Z_AXIS, 3.0),
        ]))
        .mesh,
    );
    assert!(
        mixed_radii < OPEN_SCAD_TOP_AND_Z_AT_TWO + CLOSE_ENOUGH
            && mixed_radii > OPEN_SCAD_TOP_AND_Z_AT_THREE - CLOSE_ENOUGH,
        "a radius of 2 on TOP and 3 on Z should sit between the all-2 and the all-3 solid: \
         {mixed_radii} is not in ({OPEN_SCAD_TOP_AND_Z_AT_THREE}, {OPEN_SCAD_TOP_AND_Z_AT_TWO})"
    );
}

#[test]
fn a_square_corner_is_refused_not_silently_trimmed() {
    let trimmed = blend_ten_cube(vec![fillet(TOP, 2.0)], true);
    let untrimmed = blend_ten_cube(vec![fillet(TOP, 2.0)], false);
    let error = kernel_host::realize_with(Backend::Occt, &untrimmed, Tessellation { deg: 5.0 })
        .expect_err("trimcorners=false is not expressible");
    assert!(
        error.to_string().contains("trimcorners"),
        "the refusal must name trimcorners: {error}"
    );
    assert!(
        kernel_host::realize_with(Backend::Occt, &trimmed, Tessellation { deg: 5.0 }).is_ok(),
        "the same tree with trimmed corners renders"
    );
}

#[test]
fn a_fillet_and_a_chamfer_that_meet_at_a_corner_are_refused() {
    let tree = centered_ten_cube(vec![fillet(TOP, 2.0), chamfer(Z_AXIS, 2.0)]);
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("OCCT cannot terminate a chamfer on a fillet corner");
    assert!(
        error.to_string().contains("LEFT+FRONT+TOP"),
        "the refusal must name the corner they meet at: {error}"
    );
}

#[test]
fn two_treatments_for_one_edge_are_refused() {
    let tree = centered_ten_cube(vec![fillet(TOP, 2.0), chamfer(TOP, 1.0)]);
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("one edge cannot take two treatments");
    assert!(
        error.to_string().contains("two treatments"),
        "the refusal must say the edge is named twice: {error}"
    );
}

#[test]
fn a_treatment_that_selects_no_edge_is_refused() {
    let tree = centered_ten_cube(vec![fillet(EdgeSet::NONE, 2.0)]);
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("an empty selection has nothing to blend");
    assert!(
        error.to_string().contains("no edges"),
        "the refusal must say nothing was selected: {error}"
    );
}

#[test]
fn a_selection_the_shape_does_not_have_is_refused() {
    let nodes = BTreeMap::from([
        (
            1,
            Op::Sphere {
                radius: 5.0,
                segments: 0,
            },
        ),
        (
            2,
            Op::EdgeBlend {
                child: 1,
                treatments: vec![fillet(Z_AXIS, 1.0)],
                trimcorners: true,
            },
        ),
    ]);
    let tree = Tree { nodes, root: 2 };
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("a sphere has no box edges to select");
    assert!(
        error.to_string().contains("Z-aligned"),
        "the refusal must name the edge it could not find: {error}"
    );
}

#[test]
fn a_zero_size_treatment_is_refused() {
    let tree = centered_ten_cube(vec![fillet(TOP, 0.0)]);
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("a zero size is not a blend");
    assert!(
        error.to_string().contains("positive"),
        "the refusal must say the size is not positive: {error}"
    );
}

#[test]
fn an_edge_blend_without_treatments_is_refused() {
    let tree = centered_ten_cube(Vec::new());
    let error = kernel_host::realize_with(Backend::Occt, &tree, Tessellation { deg: 5.0 })
        .expect_err("an EdgeBlend needs a treatment");
    assert!(
        error.to_string().contains("no edge treatments"),
        "the refusal must say the tree named no treatments: {error}"
    );
}
