use std::f64::consts::PI;

use kernel_host::geometry::{EdgeKind, EdgeSet, Op, Tree};
use scad_import::{import, tree, Diag, Phase};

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
const BOTTOM_FRONT: EdgeSet = EdgeSet([
    [true, false, false, false],
    [false, false, false, false],
    [false, false, false, false],
]);

fn blend(src: &str) -> (EdgeSet, EdgeKind, f64) {
    let t = scene(src);
    let child = match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, .. } => *child,
        other => panic!("{src:?}: expected a Translate, got {other:?}"),
    };
    match t.nodes.get(&child).expect("an EdgeBlend") {
        Op::EdgeBlend {
            treatments,
            trimcorners,
            ..
        } => {
            assert!(*trimcorners, "{src:?}: the importer always trims corners");
            assert_eq!(treatments.len(), 1, "{src:?}: one rounding, one treatment");
            (treatments[0].edges, treatments[0].kind, treatments[0].size)
        }
        other => panic!("{src:?}: expected an EdgeBlend, got {other:?}"),
    }
}

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn scene(src: &str) -> Tree {
    tree::to_tree(&shape(src))
}

fn root_op(src: &str) -> Op {
    let t = scene(src);
    t.nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?} produced no root op"))
}

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn offset(src: &str) -> [f64; 3] {
    match root_op(src) {
        Op::Translate { offset, .. } => offset,
        other => panic!("expected a Translate, got {other:?}"),
    }
}

fn polygon_at(t: &Tree, id: u64) -> Vec<[f64; 2]> {
    match t.nodes.get(&id) {
        Some(Op::RotateExtrude { child, .. }) => match t.nodes.get(child) {
            Some(Op::Polygon { points }) => points.clone(),
            other => panic!("expected a Polygon profile, got {other:?}"),
        },
        other => panic!("expected a RotateExtrude, got {other:?}"),
    }
}

fn revolved_profile(src: &str) -> Vec<[f64; 2]> {
    let t = scene(src);
    let mut id = t.root;
    loop {
        match t.nodes.get(&id) {
            Some(Op::Translate { child, .. }) => id = *child,
            Some(Op::RotateExtrude { .. }) => return polygon_at(&t, id),
            other => panic!("{src:?}: expected a Translate of a RotateExtrude, got {other:?}"),
        }
    }
}

fn revolved_difference(src: &str) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let t = scene(src);
    let mut id = t.root;
    loop {
        match t.nodes.get(&id) {
            Some(Op::Translate { child, .. }) => id = *child,
            Some(Op::Difference { left, right }) => {
                return (polygon_at(&t, *left), polygon_at(&t, *right))
            }
            other => panic!("{src:?}: expected a Difference of two RotateExtrudes, got {other:?}"),
        }
    }
}

fn revolved_volume(points: &[[f64; 2]]) -> f64 {
    let mut moment = 0.0;
    for i in 0..points.len() {
        let [x0, y0] = points[i];
        let [x1, y1] = points[(i + 1) % points.len()];
        moment += (x0 + x1) * (x0 * y1 - x1 * y0);
    }
    moment.abs() / 6.0 * 2.0 * PI
}

fn profile_radius(points: &[[f64; 2]], z: f64) -> f64 {
    let mut radius: f64 = 0.0;
    for i in 0..points.len() {
        let [x0, y0] = points[i];
        let [x1, y1] = points[(i + 1) % points.len()];
        if z < y0.min(y1) - 1e-9 || z > y0.max(y1) + 1e-9 {
            continue;
        }
        let x = if (y1 - y0).abs() < 1e-12 {
            x0.max(x1)
        } else {
            x0 + (x1 - x0) * (z - y0) / (y1 - y0)
        };
        radius = radius.max(x);
    }
    radius
}

fn tube_volume(outer: &[[f64; 2]], inner: &[[f64; 2]], height: f64) -> f64 {
    const SAMPLES: usize = 2000;
    let mut volume = 0.0;
    let mut previous: Option<f64> = None;
    for sample in 0..=SAMPLES {
        let z = -height / 2.0 + height * sample as f64 / SAMPLES as f64;
        let outer_radius = profile_radius(outer, z);
        let inner_radius = profile_radius(inner, z);
        let area = (outer_radius * outer_radius - inner_radius * inner_radius).max(0.0);
        if let Some(previous) = previous {
            volume += PI * (previous + area) / 2.0 * height / SAMPLES as f64;
        }
        previous = Some(area);
    }
    volume
}

fn assert_openscad_volume(volume: f64, openscad: f64, what: &str) {
    let ratio = volume / openscad;
    assert!(
        (ratio - 1.0).abs() < 5e-4,
        "{what}: the revolved profile encloses {volume}, OpenSCAD renders {openscad} (ratio \
         {ratio}); an exact revolve holds n*sin(2*pi/n)/(2*pi) more than OpenSCAD's n facets"
    );
}

fn assert_profile(points: &[[f64; 2]], expected: &[[f64; 2]], what: &str) {
    assert_eq!(
        points.len(),
        expected.len(),
        "{what}: {} profile points, expected {}: {points:?}",
        points.len(),
        expected.len()
    );
    for (index, (got, want)) in points.iter().zip(expected).enumerate() {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9,
            "{what}: profile point {index} is {got:?}, expected {want:?}"
        );
    }
}

