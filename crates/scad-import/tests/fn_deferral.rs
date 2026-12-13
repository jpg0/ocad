use kernel_host::geometry::{OffsetJoin, Op};
use scad_import::{import, tree};

fn warnings(src: &str) -> Vec<String> {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .warnings
        .into_iter()
        .map(|w| w.message)
        .collect()
}

fn only(src: &str) -> String {
    let w = warnings(src);
    assert_eq!(w.len(), 1, "{src:?} should warn exactly once, got {w:?}");
    w[0].clone()
}

fn silent(src: &str) {
    let w = warnings(src);
    assert!(w.is_empty(), "{src:?} should not warn, got {w:?}");
}

fn mentions(message: &str, parts: &[&str]) {
    for part in parts {
        assert!(
            message.contains(part),
            "warning {message:?} does not mention {part:?}"
        );
    }
}

#[test]
fn a_hexagonal_cylinder_warns_by_name() {
    let message = only("cylinder(d=82/cos(30), h=17, $fn=6);");
    mentions(
        &message,
        &[
            "cylinder()",
            "`$fn`=6",
            "6 facets",
            "13.4% of the radius",
            "ADR §Facets",
            "different shape, not a coarser mesh",
        ],
    );
}

#[test]
fn a_hexagonal_sphere_warns_by_name() {
    let message = only("sphere(r=10, $fn=6);");
    mentions(&message, &["sphere()", "`$fn`=6", "6 facets", "13.4%"]);
}

#[test]
fn a_hexagonal_rotate_extrude_warns_by_name() {
    let message = only("rotate_extrude($fn=6) translate([10,0,0]) circle(r=2, $fn=24);");
    mentions(&message, &["rotate_extrude()", "`$fn`=6", "6 facets"]);
}

#[test]
fn a_hexagonal_round_offset_warns_by_name() {
    let message = only("offset(r=30, $fn=6) square(10);");
    mentions(&message, &["offset()", "`$fn`=6", "6 facets"]);
}

#[test]
fn a_sharp_offset_does_not_warn() {
    silent("offset(delta=30, $fn=6) square(10);");
    silent("offset(delta=30, chamfer=true, $fn=6) square(10);");
}

#[test]
fn a_bosl2_cyl_with_a_chamfered_end_warns_by_name() {
    let message = only("include <BOSL2/std.scad>\ncyl(d=82/cos(30), h=17, $fn=6, chamfer2=1.5);");
    mentions(&message, &["cyl()", "`$fn`=6", "6 facets"]);
}

#[test]
fn a_bosl2_cyl_without_an_end_treatment_warns_by_name() {
    let message = only("include <BOSL2/std.scad>\ncyl(d=82/cos(30), h=17, $fn=6);");
    mentions(&message, &["cyl()", "`$fn`=6", "6 facets"]);
}

#[test]
fn a_bosl2_tube_warns_by_name() {
    let message = only("include <BOSL2/std.scad>\ntube(od=20, id=10, h=10, $fn=6);");
    mentions(&message, &["tube()", "`$fn`=6", "6 facets"]);
    let rounded = only("include <BOSL2/std.scad>\ntube(od=20, id=10, h=10, $fn=6, rounding=2);");
    mentions(&rounded, &["tube()", "`$fn`=6", "6 facets"]);
}

#[test]
fn the_criterion_turns_over_between_twenty_two_and_twenty_three_facets() {
    let message = only("cylinder(r=10, h=1, $fn=22);");
    mentions(&message, &["22 facets"]);
    silent("cylinder(r=10, h=1, $fn=23);");
}

#[test]
fn coarse_requested_counts_stay_silent() {
    for facets in [24, 50, 80, 300, 360, 1000] {
        silent(&format!("cylinder(r=10, h=1, $fn={facets});"));
        silent(&format!("sphere(r=10, $fn={facets});"));
    }
    silent("cylinder(r=10, h=1, $fa=1);");
    silent("$fa=2; $fs=0.25; cylinder(d=15, h=3);");
    silent("$fa=2; $fs=0.25; cylinder(d=6, h=3);");
}

#[test]
fn the_default_resolution_is_not_a_request() {
    silent("cylinder(r=0.5, h=1);");
    silent("sphere(r=0.5);");
    silent("offset(r=0.5) square(4);");
    silent("rotate_extrude() translate([0.5,0,0]) square([1,1]);");
    silent("cylinder(r=10, h=1, $fa=12, $fs=2);");
    silent("cylinder(r=10, h=1, $fn=0);");
    silent("cylinder(r=10, h=1, $fn=-3);");
}