#[test]
fn a_plain_cuboid_is_centred() {
    assert_eq!(
        json("cuboid([2, 4, 6]);"),
        json("translate([-1, -2, -3]) cube([2, 4, 6]);")
    );
    match root_op("cuboid([2, 4, 6]);") {
        Op::Translate { offset, .. } => assert_eq!(offset, [-1.0, -2.0, -3.0]),
        other => panic!("expected a centred Translate, got {other:?}"),
    }
}

#[test]
fn a_cuboid_defaults_to_a_centred_unit_cube() {
    assert_eq!(json("cuboid();"), json("cube(1, center=true);"));
    assert_eq!(json("cuboid(size=3);"), json("cuboid(3);"));
    assert_eq!(json("cuboid(3, center=true);"), json("cuboid(3);"));
}

#[test]
fn cuboid_rounding_wraps_the_cube_in_an_edge_blend() {
    let t = scene("cuboid([2, 4, 6], rounding=1);");
    let root = t.nodes.get(&t.root).expect("a root op");
    let child = match root {
        Op::Translate { child, offset } => {
            assert_eq!(offset, &[-1.0, -2.0, -3.0]);
            *child
        }
        other => panic!("expected a Translate, got {other:?}"),
    };
    let grandchild = match t.nodes.get(&child).expect("an EdgeBlend") {
        Op::EdgeBlend {
            child,
            treatments,
            trimcorners,
        } => {
            assert!(*trimcorners);
            assert_eq!(treatments.len(), 1);
            assert_eq!(treatments[0].edges, EdgeSet::ALL);
            assert_eq!(treatments[0].size, 1.0);
            assert_eq!(
                treatments[0].kind,
                EdgeKind::Fillet,
                "rounding is a fillet, not a chamfer"
            );
            *child
        }
        other => panic!("expected an EdgeBlend, got {other:?}"),
    };
    match t.nodes.get(&grandchild).expect("a Cube") {
        Op::Cube { size } => assert_eq!(size, &[2.0, 4.0, 6.0]),
        other => panic!("expected a Cube, got {other:?}"),
    }
}

#[test]
fn cuboid_chamfer_wraps_the_cube_in_a_chamfering_edge_blend() {
    let t = scene("cuboid([2, 4, 6], chamfer=0.5);");
    let child = match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, .. } => *child,
        other => panic!("expected a Translate, got {other:?}"),
    };
    match t.nodes.get(&child).expect("an EdgeBlend") {
        Op::EdgeBlend { treatments, .. } => {
            assert_eq!(treatments[0].edges, EdgeSet::ALL);
            assert_eq!(treatments[0].size, 0.5);
            assert_eq!(
                treatments[0].kind,
                EdgeKind::Chamfer,
                "chamfer is a chamfer, not a fillet"
            );
        }
        other => panic!("expected a chamfering EdgeBlend, got {other:?}"),
    }
}

#[test]
fn the_dsl_prints_an_edge_blend() {
    for src in [
        "cuboid(10, rounding=2);",
        "include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=TOP);",
    ] {
        let printed = scad_import::import_to_dsl(src, ".").unwrap_or_else(|e| panic!("{src}: {e}"));
        assert!(!printed.contains("failwith"), "{src} -> {printed}");
        assert!(printed.contains("(edge_blend "), "{src} -> {printed}");
        assert!(printed.contains("(fillet ~size:2.0 "), "{src} -> {printed}");
    }
}

#[test]
fn cuboid_edges_selects_the_named_edges() {
    let (edges, kind, size) =
        blend("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=\"Z\");");
    assert_eq!(edges, Z_AXIS);
    assert_eq!(kind, EdgeKind::Fillet);
    assert_eq!(size, 2.0);
    assert_eq!(
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=\"Z\");"),
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=[\"Z\"]);")
    );
    let (edges, ..) = blend("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=TOP);");
    assert_eq!(edges, TOP);
    let (edges, kind, ..) =
        blend("include <BOSL2/std.scad>\ncuboid(10, chamfer=1, edges=BACK+RIGHT);");
    assert_eq!(
        edges,
        EdgeSet([
            [false, false, false, false],
            [false, false, false, false],
            [false, false, false, true],
        ])
    );
    assert_eq!(kind, EdgeKind::Chamfer);
}

#[test]
fn an_undefined_edge_name_is_refused_not_widened_to_all() {
    let d = diag("cuboid(10, rounding=2, edges=TOP);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`edges=`"), "{}", d.message);
    assert!(d.message.contains("undef"), "{}", d.message);
    assert!(
        import(
            "include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=TOP);",
            "."
        )
        .is_ok(),
        "the BOSL2 spelling is the one the importer accepts"
    );
}

#[test]
fn cuboid_edges_takes_a_list_and_a_canonical_array() {
    let (edges, ..) = blend("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=[TOP,FRONT]);");
    assert_eq!(edges, TOP.union(FRONT));
    let (edges, ..) = blend("cuboid(10, rounding=2, edges=[[1,1,1,1],[1,1,1,1],[1,1,1,1]]);");
    assert_eq!(edges, EdgeSet::ALL);
    let (edges, ..) = blend("cuboid(10, rounding=2, edges=[[1,0,0,0],[0,0,0,0],[0,0,0,0]]);");
    assert_eq!(edges, BOTTOM_FRONT);
    assert_eq!(
        json("cuboid(10, rounding=2, edges=[0,-1,-1]);"),
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=BOTTOM+FRONT);")
    );
}