#[test]
fn fn_overrides_fa_and_fs() {
    let message = only("cylinder(r=5, h=1, $fn=6, $fa=1, $fs=0.1);");
    mentions(&message, &["`$fn`=6", "6 facets"]);
    silent("cylinder(r=5, h=1, $fn=0, $fa=1, $fs=0.1);");
}

#[test]
fn fa_and_fs_are_read_for_a_native_primitive() {
    let by_size = only("cylinder(r=2, h=1, $fs=1);");
    mentions(&by_size, &["13 facets", "`$fs`=1"]);
    let by_angle = only("cylinder(r=10, h=1, $fa=30);");
    mentions(&by_angle, &["12 facets", "`$fa`=30"]);
    silent("cylinder(r=1, h=1, $fs=0);");
    silent("cylinder(r=1, h=1, $fs=-5);");
}

#[test]
fn the_facet_count_is_rounded_up_like_openscad() {
    mentions(&only("cylinder(r=10, h=1, $fn=6.5);"), &["7 facets"]);
    mentions(&only("cylinder(r=10, h=1, $fn=2);"), &["3 facets"]);
    mentions(&only("cylinder(r=10, h=1, $fn=3);"), &["3 facets"]);
}

#[test]
fn rotate_extrude_derives_the_count_from_the_profile_radius() {
    let near = only("rotate_extrude($fs=5) translate([1,0,0]) square([2,1]);");
    mentions(&near, &["5 facets", "`$fs`=5"]);
    silent("rotate_extrude($fs=5) translate([100,0,0]) square([2,1]);");
}

#[test]
fn rotate_extrude_fn_beats_the_profile_radius() {
    let message = only("rotate_extrude($fn=6) translate([100,0,0]) square([2,1]);");
    mentions(&message, &["`$fn`=6", "6 facets"]);
}

#[test]
fn the_warning_names_every_deferred_primitive_it_covers() {
    let cases = [
        ("cylinder(r=10, h=1, $fn=6);", "cylinder()"),
        ("sphere(r=10, $fn=6);", "sphere()"),
        (
            "rotate_extrude($fn=6) translate([10,0,0]) square([2,1]);",
            "rotate_extrude()",
        ),
        ("offset(r=30, $fn=6) square(10);", "offset()"),
        ("include <BOSL2/std.scad>\ncyl(d=10, h=10, $fn=6);", "cyl()"),
        (
            "include <BOSL2/std.scad>\ntube(od=20, id=10, h=10, $fn=6);",
            "tube()",
        ),
    ];
    for (src, primitive) in cases {
        mentions(&only(src), &[primitive]);
    }
}

#[test]
fn repeated_instances_of_the_same_primitive_warn_once() {
    let src = "module hex() cylinder(r=1, h=1, $fn=6);\nfor (i=[0:5]) translate([i*3,0,0]) hex();";
    let w = warnings(src);
    assert_eq!(
        w.len(),
        1,
        "a repeated primitive should warn once, got {w:?}"
    );
    mentions(&w[0], &["cylinder()", "6 facets"]);
}

#[test]
fn deferring_the_resolution_leaves_the_tree_untouched() {
    let plain = tree::to_json(
        &import("cylinder(r=1, h=1);", ".").expect("import").shape,
        15.0,
    );
    let faceted = tree::to_json(
        &import("cylinder(r=1, h=1, $fn=6);", ".")
            .expect("import")
            .shape,
        15.0,
    );
    assert_eq!(plain, faceted, "`$fn` must not reach the Geometry tree");

    let imported = import(
        "rotate_extrude($fn=6) translate([10,0,0]) square([2,1]);",
        ".",
    )
    .expect("import");
    let t = tree::to_tree(&imported.shape);
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::RotateExtrude { segments, .. } => assert_eq!(
            segments, 6,
            "the importer still passes the segment count; only the Kernel ignores it"
        ),
        other => panic!("expected a RotateExtrude, got {other:?}"),
    }

    let imported = import("offset(r=2, $fn=6) square(4);", ".").expect("import");
    let t = tree::to_tree(&imported.shape);
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Offset {
            delta,
            segments,
            join,
            ..
        } => {
            assert_eq!(delta, 2.0);
            assert_eq!(segments, 6);
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
}