#[test]
fn cuboid_except_removes_edges_from_the_default_all() {
    let (edges, ..) = blend("include <BOSL2/std.scad>\ncuboid(10, rounding=2, except=BOTTOM);");
    assert_eq!(edges, EdgeSet::ALL.difference(BOTTOM));
    assert_eq!(
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, except=BOTTOM);"),
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=\"ALL\", except=[BOTTOM]);")
    );
    let (edges, ..) = blend(
        "include <BOSL2/std.scad>\n\
         cuboid(10, rounding=2, edges=[TOP,FRONT], except=BOTTOM+FRONT);",
    );
    assert_eq!(edges, TOP.union(FRONT).difference(BOTTOM_FRONT));
    let (edges, ..) =
        blend("include <BOSL2/std.scad>\ncuboid(10, rounding=2, except_edges=BOTTOM);");
    assert_eq!(edges, EdgeSet::ALL.difference(BOTTOM));
}

#[test]
fn cuboid_edges_none_rounds_nothing() {
    assert_eq!(
        json("cuboid(10, rounding=2, edges=\"NONE\");"),
        json("translate([-5, -5, -5]) cube(10);")
    );
    assert_eq!(
        json("include <BOSL2/std.scad>\ncuboid(10, rounding=2, except=\"ALL\");"),
        json("translate([-5, -5, -5]) cube(10);")
    );
}

#[test]
fn cuboid_trimcorners_false_is_refused_when_it_would_round() {
    for src in [
        "cuboid(10, rounding=2, trimcorners=false);",
        "include <BOSL2/std.scad>\ncuboid(10, rounding=2, edges=TOP, trimcorners=false);",
        "cuboid(10, chamfer=2, trimcorners=false);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains("trimcorners"), "{src} -> {}", d.message);
    }
}

#[test]
fn cuboid_trimcorners_false_without_a_rounding_is_the_plain_cube() {
    assert_eq!(
        json("cuboid(10, trimcorners=false);"),
        json("translate([-5, -5, -5]) cube(10);")
    );
}

#[test]
fn cuboid_fit_check_follows_the_selected_edges() {
    let d = diag("include <BOSL2/std.scad>\ncuboid([2, 4, 6], rounding=2, edges=TOP);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("fit"), "{}", d.message);
    assert!(
        d.message.contains("X axis"),
        "BOSL2 asserts on the X axis for this one: {}",
        d.message
    );
    let (edges, _, size) =
        blend("include <BOSL2/std.scad>\ncuboid([2, 4, 6], rounding=1, edges=TOP);");
    assert_eq!(edges, TOP);
    assert_eq!(size, 1.0);
}

#[test]
fn cuboid_edges_subset_of_the_wrong_shape_is_refused_not_widened_to_all() {
    let d = diag("cuboid([2, 4, 6], rounding=1, edges=[0, 1]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("edges"), "{}", d.message);
    let d = diag("cuboid([2, 4, 6], rounding=1, except=[0, 1]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("except"), "{}", d.message);
}

#[test]
fn bad_cuboid_edge_sets_are_named_refusals() {
    for src in [
        "cuboid(10, rounding=2, edges=\"nonsense\");",
        "cuboid(10, rounding=2, edges=1);",
        "cuboid(10, rounding=2, edges=[0, 0, 2]);",
        "cuboid(10, rounding=2, edges=[1, 0, 0, 0]);",
        "cuboid(10, rounding=2, except=no_such_edge_set);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.starts_with("cuboid():"), "{src} -> {}", d.message);
    }
    let d = diag("cuboid(10, rounding=2, edges=\"nonsense\");");
    assert!(d.message.contains("nonsense"), "{}", d.message);
    let d = diag("cuboid(10, rounding=2, edges=[0, 0, 2]);");
    assert!(d.message.contains("component 3"), "{}", d.message);
    let d = diag("cuboid(10, rounding=2, except=no_such_edge_set);");
    assert!(d.message.contains("undef"), "{}", d.message);
}

#[test]
fn cuboid_anchor_translates_by_the_half_extents() {
    assert_eq!(
        json("cuboid([2, 4, 6], anchor=[-1, -1, -1]);"),
        json("cube([2, 4, 6]);")
    );
    assert_eq!(
        offset("cuboid([2, 4, 6], anchor=[0, 0, 1]);"),
        [-1.0, -2.0, -6.0]
    );
    assert_eq!(
        offset("cuboid([2, 4, 6], anchor=[1, 0, 0]);"),
        [-2.0, -2.0, -3.0]
    );
    assert_eq!(
        json("cuboid([2, 4, 6], anchor=[0, 0, 0]);"),
        json("cuboid([2, 4, 6]);")
    );
}

#[test]
fn cuboid_center_false_puts_the_min_corner_at_the_origin() {
    assert_eq!(
        json("cuboid([2, 4, 6], center=false);"),
        json("cube([2, 4, 6]);")
    );
}

#[test]
fn cuboid_spin_rotates_about_z_after_anchoring() {
    assert_eq!(
        json("cuboid([2, 4, 6], spin=90);"),
        json("rotate([0, 0, 90]) translate([-1, -2, -3]) cube([2, 4, 6]);")
    );
}

#[test]
fn bad_cuboid_arguments_are_named_refusals() {
    let d = diag("cuboid([2, 4, 6], rounding=2);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("fit"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], rounding=1, chamfer=1);");
    assert!(d.message.contains("rounding"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], rounding=-1);");
    assert!(d.message.contains("negative"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], p1=[0, 0, 0]);");
    assert!(d.message.contains("p1"), "{}", d.message);

    let d = diag("cuboid(2, anchor=[2, 0, 0]);");
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("cuboid(2, nonsense=1);");
    assert!(d.message.contains("nonsense"), "{}", d.message);
}

#[test]
fn extra_positional_arguments_are_refused_not_ignored() {
    let d = diag("cuboid([2, 4, 6], [0, 0, 0]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("positional"), "{}", d.message);

    let d = diag("cyl(10, 3, true, 5);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("positional"), "{}", d.message);

    let d = diag("cyl(h=1, l=2, r=1);");
    assert!(d.message.contains("only one"), "{}", d.message);
}

#[test]
fn cyl_is_centred_on_z_by_default() {
    assert_eq!(
        json("cyl(h=10, r=3);"),
        json("translate([0, 0, -5]) cylinder(h=10, r=3);")
    );
    assert_eq!(json("cyl(10, 3);"), json("cyl(h=10, r=3);"));
    assert_eq!(json("cyl(h=4, d=6);"), json("cyl(h=4, r=3);"));
}

#[test]
fn cyl_center_false_sits_on_the_origin() {
    assert_eq!(
        json("cyl(h=10, r=3, center=false);"),
        json("cylinder(h=10, r=3);")
    );
    assert_eq!(
        json("cyl(h=10, r=3, anchor=[0, 0, -1]);"),
        json("cyl(h=10, r=3, center=false);")
    );
}

#[test]
fn cyl_becomes_a_cone_when_the_radii_differ() {
    assert_eq!(
        json("cyl(h=10, r1=3, r2=1);"),
        json("translate([0, 0, -5]) cylinder(h=10, r1=3, r2=1);")
    );
    assert_eq!(
        offset("cyl(h=10, r=3, anchor=[0, 0, 1]);"),
        [0.0, 0.0, -10.0]
    );
}

#[test]
fn cyl_chamfered_or_rounded_ends_are_refused() {
    for (src, arg) in [
        ("cyl(h=10, r=3, realign=true);", "realign"),
        ("cyl(h=10, r=3, $fn=40, circum=true);", "circum"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn cyl_rounded_ends_lower_to_a_revolved_profile() {
    let t = scene("cyl(h=10, r=3, rounding=1, $fn=64);");
    let extrude = match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(
                offset,
                &[0.0, 0.0, -5.0],
                "the profile is built from z = 0 up, so the centre anchor shifts it down"
            );
            *child
        }
        other => panic!("expected a Translate, got {other:?}"),
    };
    let polygon = match t.nodes.get(&extrude).expect("a RotateExtrude") {
        Op::RotateExtrude {
            child,
            angle,
            segments,
        } => {
            assert_eq!(*angle, 360.0);
            assert_eq!(
                *segments, 64,
                "BOSL2 revolves the profile with `segs(max(r1, r2))`"
            );
            *child
        }
        other => panic!("expected a RotateExtrude, got {other:?}"),
    };
    match t.nodes.get(&polygon).expect("a Polygon") {
        Op::Polygon { points } => {
            assert_eq!(
                points.len(),
                34,
                "`$fn=64` samples each 90 degree end arc with ceil(64*90/360) = 16 chords"
            );
            assert_eq!(
                points.first(),
                Some(&[0.0, 0.0]),
                "the profile closes on the axis"
            );
            assert_eq!(
                points.last(),
                Some(&[0.0, 10.0]),
                "and again at the far end"
            );
            let scale = (PI / 64.0).cos();
            assert!(
                (points[1][0] - 2.0).abs() < 1e-9 && (points[1][1] - 0.0).abs() < 1e-9,
                "the fillet meets the bottom face one radius in, at {:?}",
                points[1]
            );
            assert!(
                (points[16][0] - 3.0).abs() < 1e-9 && (points[16][1] - scale).abs() < 1e-9,
                "and the wall one radius up the corner, at {:?}; BOSL2 measures a rounding along \
                 the corner edge, so the profile sits `cos(180/$fn)` of it up the face",
                points[16]
            );
            assert!(
                (points[17][1] - (10.0 - scale)).abs() < 1e-9,
                "the top fillet mirrors it, at {:?}",
                points[17]
            );
            assert!(
                points.iter().all(|p| p[0] >= 0.0),
                "a profile for rotate_extrude never crosses the axis"
            );
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
    assert_eq!(
        json("cyl(h=10, r=3, rounding=1, $fn=64);"),
        json("cyl(h=10, r=3, rounding1=1, rounding2=1, $fn=64);"),
        "`rounding` is `rounding1` and `rounding2` together"
    );
}

#[test]
fn cyl_chamfer_cuts_the_named_end_at_45_degrees() {
    assert_profile(
        &revolved_profile("cyl(h=10, r=3, chamfer=1, $fn=64);"),
        &[
            [0.0, 0.0],
            [2.0, 0.0],
            [3.0, 1.0],
            [3.0, 9.0],
            [2.0, 10.0],
            [0.0, 10.0],
        ],
        "cyl(h=10, r=3, chamfer=1)",
    );
    assert_profile(
        &revolved_profile("cyl(h=10, r=3, chamfer1=1, $fn=64);"),
        &[[0.0, 0.0], [2.0, 0.0], [3.0, 1.0], [3.0, 10.0], [0.0, 10.0]],
        "cyl(h=10, r=3, chamfer1=1), whose cut is on the end the profile reaches first",
    );
    assert_profile(
        &revolved_profile("cyl(h=10, r=3, chamfer2=1, $fn=64);"),
        &[[0.0, 0.0], [3.0, 0.0], [3.0, 9.0], [2.0, 10.0], [0.0, 10.0]],
        "cyl(h=10, r=3, chamfer2=1), whose cut is on the top",
    );
    assert_eq!(
        json("cyl(h=10, r=3, chamfer=1, $fn=64);"),
        json(
            "translate([0, 0, -5]) rotate_extrude($fn=64) \
             polygon([[0, 0], [2, 0], [3, 1], [3, 9], [2, 10], [0, 10]]);"
        )
    );
    assert_profile(
        &revolved_profile("cyl(h=10, r=3, chamfer1=1, chamfer2=2, $fn=64);"),
        &[
            [0.0, 0.0],
            [2.0, 0.0],
            [3.0, 1.0],
            [3.0, 8.0],
            [1.0, 10.0],
            [0.0, 10.0],
        ],
        "cyl(h=10, r=3, chamfer1=1, chamfer2=2), a different cut at each end",
    );
    assert_eq!(
        json("cyl(h=10, r=3, chamfer=1, anchor=[0, 0, -1]);"),
        json("cyl(h=10, r=3, chamfer=1, center=false);"),
        "the profile is built from z = 0, so a bottom anchor leaves it where it is"
    );
    assert_eq!(
        offset("cyl(h=10, r=3, chamfer=1, anchor=[0, 0, 1]);"),
        [0.0, 0.0, -10.0]
    );
}

#[test]
fn cyl_chamfer_angle_is_bosl2s_chamfang() {
    let profile = revolved_profile("cyl(h=10, r=3, chamfer=1, chamfang=30, $fn=360);");
    let steep = 1.0 / 60.0_f64.to_radians().sin() * 30.0_f64.to_radians().sin();
    assert_eq!(profile.len(), 6);
    assert_eq!(
        profile[1],
        [2.0, 0.0],
        "the radial cut is still the chamfer size"
    );
    assert!(
        (profile[2][1] - steep).abs() < 1e-12,
        "a 30 degree chamfer climbs 1/sin(60)*sin(30) = {steep} of the face, got {}",
        profile[2][1]
    );
    assert!((profile[3][1] - (10.0 - steep)).abs() < 1e-12);
    assert_eq!(
        revolved_profile("cyl(h=10, r=3, chamfer=1, chamfang=30, $fn=360);"),
        revolved_profile(
            "cyl(h=10, r=3, chamfer1=1, chamfer2=1, chamfang1=30, chamfang2=30, $fn=360);"
        )
    );
    assert_openscad_volume(
        revolved_volume(&revolved_profile(
            "cyl(h=10, r=3, chamfer=1, chamfang=30, $fn=360);",
        )),
        273.055879,
        "cyl(h=10, r=3, chamfer=1, chamfang=30)",
    );
}

#[test]
fn cyl_rounded_volume_matches_openscad() {
    assert_openscad_volume(
        revolved_volume(&revolved_profile("cyl(h=10, r=3, rounding=1, $fn=360);")),
        275.240371,
        "cyl(h=10, r=3, rounding=1)",
    );
    assert_openscad_volume(
        revolved_volume(&revolved_profile("cyl(h=10, r=3, rounding1=1, $fn=360);")),
        278.984678,
        "cyl(h=10, r=3, rounding1=1)",
    );
    assert_eq!(
        revolved_profile("cyl(h=10, r=3, rounding1=1, $fn=360);").len(),
        93,
        "one rounded end of 90 chords, one square end, and the two axis points"
    );
    assert_openscad_volume(
        revolved_volume(&revolved_profile(
            "cyl(h=10, r=3, chamfer=1, rounding2=0.5, $fn=360);",
        )),
        273.378096,
        "cyl(h=10, r=3, chamfer=1, rounding2=0.5)",
    );
}

#[test]
fn cyl_negative_rounding_flares_the_profile_past_the_radius() {
    let profile = revolved_profile("cyl(h=10, r=3, rounding=-0.5, $fn=360);");
    let widest = profile
        .iter()
        .fold(f64::MIN, |widest, point| widest.max(point[0]));
    assert!(
        widest > 3.0,
        "a negative rounding adds material, so the profile runs past the 3 radius: {widest}"
    );
    assert!(
        widest < 3.5 + 1e-9,
        "and no further than the rounding radius: {widest}"
    );
    assert_eq!(profile.len(), 182);
    assert_openscad_volume(
        revolved_volume(&profile),
        284.827076,
        "cyl(h=10, r=3, rounding=-0.5)",
    );
}

#[test]
fn cyl_conical_ends_round_along_the_cone_face() {
    let profile = revolved_profile("cyl(h=10, r1=3, r2=1, rounding=1, $fn=360);");
    assert_eq!(profile.len(), 183, "two 90 degree arcs of 90 chords each");
    assert!(
        profile.iter().all(|p| p[0] <= 3.0 + 1e-9 && p[0] >= 0.0),
        "the cone stays inside its base radius"
    );
    assert_openscad_volume(
        revolved_volume(&profile),
        129.793341,
        "cyl(h=10, r1=3, r2=1, rounding=1)",
    );
}

#[test]
fn cyl_end_treatments_that_do_not_fit_are_refused() {
    let d = diag("cyl(h=10, r=0.5, rounding=1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("rounding1"), "{}", d.message);
    assert!(d.message.contains("fit"), "{}", d.message);

    let d = diag("cyl(h=1, r=3, rounding=1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("fit"), "{}", d.message);

    let d = diag("cyl(h=10, r=3, chamfer1=1, rounding1=1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("chamfer1"), "{}", d.message);
    assert!(d.message.contains("rounding1"), "{}", d.message);

    let d = diag("cyl(h=10, r=3, chamfer=1, rounding=1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("chamfer"), "{}", d.message);
    assert!(d.message.contains("rounding"), "{}", d.message);

    let d = diag("cyl(h=10, r=3, chamfer=1, chamfang=120);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("chamfang1"), "{}", d.message);

    let d = diag("cyl(h=10, r=3, rounding=\"big\");");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("rounding"), "{}", d.message);
}

#[test]
fn cyl_end_options_the_importer_does_not_build_are_refused_by_name() {
    for (src, arg) in [
        ("cyl(h=10, r=3, rounding=1, from_end=true);", "from_end"),
        ("cyl(h=10, r=3, rounding=1, from_end1=true);", "from_end1"),
        ("cyl(h=10, r=3, rounding=1, teardrop=true);", "teardrop"),
        ("cyl(h=10, r=3, rounding=1, clip_angle=45);", "clip_angle"),
        ("cyl(h=10, r=3, rounding=1, shift=[1, 0]);", "shift"),
        ("cyl(h=10, r=3, rounding=1, texture=\"dots\");", "texture"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn tube_end_chamfers_lower_to_two_revolved_profiles() {
    let (outer, inner) = revolved_difference("tube(h=10, od=8, id=6, ochamfer1=1, $fn=360);");
    assert_profile(
        &outer,
        &[
            [0.0, -5.0],
            [3.0, -5.0],
            [4.0, -4.0],
            [4.0, 5.0],
            [0.0, 5.0],
        ],
        "the outer profile is centred, because the tube body already is",
    );
    assert_profile(
        &inner,
        &[
            [0.0, -6.0],
            [3.0, -6.0],
            [3.0, -5.0],
            [3.0, 5.0],
            [3.0, 6.0],
            [0.0, 6.0],
        ],
        "the bore is extended 1 past each end so the difference cuts clean through",
    );
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        208.381733,
        "tube(h=10, od=8, id=6, ochamfer1=1)",
    );
    assert_eq!(
        offset("tube(h=10, od=8, id=6, ochamfer1=1, anchor=[0, 0, -1]);"),
        [0.0, 0.0, 5.0],
        "the tube body is centred, so a bottom anchor lifts it"
    );
    assert_eq!(
        json("tube(h=10, od=8, id=6, ochamfer1=1, $fn=360);"),
        json(
            "difference() { rotate_extrude($fn=360) \
             polygon([[0, -5], [3, -5], [4, -4], [4, 5], [0, 5]]); \
             rotate_extrude($fn=360) \
             polygon([[0, -6], [3, -6], [3, -5], [3, 5], [3, 6], [0, 6]]); }"
        )
    );
}

#[test]
fn tube_inner_chamfer_opens_the_bore_from_the_inside() {
    let (outer, inner) = revolved_difference("tube(h=10, od=8, id=6, ichamfer1=1, $fn=360);");
    assert_profile(
        &outer,
        &[[0.0, -5.0], [4.0, -5.0], [4.0, 5.0], [0.0, 5.0]],
        "`ichamfer1` leaves the outside square",
    );
    assert_profile(
        &inner,
        &[
            [0.0, -6.0],
            [4.0, -6.0],
            [4.0, -5.0],
            [3.0, -4.0],
            [3.0, 5.0],
            [3.0, 6.0],
            [0.0, 6.0],
        ],
        "a positive `ichamfer1` widens the bore to 4 at the bottom and returns to 3 one up",
    );
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        209.428877,
        "tube(h=10, od=8, id=6, ichamfer1=1)",
    );
    let (_, top) = revolved_difference("tube(h=10, od=8, id=6, ichamfer2=1, $fn=360);");
    assert_profile(
        &top,
        &[
            [0.0, -6.0],
            [3.0, -6.0],
            [3.0, -5.0],
            [3.0, 4.0],
            [4.0, 5.0],
            [4.0, 6.0],
            [0.0, 6.0],
        ],
        "`ichamfer2` mirrors it to the top",
    );
    assert_openscad_volume(
        tube_volume(
            &revolved_difference("tube(h=10, od=8, id=6, ichamfer2=1, $fn=360);").0,
            &top,
            10.0,
        ),
        209.428877,
        "tube(h=10, od=8, id=6, ichamfer2=1)",
    );
}

#[test]
fn tube_rounding_rounds_the_outside_and_flares_the_bore() {
    let (outer, inner) = revolved_difference("tube(h=10, od=10, id=6, rounding=1, $fn=360);");
    assert_eq!(outer.len(), 182, "two rounded outer ends");
    assert_eq!(inner.len(), 184, "and two flared ends inside");
    assert!(
        profile_radius(&inner, -5.0) > 3.0,
        "a positive `rounding` on a tube flares the bore outward at the end, as BOSL2's negative \
         inner rounding does: {}",
        profile_radius(&inner, -5.0)
    );
    assert!(
        (profile_radius(&inner, 0.0) - 3.0).abs() < 1e-9,
        "and leaves the middle of the bore alone"
    );
    assert!(
        profile_radius(&outer, -5.0) < 5.0,
        "while the outer end is rounded away"
    );
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        481.052994,
        "tube(h=10, od=10, id=6, rounding=1)",
    );
    let (outer, inner) = revolved_difference("tube(h=10, od=8, id=6, rounding=1, $fn=360);");
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        202.930404,
        "tube(h=10, od=8, id=6, rounding=1)",
    );
}

#[test]
fn tube_chamfer_cuts_both_ends_straight() {
    let (outer, inner) = revolved_difference("tube(h=10, od=8, id=6, chamfer=1, $fn=360);");
    assert_profile(
        &outer,
        &[
            [0.0, -5.0],
            [3.0, -5.0],
            [4.0, -4.0],
            [4.0, 4.0],
            [3.0, 5.0],
            [0.0, 5.0],
        ],
        "a plain `chamfer` reaches both ends through BOSL2's ochamfer list",
    );
    assert_profile(
        &inner,
        &[
            [0.0, -6.0],
            [4.0, -6.0],
            [4.0, -5.0],
            [3.0, -4.0],
            [3.0, 4.0],
            [4.0, 5.0],
            [4.0, 6.0],
            [0.0, 6.0],
        ],
        "and cuts the bore the other way, because an inner chamfer is a negative rounding",
    );
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        186.915273,
        "tube(h=10, od=8, id=6, chamfer=1)",
    );
}

#[test]
fn tube_end_treatments_can_be_mixed_end_by_end() {
    let (outer, inner) =
        revolved_difference("tube(h=10, od=8, id=6, ochamfer1=2, ichamfer2=1, $fn=360);");
    assert_profile(
        &outer,
        &[
            [0.0, -5.0],
            [2.0, -5.0],
            [4.0, -3.0],
            [4.0, 5.0],
            [0.0, 5.0],
        ],
        "the xmas tree collar's outer chamfer",
    );
    assert_profile(
        &inner,
        &[
            [0.0, -6.0],
            [3.0, -6.0],
            [3.0, -5.0],
            [3.0, 4.0],
            [4.0, 5.0],
            [4.0, 6.0],
            [0.0, 6.0],
        ],
        "and its inner chamfer on the other end",
    );
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        175.920257,
        "tube(h=10, od=8, id=6, ochamfer1=2, ichamfer2=1), the xmas tree collar's profile",
    );
}

#[test]
fn tube_ifn_sizes_the_inner_profile_and_rounding_fn_the_arcs() {
    let (_, inner) = revolved_difference("tube(h=10, od=8, id=6, irounding1=1, ifn=8, $fn=360);");
    let (_, wide) = revolved_difference("tube(h=10, od=8, id=6, irounding1=1, $fn=360);");
    assert!(
        (inner.len() as isize - wide.len() as isize).abs() <= 1,
        "expected inner ({}) and wide ({}) profiles to match within 1 arc segment",
        inner.len(),
        wide.len()
    );
    assert!(
        inner
            .iter()
            .zip(&wide)
            .any(|(narrow, wide)| (narrow[1] - wide[1]).abs() > 1e-6),
        "`ifn` gives the inner profile its own side count, and BOSL2 measures the inner rounding \
         against that count: {inner:?} against {wide:?}"
    );
    let t = scene("tube(h=10, od=8, id=6, irounding1=1, ifn=8, $fn=360);");
    let difference = match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, .. } => *child,
        Op::Difference { .. } => t.root,
        other => panic!("expected a Translate or a Difference, got {other:?}"),
    };
    match t.nodes.get(&difference).expect("a Difference") {
        Op::Difference { right, .. } => match t.nodes.get(right) {
            Some(Op::RotateExtrude { segments, .. }) => assert_eq!(*segments, 8),
            other => panic!("expected a RotateExtrude, got {other:?}"),
        },
        other => panic!("expected a Difference, got {other:?}"),
    }
    let coarse =
        revolved_difference("tube(h=10, od=10, id=6, rounding=1, rounding_fn=12, $fn=360);").0;
    assert_eq!(
        coarse.len(),
        8,
        "`rounding_fn` samples the end arcs with 12 segments, so ceil(12*90/360) = 3 chords each"
    );
    let (outer, inner) =
        revolved_difference("tube(h=10, od=10, id=6, rounding=1, rounding_fn=12, $fn=360);");
    assert_openscad_volume(
        tube_volume(&outer, &inner, 10.0),
        473.187080,
        "tube(h=10, od=10, id=6, rounding=1, rounding_fn=12)",
    );
}

#[test]
fn tube_end_treatments_that_conflict_are_refused() {
    for (src, arg) in [
        ("tube(h=10, od=8, id=6, rounding=1, chamfer=1);", "rounding"),
        (
            "tube(h=10, od=8, id=6, ochamfer1=1, orounding1=1);",
            "ochamfer1",
        ),
        (
            "tube(h=10, od=8, id=6, ichamfer1=1, irounding1=1);",
            "ichamfer1",
        ),
        (
            "tube(h=10, od=8, id=6, rounding=1, teardrop=true);",
            "teardrop",
        ),
        (
            "tube(h=10, od=8, id=6, rounding=1, clip_angle=45);",
            "clip_angle",
        ),
        ("tube(h=10, od=8, id=6, rounding=1, shift=[1, 0]);", "shift"),
        ("tube(h=10, od=8, id=6, rounding=1, ifn=2);", "ifn"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn tube_is_an_annulus_extended_past_both_ends() {
    assert_eq!(
        json("tube(h=10, od=8, id=6);"),
        json(
            "difference() { translate([0, 0, -5]) cylinder(h=10, r=4); \
             translate([0, 0, -6]) cylinder(h=12, r=3); }"
        )
    );
    match root_op("tube(h=10, od=8, id=6);") {
        Op::Difference { left, right } => {
            let t = scene("tube(h=10, od=8, id=6);");
            assert!(matches!(t.nodes.get(&left), Some(Op::Translate { .. })));
            assert!(matches!(t.nodes.get(&right), Some(Op::Translate { .. })));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }
}

#[test]
fn tube_uses_or_ir_and_wall_too() {
    assert_eq!(
        json("tube(h=10, or=4, ir=3);"),
        json("tube(h=10, od=8, id=6);")
    );
    assert_eq!(
        json("tube(h=10, or=4, wall=1);"),
        json("tube(h=10, od=8, id=6);")
    );
}

#[test]
fn tube_anchor_moves_the_whole_difference() {
    assert_eq!(
        offset("tube(h=10, od=8, id=6, anchor=[0, 0, -1]);"),
        [0.0, 0.0, 5.0]
    );
    let t = scene("tube(h=10, od=8, id=6, anchor=[0, 0, -1]);");
    match t.nodes.get(&t.root) {
        Some(Op::Translate { child, .. }) => {
            assert!(matches!(t.nodes.get(child), Some(Op::Difference { .. })));
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn tube_with_differing_end_radii_is_refused() {
    for (src, arg) in [
        ("tube(h=10, od1=8, od2=6, id=4);", "od1"),
        ("tube(h=10, od=8, id=6, teardrop=true);", "teardrop"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn wedge_is_a_triangular_prism_in_its_min_corner() {
    let t = scene("wedge([4, 6, 8]);");
    let extrude = match t.nodes.get(&t.root).expect("a root op") {
        Op::Rotate { child, angles } => {
            assert_eq!(angles, &[0.0, 90.0, 0.0]);
            *child
        }
        other => panic!("expected a Rotate, got {other:?}"),
    };
    let polygon = match t.nodes.get(&extrude).expect("a LinearExtrude") {
        Op::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            assert_eq!(*height, 4.0);
            assert!(!*center);
            assert_eq!(*twist, 0.0);
            assert_eq!(*scale, [1.0, 1.0]);
            assert_eq!(*slices, 0);
            *child
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    };
    match t.nodes.get(&polygon).expect("a Polygon") {
        Op::Polygon { points } => {
            assert_eq!(points, &vec![[0.0, 0.0], [0.0, 6.0], [-8.0, 0.0]]);
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

#[test]
fn wedge_defaults_to_its_corner_and_anchors_elsewhere() {
    assert_eq!(
        json("wedge([4, 6, 8]);"),
        json("wedge([4, 6, 8], anchor=[-1, -1, -1]);")
    );
    assert_eq!(offset("wedge([4, 6, 8], center=true);"), [-2.0, -3.0, -4.0]);
    assert_eq!(
        json("wedge([4, 6, 8], anchor=[0, 0, 0]);"),
        json("translate([-2, -3, -4]) wedge([4, 6, 8]);")
    );
}

#[test]
fn pie_slice_is_a_polygon_sector_extruded_upwards() {
    let t = scene("pie_slice(h=5, r=10, ang=90);");
    let polygon = match t.nodes.get(&t.root).expect("a root op") {
        Op::LinearExtrude {
            child,
            height,
            center,
            scale,
            ..
        } => {
            assert_eq!(*height, 5.0);
            assert!(
                !*center,
                "the default anchor is BOTTOM, so it grows from z = 0"
            );
            assert_eq!(*scale, [1.0, 1.0]);
            *child
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    };
    match t.nodes.get(&polygon).expect("a Polygon") {
        Op::Polygon { points } => {
            assert_eq!(points.first(), Some(&[10.0, 0.0]));
            assert_eq!(points.last(), Some(&[0.0, 0.0]));
            assert!(
                points
                    .iter()
                    .any(|p| p[0].abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9),
                "the 90-degree ray is missing: {points:?}"
            );
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

#[test]
fn pie_slice_anchors_and_tapers() {
    assert_eq!(
        json("pie_slice(h=5, r=10, ang=90, anchor=[0, 0, -1]);"),
        json("pie_slice(h=5, r=10, ang=90);")
    );
    assert_eq!(
        offset("pie_slice(h=5, r=10, ang=90, center=true);"),
        [0.0, 0.0, -2.5]
    );
    match root_op("pie_slice(h=5, r1=10, r2=5, ang=90);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [0.5, 0.5]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn pie_slice_full_turn_is_refused() {
    let d = diag("pie_slice(h=5, r=10, ang=360);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("ang"), "{}", d.message);
}

#[test]
fn children_of_a_shape_module_are_unioned_with_it_not_dropped() {
    let j = json("cuboid(2) cube(1);");
    assert!(j.contains(r#""type":"Union""#), "{j}");
    assert!(j.contains(r#""type":"Cube","size":[1.0,1.0,1.0]"#), "{j}");
    let t = scene("cuboid(2) cube(1);");
    match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, &[-1.0, -1.0, -1.0]);
            assert!(matches!(t.nodes.get(child), Some(Op::Union { .. })));
        }
        other => panic!("expected the anchored cuboid to be a Translate, got {other:?}"),
    }
}
