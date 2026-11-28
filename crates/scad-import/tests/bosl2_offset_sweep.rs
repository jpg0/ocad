use std::f64::consts::FRAC_1_SQRT_2;

use kernel_host::geometry::{LoftLayer, OffsetJoin, Op};
use scad_import::{import, tree, Diag};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn root_op(src: &str) -> Op {
    let t = tree::to_tree(&shape(src));
    t.nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?} produced no root op"))
}

fn difference(src: &str) -> (Op, Op, Vec<[f64; 2]>) {
    let t = tree::to_tree(&shape(src));
    let Some(Op::Difference { left, right }) = t.nodes.get(&t.root).cloned() else {
        panic!("expected a Difference, got {:?}", t.nodes.get(&t.root));
    };
    let outer = t.nodes.get(&left).cloned().expect("the outer offset");
    let inner = t.nodes.get(&right).cloned().expect("the inner offset");
    let child = match &outer {
        Op::Offset { child, .. } => child,
        other => panic!("expected an Offset, got {other:?}"),
    };
    let points = match t.nodes.get(child) {
        Some(Op::Polygon { points }) => points.clone(),
        other => panic!("expected the offset's child to be a Polygon, got {other:?}"),
    };
    (outer, inner, points)
}

fn offset_delta(op: &Op) -> f64 {
    match op {
        Op::Offset { delta, .. } => *delta,
        other => panic!("expected an Offset, got {other:?}"),
    }
}

fn offset_join(op: &Op) -> OffsetJoin {
    match op {
        Op::Offset { join, .. } => *join,
        other => panic!("expected an Offset, got {other:?}"),
    }
}

fn offset_segments(op: &Op) -> u32 {
    match op {
        Op::Offset { segments, .. } => *segments,
        other => panic!("expected an Offset, got {other:?}"),
    }
}

fn profile(src: &str) -> String {
    let message = diag(&format!("assert(false, str({src}));")).message;
    message
        .strip_prefix("assertion failed: ")
        .unwrap_or_else(|| panic!("unexpected diagnostic {message:?}"))
        .to_string()
}

fn profile_number(profile: &str, key: &str) -> f64 {
    let items: Vec<&str> = profile
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(", ")
        .collect();
    let at = items
        .iter()
        .position(|item| *item == key)
        .unwrap_or_else(|| panic!("no `{key}` in {profile}"));
    items[at + 1]
        .parse()
        .unwrap_or_else(|_| panic!("`{key}` is not a number in {profile}"))
}

fn spec(r: f64, angle: f64) -> String {
    format!("[for, offset_sweep, type, circle, r, {r}, angle, {angle}]")
}

fn close(got: f64, want: f64) {
    assert!((got - want).abs() < 1e-9, "{got} is not {want}");
}

#[test]
fn os_circle_matches_the_profile_the_corpus_calls_use() {
    assert_eq!(profile("os_circle(r=1.5)"), spec(1.5, 90.0));
    assert_eq!(profile("os_circle(r=1)"), spec(1.0, 90.0));
    assert_eq!(profile("os_circle(r=1.25)"), spec(1.25, 90.0));
    assert_eq!(profile("os_circle(r=-1.25)"), spec(-1.25, 90.0));
}

#[test]
fn os_circle_is_a_flat_key_value_list_bosl2_can_read_as_a_struct() {
    assert_eq!(profile("is_list(os_circle(r=1.5))"), "true");
    assert_eq!(profile("len(os_circle(r=1.5))"), "8");
    assert_eq!(profile("is_string(os_circle(r=1.5)[0])"), "true");
    assert_eq!(profile("is_num(os_circle(r=1.5)[5])"), "true");
    assert_eq!(profile("os_circle(r=1.5)[0]"), "for");
    assert_eq!(profile("os_circle(r=1.5)[1]"), "offset_sweep");
    assert_eq!(profile("os_circle(r=1.5)[3]"), "circle");
}

#[test]
fn os_circle_derives_the_radius_and_angle_as_bosl2_does() {
    let empty = profile("os_circle()");
    assert_eq!(empty, "[for, offset_sweep, type, circle, angle, 90]");

    let height = profile("os_circle(h=3)");
    assert_eq!(height, spec(3.0, 90.0));

    let cut = profile("os_circle(cut=3)");
    assert_eq!(cut, spec(3.0 / (2.0f64.sqrt() - 1.0), 90.0));
    close(profile_number(&cut, "r"), 7.242640687119285);

    let clipped = profile("os_circle(r=6, h=3)");
    close(profile_number(&clipped, "r"), 6.0);
    close(profile_number(&clipped, "angle"), 30.0);

    let clipped_radius = profile("os_circle(r=6, clip_angle=50)");
    assert_eq!(clipped_radius, spec(6.0, 50.0));

    let clipped_height = profile("os_circle(h=6, clip_angle=50)");
    close(profile_number(&clipped_height, "r"), 7.832443735993672);
    close(profile_number(&clipped_height, "angle"), 50.0);

    let clipped_cut = profile("os_circle(cut=2, clip_angle=50)");
    close(profile_number(&clipped_cut, "r"), 4.828427124746189);
    close(profile_number(&clipped_cut, "angle"), 50.0);

    let zero = profile("os_circle(r=0)");
    assert_eq!(zero, spec(0.0, 90.0));
}

#[test]
fn os_circle_passes_the_general_settings_through_and_drops_undefined_pairs() {
    assert_eq!(
        profile("os_circle(r=2, extra=1)"),
        "[for, offset_sweep, type, circle, r, 2, angle, 90, extra, 1]"
    );
    assert_eq!(
        profile("os_circle(r=2, check_valid=false, quality=2, steps=3)"),
        "[for, offset_sweep, type, circle, r, 2, angle, 90, check_valid, false, quality, 2, steps, 3]"
    );
    assert_eq!(
        profile("os_circle(r=2, offset=\"delta\")"),
        "[for, offset_sweep, type, circle, r, 2, angle, 90, offset, delta]"
    );
}

#[test]
fn os_circle_refuses_what_bosl2_asserts_on() {
    let both = diag("x = os_circle(r=2, cut=3);");
    assert!(both.message.contains("`r`"), "{}", both.message);
    assert!(both.message.contains("`cut`"), "{}", both.message);

    let heights = diag("x = os_circle(h=5, height=4);");
    assert!(heights.message.contains("`h`"), "{}", heights.message);
    assert!(heights.message.contains("`height`"), "{}", heights.message);

    let tall = diag("x = os_circle(r=1, h=2);");
    assert!(
        tall.message.contains("cannot be larger than the radius"),
        "{}",
        tall.message
    );

    let wide = diag("x = os_circle(r=2, clip_angle=95);");
    assert!(wide.message.contains("(0,90]"), "{}", wide.message);

    let ambiguous = diag("x = os_circle(r=2, h=1, clip_angle=30);");
    assert!(
        ambiguous.message.contains("exactly one"),
        "{}",
        ambiguous.message
    );

    let unknown = diag("x = os_circle(r=2, radius=3);");
    assert!(unknown.message.contains("`radius`"), "{}", unknown.message);
}

#[test]
fn offset_stroke_closed_sharp_is_the_region_between_two_sharp_offsets() {
    let (outer, inner, points) = difference(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, rounded=false, closed=true);",
    );
    assert_eq!(offset_delta(&outer), 1.0);
    assert_eq!(offset_delta(&inner), -1.0);
    assert_eq!(offset_join(&outer), OffsetJoin::Sharp);
    assert_eq!(offset_join(&inner), OffsetJoin::Sharp);
    assert_eq!(
        points,
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]
    );
}

#[test]
fn offset_stroke_rounds_with_the_round_join_by_default() {
    let (outer, inner, _) =
        difference("offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, closed=true);");
    assert_eq!(offset_delta(&outer), 1.0);
    assert_eq!(offset_delta(&inner), -1.0);
    assert_eq!(offset_join(&outer), OffsetJoin::Round);
    assert_eq!(offset_join(&inner), OffsetJoin::Round);
}

#[test]
fn offset_stroke_matches_the_corpus_calls_on_the_ellipse() {
    let (outer, inner, points) = difference(
        "curve = ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100);\n\
         offset_stroke(curve, width=[0,1], closed=true);",
    );
    assert_eq!(offset_delta(&outer), 1.0);
    assert_eq!(offset_delta(&inner), 0.0);
    assert_eq!(offset_join(&outer), OffsetJoin::Round);
    assert_eq!(points.len(), 100);

    let (outer, inner, _) = difference(
        "curve = ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100);\n\
         offset_stroke(curve, width=[0,5], closed=true);",
    );
    assert_eq!(offset_delta(&outer), 5.0);
    assert_eq!(offset_delta(&inner), 0.0);
    assert_eq!(offset_join(&outer), OffsetJoin::Round);
}

#[test]
fn offset_stroke_orders_the_two_edges_of_a_width_list_largest_first() {
    let (outer, inner, _) = difference(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=[-1,2], rounded=false, closed=true);",
    );
    assert_eq!(offset_delta(&outer), 2.0);
    assert_eq!(offset_delta(&inner), -1.0);

    let (outer, inner, _) = difference(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=[-2,-1], rounded=false, closed=true);",
    );
    assert_eq!(offset_delta(&outer), -1.0);
    assert_eq!(offset_delta(&inner), -2.0);
}

#[test]
fn offset_stroke_keeps_a_chamfered_delta_offset_named_as_such() {
    let (outer, _, _) = difference(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, rounded=false, chamfer=true, \
closed=true);",
    );
    assert_eq!(offset_join(&outer), OffsetJoin::Chamfer);
}

#[test]
fn offset_stroke_reads_the_facet_count_for_a_round_join() {
    let (outer, _, _) =
        difference("offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, closed=true, $fn=8);");
    assert_eq!(offset_segments(&outer), 8);
    let (sharp, _, _) = difference(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, rounded=false, closed=true, $fn=8);",
    );
    assert_eq!(offset_segments(&sharp), 8);
}

#[test]
fn offset_stroke_applies_spin_as_a_rotation_about_z() {
    match root_op("offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, closed=true, spin=90);") {
        Op::Rotate { angles, .. } => assert_eq!(angles, [0.0, 0.0, 90.0]),
        other => panic!("expected a Rotate, got {other:?}"),
    }
    match root_op(
        "offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, closed=true, anchor=\"origin\");",
    ) {
        Op::Difference { .. } => {}
        other => panic!("expected a Difference, got {other:?}"),
    }
}

#[test]
fn offset_stroke_unions_its_children_into_the_stroke() {
    match root_op("offset_stroke([[0,0],[10,0],[10,10],[0,10]], width=2, closed=true) square(1);") {
        Op::Union { .. } => {}
        other => panic!("expected a Union, got {other:?}"),
    }
}

#[test]
fn offset_stroke_refuses_an_open_path_by_name() {
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=1);");
    assert!(d.message.contains("offset_stroke()"), "{}", d.message);
    assert!(d.message.contains("closed=true"), "{}", d.message);
}

#[test]
fn offset_stroke_refuses_the_end_treatments_a_closed_path_cannot_carry() {
    for (src, named) in [
        (
            "offset_stroke([[0,0],[10,0],[10,10]], width=1, closed=true, start=\"round\");",
            "`start`",
        ),
        (
            "offset_stroke([[0,0],[10,0],[10,10]], width=1, closed=true, end=\"pointed\");",
            "`end`",
        ),
    ] {
        let d = diag(src);
        assert!(d.message.contains(named), "{src}: {}", d.message);
    }
}

#[test]
fn offset_stroke_refuses_an_anchor_it_cannot_measure() {
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=1, closed=true, anchor=CENTER);");
    assert!(d.message.contains("`anchor`"), "{}", d.message);
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=1, closed=true, anchor=[0,1]);");
    assert!(d.message.contains("`anchor`"), "{}", d.message);
}

#[test]
fn offset_stroke_refuses_a_width_that_gives_the_stroke_no_span() {
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=[2,2], closed=true);");
    assert!(d.message.contains("no width"), "{}", d.message);
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=0, closed=true);");
    assert!(d.message.contains("no width"), "{}", d.message);
    let d = diag("offset_stroke([[0,0],[10,0],[10,10]], width=[1,2,3], closed=true);");
    assert!(d.message.contains("exactly 2 numbers"), "{}", d.message);
}

fn loft(src: &str) -> (Vec<[f64; 2]>, Vec<LoftLayer>, OffsetJoin, bool) {
    let t = tree::to_tree(&shape(src));
    let mut id = t.root;
    loop {
        match t.nodes.get(&id) {
            Some(Op::Loft {
                profile,
                layers,
                join,
                caps,
                ..
            }) => match profile {
                kernel_host::geometry::Profile2D::Points(pts) => {
                    return (pts.clone(), layers.clone(), *join, *caps)
                }
                other => panic!("expected Profile2D::Points, got {other:?}"),
            },
            Some(Op::Translate { child, .. }) | Some(Op::Rotate { child, .. }) => id = *child,
            other => panic!("expected a Loft, got {other:?}"),
        }
    }
}

fn breaks(layers: &[LoftLayer]) -> Vec<(f64, f64)> {
    layers.iter().map(|l| (l.delta, l.z)).collect()
}

fn square() -> &'static str {
    "[[0,0],[10,0],[10,10],[0,10]]"
}

#[test]
fn offset_sweep_builds_a_loft_of_the_layers_the_rim_offsets_it() {
    let (profile, layers, join, caps) = loft(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1));",
        square()
    ));
    assert_eq!(
        profile,
        vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]
    );
    assert_eq!(join, OffsetJoin::Round);
    assert!(caps);
    assert_eq!(
        breaks(&layers),
        vec![
            (-1.0, 0.0),
            (-0.90234375, 0.0048828125),
            (-0.8046875, 0.01953125),
            (-0.7099609375, 0.04296875),
            (-0.6171875, 0.076171875),
            (-0.5283203125, 0.1181640625),
            (-0.4443359375, 0.1689453125),
            (-0.365234375, 0.2265625),
            (-0.29296875, 0.29296875),
            (-0.2265625, 0.365234375),
            (-0.1689453125, 0.4443359375),
            (-0.1181640625, 0.5283203125),
            (-0.076171875, 0.6171875),
            (-0.04296875, 0.7099609375),
            (-0.01953125, 0.8046875),
            (-0.0048828125, 0.90234375),
            (0.0, 1.0),
            (0.0, 4.0),
        ]
    );
}

#[test]
fn offset_sweep_rounds_the_top_as_well_when_ends_gives_both_rims_one_treatment() {
    let ends = loft(&format!(
        "offset_sweep({}, height=4, ends=os_circle(r=1));",
        square()
    ))
    .1;
    let both = loft(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1), top=os_circle(r=1));",
        square()
    ))
    .1;
    assert_eq!(breaks(&ends), breaks(&both));
    assert_eq!(ends.len(), 34);
    assert_eq!(
        ends.first(),
        Some(&LoftLayer {
            delta: -1.0,
            z: 0.0
        })
    );
    assert_eq!(
        ends.last(),
        Some(&LoftLayer {
            delta: -1.0,
            z: 4.0
        })
    );
    assert_eq!(ends[16], LoftLayer { delta: 0.0, z: 1.0 });
    assert_eq!(ends[17], LoftLayer { delta: 0.0, z: 3.0 });

    let one = loft(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1));",
        square()
    ))
    .1;
    assert_eq!(one.len(), 18);
    assert_eq!(one[16], LoftLayer { delta: 0.0, z: 1.0 });
    assert_eq!(one[17], LoftLayer { delta: 0.0, z: 4.0 });
}

#[test]
fn offset_sweep_takes_steps_and_angle_from_the_call_when_the_profile_does_not_give_them() {
    let layers = loft(&format!(
        "offset_sweep({}, height=2, bottom=os_circle(r=1), top=os_circle(r=1), steps=5);",
        square()
    ))
    .1;
    assert_eq!(layers.len(), 12);
    assert_eq!(layers[0].delta, -1.0);
    assert_eq!(layers[0].z, 0.0);
    assert_eq!(layers[5], LoftLayer { delta: 0.0, z: 1.0 });
    assert_eq!(layers[6], LoftLayer { delta: 0.0, z: 1.0 });
    assert_eq!(layers[11].delta, -1.0);
    assert_eq!(layers[11].z, 2.0);

    let steps = loft(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1, steps=3));",
        square()
    ))
    .1;
    assert_eq!(steps.len(), 5);
    assert_eq!(
        steps[0],
        LoftLayer {
            delta: -1.0,
            z: 0.0
        }
    );
    assert_eq!(
        steps[2],
        LoftLayer {
            delta: -0.1337890625,
            z: 0.5
        }
    );
    assert_eq!(steps[3], LoftLayer { delta: 0.0, z: 1.0 });

    let angle = loft(&format!("offset_sweep({}, height=4, r=-1);", square())).1;
    assert_eq!(
        angle[0],
        LoftLayer {
            delta: 0.29296875,
            z: 0.0
        },
        "an os_circle() profile carries its own angle of 90 degrees, so the 45 degrees the \
         importer takes from the call shows up only when the call gives r itself"
    );

    let profile_angle = loft(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=-1));",
        square()
    ))
    .1;
    assert_eq!(
        profile_angle[0],
        LoftLayer { delta: 1.0, z: 0.0 },
        "os_circle() carries angle 90, which reaches 1-cos(90)"
    );
}

#[test]
fn offset_sweep_defaults_both_ends_to_the_calls_own_r_and_angle() {
    let (_, layers, _, _) = loft(&format!("offset_sweep({}, height=4, r=1);", square()));
    assert_eq!(layers.len(), 34);
    assert_eq!(
        layers[0],
        LoftLayer {
            delta: -0.29296875,
            z: 0.0
        }
    );
    assert_eq!(
        layers[16],
        LoftLayer {
            delta: 0.0,
            z: 0.70703125
        }
    );
    assert_eq!(
        layers[33],
        LoftLayer {
            delta: -0.29296875,
            z: 4.0
        }
    );
}

#[test]
fn offset_sweep_refuses_a_chamfered_or_mitered_profile_by_name() {
    for (profile, named) in [
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"offset\", \"delta\"]",
            "`offset`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"chamfer\", \"r\", 1]",
            "`type`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"smooth\", \"r\", 1]",
            "`type`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"joint\", 2]",
            "`joint`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"extra\", 1]",
            "`extra`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"quality\", 2]",
            "`quality`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"check_valid\", false]",
            "check_valid",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"points\", [[0,0]]]",
            "`points`",
        ),
        (
            "[\"for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1, \"wiggle\", 2]",
            "`wiggle`",
        ),
        (
            "[\"not for\", \"offset_sweep\", \"type\", \"circle\", \"r\", 1]",
            "BOSL2 struct",
        ),
        (
            "[\"for\", \"round_corners\", \"type\", \"circle\", \"r\", 1]",
            "another BOSL2 function",
        ),
        ("17", "os_circle()"),
    ] {
        let d = diag(&format!(
            "offset_sweep({}, height=4, bottom={profile});",
            square()
        ));
        assert!(
            d.message.contains(named),
            "{profile}: expected {named} in {}",
            d.message
        );
        assert!(d.message.contains("offset_sweep()"), "{}", d.message);
    }
}

#[test]
fn offset_sweep_takes_the_profiles_own_cut_as_a_radius() {
    let (_, layers, _, _) = loft(&format!(
        "offset_sweep({}, height=4, bottom=[\"for\", \"offset_sweep\", \"type\", \"circle\", \
\"cut\", 0.5]);",
        square()
    ));
    let radius = 0.5 / (2.0f64.sqrt() - 1.0);
    let deepest = radius * (std::f64::consts::FRAC_PI_4.cos() - 1.0);
    assert_eq!(
        layers[0],
        LoftLayer {
            delta: (deepest * 1024.0).round() / 1024.0,
            z: 0.0
        }
    );
}

#[test]
fn offset_sweep_refuses_the_calls_arguments_it_cannot_honour() {
    for (args, named) in [
        ("extra=1", "extra"),
        ("quality=2", "quality"),
        ("check_valid=false", "check_valid"),
        ("offset=\"delta\"", "offset"),
        ("caps=false", "caps=false"),
        ("top_hole=[[0,0],[1,0],[1,1]]", "top_hole"),
        ("atype=\"intersect\"", "atype"),
        ("orient=[0,1,0]", "orient"),
        ("cp=\"mean\"", "cp"),
        ("cut=1", "cut"),
        ("joint=1", "joint"),
        ("chamfer_width=1", "chamfer_width"),
        ("_flipdir=true", "_flipdir"),
    ] {
        let d = diag(&format!("offset_sweep({}, height=4, {args});", square()));
        assert!(d.message.contains(named), "{args}: {}", d.message);
    }
}

#[test]
fn offset_sweep_refuses_a_region_a_repeated_point_and_an_end_that_does_not_fit() {
    let region = diag("offset_sweep([[[0,0],[1,0],[1,1]]], height=4);");
    assert!(region.message.contains("region"), "{}", region.message);

    let repeated = diag("offset_sweep([[0,0],[1,0],[1,0],[1,1]], height=4);");
    assert!(
        repeated.message.contains("repeats a point"),
        "{}",
        repeated.message
    );

    let tall = diag(&format!(
        "offset_sweep({}, height=1, bottom=os_circle(r=1), top=os_circle(r=1));",
        square()
    ));
    assert!(
        tall.message.contains("taller than the height"),
        "{}",
        tall.message
    );

    let both = diag(&format!(
        "offset_sweep({}, height=4, ends=os_circle(r=1), top=os_circle(r=1));",
        square()
    ));
    assert!(both.message.contains("`ends`"), "{}", both.message);
    assert!(both.message.contains("`top`"), "{}", both.message);

    let heights = diag(&format!("offset_sweep({}, height=4, h=4);", square()));
    assert!(heights.message.contains("`h`"), "{}", heights.message);

    let zero = diag(&format!("offset_sweep({}, height=0);", square()));
    assert!(zero.message.contains("positive"), "{}", zero.message);
}

#[test]
fn offset_sweep_anchors_by_its_named_anchors_and_by_a_vector() {
    for (anchor, offset) in [
        ("\"base\"", [0.0, 0.0, 0.0]),
        ("\"top\"", [0.0, 0.0, -4.0]),
        ("\"zcenter\"", [0.0, 0.0, -2.0]),
        ("[-1,1,1]", [0.0, -10.0, -4.0]),
        ("[1,1,1]", [-10.0, -10.0, -4.0]),
        ("[-1,-1,-1]", [0.0, 0.0, 0.0]),
        ("[1,0,0]", [-10.0, -5.0, -2.0]),
    ] {
        match root_op(&format!(
            "offset_sweep({}, height=4, bottom=os_circle(r=1), anchor={anchor});",
            square()
        )) {
            Op::Translate { offset: got, .. } if offset != [0.0, 0.0, 0.0] => {
                for i in 0..3 {
                    assert!(
                        (got[i] - offset[i]).abs() < 1e-9,
                        "anchor {anchor} moved {got:?}, not {offset:?}"
                    );
                }
            }
            Op::Loft { .. } if offset == [0.0, 0.0, 0.0] => {}
            other => panic!("anchor {anchor} produced {other:?}"),
        }
    }
    let spun = root_op(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1), anchor=TOP, spin=90);",
        square()
    ));
    match spun {
        Op::Rotate { angles, .. } => assert_eq!(angles, [0.0, 0.0, 90.0]),
        other => panic!("expected a Rotate about z, got {other:?}"),
    }
}

#[test]
fn offset_sweep_refuses_a_vector_anchor_on_a_profile_it_cannot_place() {
    let d = diag(
        "offset_sweep([[0,0],[10,0],[10,4],[4,4],[4,10],[0,10]], height=4, \
         bottom=os_circle(r=1), anchor=[1,1,1]);",
    );
    assert!(d.message.contains("non-convex"), "{}", d.message);
    assert!(d.message.contains("`anchor`"), "{}", d.message);

    let named = diag(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1), anchor=\"left\");",
        square()
    ));
    assert!(named.message.contains("\"left\""), "{}", named.message);

    let too_many = diag(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1), anchor=[1,1]);",
        square()
    ));
    assert!(
        too_many.message.contains("3 components"),
        "{}",
        too_many.message
    );

    let flat = diag(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1), anchor=[0,0,0.5]);",
        square()
    ));
    assert!(flat.message.contains("Z component"), "{}", flat.message);
}

#[test]
fn offset_sweep_unions_its_children_into_the_sweep() {
    match root_op(&format!(
        "offset_sweep({}, height=4, bottom=os_circle(r=1)) cube(1);",
        square()
    )) {
        Op::Union { .. } => {}
        other => panic!("expected a Union, got {other:?}"),
    }
}

#[test]
fn offset_sweep_preserves_circle_and_offset_profile_shapes() {
    let t = tree::to_tree(&shape("offset_sweep(circle(r=5), height=4, bottom=os_circle(r=1));"));
    match t.nodes.get(&t.root) {
        Some(Op::Loft {
            profile: kernel_host::geometry::Profile2D::Node(id),
            ..
        }) => {
            assert!(matches!(
                t.nodes.get(id),
                Some(Op::Circle { radius, .. }) if *radius == 5.0
            ));
        }
        other => panic!("expected Loft with Profile2D::Node(Circle), got {other:?}"),
    }
    let t2 = tree::to_tree(&shape(
        "offset_sweep(offset(circle(r=5), r=1), height=4, bottom=os_circle(r=0.5));",
    ));
    match t2.nodes.get(&t2.root) {
        Some(Op::Loft {
            profile: kernel_host::geometry::Profile2D::Node(id),
            ..
        }) => {
            assert!(matches!(
                t2.nodes.get(id),
                Some(Op::Offset { delta, .. }) if *delta == 1.0
            ));
        }
        other => panic!("expected Loft with Profile2D::Node(Offset), got {other:?}"),
    }
}

#[test]
fn the_dsl_prints_a_loft() {
    let printed = scad_import::import_to_dsl(
        "offset_sweep([[0,0],[10,0],[10,10],[0,10]], height=4, bottom=os_circle(r=1));",
        ".",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    assert!(!printed.contains("failwith"), "{printed}");
    assert!(printed.contains("(loft ~profile:"), "{printed}");
}

#[test]
fn the_corpus_sweeps_now_build_a_loft_instead_of_being_refused() {
    let campbed = "include <BOSL2/std.scad>\n\
                   include <BOSL2/rounding.scad>\n\
                   rounded = round_corners([[0,0],[29,0],[14,-24],[0,-16]], radius=[0,0,1,1]);\n\
                   offset_sweep(rounded, height=29, ends=os_circle(r=1), anchor=BACK+TOP+LEFT);";
    let (profile, layers, join, caps) = loft(campbed);
    assert_eq!(profile.len(), 8);
    assert_eq!(layers.len(), 34);
    assert_eq!(join, OffsetJoin::Round);
    assert!(caps);
    assert_eq!(
        layers[0],
        LoftLayer {
            delta: -1.0,
            z: 0.0
        }
    );
    assert_eq!(layers[16], LoftLayer { delta: 0.0, z: 1.0 });
    assert_eq!(
        layers[17],
        LoftLayer {
            delta: 0.0,
            z: 28.0
        }
    );
    assert_eq!(
        layers[33],
        LoftLayer {
            delta: -1.0,
            z: 29.0
        }
    );
    match root_op(campbed) {
        Op::Translate { offset, .. } => {
            assert_eq!(offset, [0.0, 0.0, -29.0]);
        }
        other => panic!("BACK+TOP+LEFT should move the sweep, got {other:?}"),
    }

    let strap = "include <BOSL2/std.scad>\n\
                 include <BOSL2/rounding.scad>\n\
                 points = [[0,0],[0,27],[105,23.5],[105,27],[117,27],[117,0],[105,0],[105,3.5]];\n\
                 rounded = round_corners(points, radius=[8,8,1,2,2,2,2,1]);\n\
                 offset_sweep(rounded, height=2.5, bottom=os_circle(r=1.25), top=os_circle(r=1.25), \
steps=15);";
    let (_, layers, _, _) = loft(strap);
    assert_eq!(layers.len(), 32);
    assert_eq!(
        layers[0],
        LoftLayer {
            delta: -1.25,
            z: 0.0
        }
    );
    assert_eq!(
        layers[15],
        LoftLayer {
            delta: 0.0,
            z: 1.25
        }
    );
    assert_eq!(
        layers[16],
        LoftLayer {
            delta: 0.0,
            z: 1.25
        }
    );
    assert_eq!(
        layers[31],
        LoftLayer {
            delta: -1.25,
            z: 2.5
        }
    );

    let hole = "include <BOSL2/std.scad>\n\
                include <BOSL2/rounding.scad>\n\
                offset_sweep([[4.5,4.5],[4.5,22.5],[65.5,15.7],[65.5,6.8]], height=2.5, \
bottom=os_circle(r=-1.25), steps=15);";
    let (_, layers, _, _) = loft(hole);
    assert_eq!(
        layers[0],
        LoftLayer {
            delta: 1.25,
            z: 0.0
        }
    );
    assert_eq!(layers.last(), Some(&LoftLayer { delta: 0.0, z: 2.5 }));
}

fn offset_path(src: &str) -> Vec<[f64; 2]> {
    match root_op(src) {
        Op::Polygon { points } => points,
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

fn assert_path(got: &[[f64; 2]], want: &[[f64; 2]]) {
    assert_eq!(got.len(), want.len(), "{got:?}");
    for (i, (g, w)) in got.iter().zip(want).enumerate() {
        assert!(
            (g[0] - w[0]).abs() < 1e-9 && (g[1] - w[1]).abs() < 1e-9,
            "point {i}: {g:?} is not {w:?}"
        );
    }
}

#[test]
fn offset_function_miters_the_corners_delta_opens_up() {
    let outward = offset_path(&format!("polygon(offset({}, delta=1));", square()));
    assert_path(
        &outward,
        &[[-1.0, -1.0], [11.0, -1.0], [11.0, 11.0], [-1.0, 11.0]],
    );

    let inward = offset_path(&format!("polygon(offset({}, delta=-1));", square()));
    assert_path(&inward, &[[1.0, 1.0], [9.0, 1.0], [9.0, 9.0], [1.0, 9.0]]);
}

#[test]
fn offset_function_rounds_the_corners_r_opens_up() {
    let points = offset_path(&format!("polygon(offset({}, r=2));", square()));
    assert_path(
        &points,
        &[
            [-2.0, 0.0],
            [-1.847759065023, -0.765366864731],
            [-1.414213562374, -1.414213562374],
            [-0.765366864731, -1.847759065023],
            [0.0, -2.0],
            [10.0, -2.0],
            [10.765366864730, -1.847759065023],
            [11.414213562373, -1.414213562374],
            [11.847759065022, -0.765366864731],
            [12.0, 0.0],
            [12.0, 10.0],
            [11.847759065022, 10.765366864730],
            [11.414213562373, 11.414213562373],
            [10.765366864730, 11.847759065022],
            [10.0, 12.0],
            [0.0, 12.0],
            [-0.765366864731, 11.847759065022],
            [-1.414213562374, 11.414213562373],
            [-1.847759065023, 10.765366864730],
            [-2.0, 10.0],
        ],
    );
}

#[test]
fn offset_function_rounds_each_corner_into_the_arc_its_facet_count_asks_for() {
    let points = offset_path("polygon(offset([[0,0],[10,0],[0,10]], r=1));");
    assert_path(
        &points,
        &[
            [-1.0, 0.0],
            [-0.923879532511, -0.382683432365],
            [-FRAC_1_SQRT_2, -FRAC_1_SQRT_2],
            [-0.382683432365, -0.923879532511],
            [0.0, -1.0],
            [10.0, -1.0],
            [10.555570233020, -0.831469612303],
            [10.923879532511, -0.382683432365],
            [10.980785280403, 0.195090322016],
            [10.0 + FRAC_1_SQRT_2, FRAC_1_SQRT_2],
            [FRAC_1_SQRT_2, 10.0 + FRAC_1_SQRT_2],
            [0.195090322016, 10.980785280403],
            [-0.382683432365, 10.923879532511],
            [-0.831469612303, 10.555570233020],
            [-1.0, 10.0],
        ],
    );

    let many = offset_path(&format!("polygon(offset({}, r=2, $fn=8));", square()));
    assert_eq!(many.len(), 24);
    let few = offset_path(&format!(
        "polygon(offset({}, r=2, $fa=30, $fs=10));",
        square()
    ));
    assert_eq!(few.len(), 20);
}

#[test]
fn offset_function_matches_the_corpus_call_on_its_ellipse() {
    let points = offset_path(
        "curve = ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100);\n\
         polygon(offset(curve, delta=1));",
    );
    assert_path(
        &points,
        &[
            [13.566942190286, 0.0],
            [13.537071384976, -0.591671946109],
            [13.447853801847, -1.179185093757],
            [13.300422499174, -1.758619150936],
            [13.096510962396, -2.326477012157],
            [12.838270143644, -2.879783081289],
            [12.528087036398, -3.416092898345],
            [12.168439348809, -3.933435715361],
            [11.761801145023, -4.430221461985],
            [11.310597231939, -4.905140497635],
            [10.817194491345, -5.357074965488],
            [10.283915981213, -5.785030445880],
            [9.713065671152, -6.188089174146],
            [9.106955336247, -6.565381975186],
            [8.467928647958, -6.916074546351],
            [7.798380142665, -7.239363744678],
            [7.100768435768, -7.534480257949],
            [6.377623977112, -7.800694938710],
            [5.631552062381, -8.037326899169],
            [4.865231934058, -8.243752111728],
            [4.081412769874, -8.419411728890],
            [3.282907255292, -8.563819656191],
            [2.472583318910, -8.676569119147],
            [1.653354499889, -8.757338092993],
            [0.828169324778, -8.805893538150],
            [0.0, -8.822094423642],
            [-0.828169324779, -8.805893538150],
            [-1.653354499890, -8.757338092993],
            [-2.472583318911, -8.676569119147],
            [-3.282907255293, -8.563819656191],
            [-4.081412769875, -8.419411728890],
            [-4.865231934059, -8.243752111728],
            [-5.631552062382, -8.037326899169],
            [-6.377623977113, -7.800694938710],
            [-7.100768435768, -7.534480257949],
            [-7.798380142666, -7.239363744678],
            [-8.467928647959, -6.916074546351],
            [-9.106955336248, -6.565381975186],
            [-9.713065671153, -6.188089174146],
            [-10.283915981214, -5.785030445880],
            [-10.817194491346, -5.357074965488],
            [-11.310597231940, -4.905140497636],
            [-11.761801145024, -4.430221461985],
            [-12.168439348810, -3.933435715361],
            [-12.528087036399, -3.416092898345],
            [-12.838270143645, -2.879783081289],
            [-13.096510962397, -2.326477012157],
            [-13.300422499175, -1.758619150936],
            [-13.447853801848, -1.179185093757],
            [-13.537071384977, -0.591671946109],
            [-13.566942190287, 0.0],
            [-13.537071384977, 0.591671946108],
            [-13.447853801848, 1.179185093756],
            [-13.300422499175, 1.758619150935],
            [-13.096510962397, 2.326477012156],
            [-12.838270143645, 2.879783081288],
            [-12.528087036399, 3.416092898344],
            [-12.168439348810, 3.933435715360],
            [-11.761801145024, 4.430221461984],
            [-11.310597231940, 4.905140497635],
            [-10.817194491346, 5.357074965487],
            [-10.283915981214, 5.785030445879],
            [-9.713065671153, 6.188089174145],
            [-9.106955336248, 6.565381975185],
            [-8.467928647959, 6.916074546350],
            [-7.798380142666, 7.239363744677],
            [-7.100768435768, 7.534480257948],
            [-6.377623977113, 7.800694938709],
            [-5.631552062382, 8.037326899168],
            [-4.865231934059, 8.243752111727],
            [-4.081412769875, 8.419411728889],
            [-3.282907255293, 8.563819656190],
            [-2.472583318911, 8.676569119146],
            [-1.653354499890, 8.757338092992],
            [-0.828169324779, 8.805893538149],
            [0.0, 8.822094423641],
            [0.828169324778, 8.805893538149],
            [1.653354499889, 8.757338092992],
            [2.472583318910, 8.676569119146],
            [3.282907255292, 8.563819656190],
            [4.081412769874, 8.419411728889],
            [4.865231934058, 8.243752111727],
            [5.631552062381, 8.037326899168],
            [6.377623977112, 7.800694938709],
            [7.100768435768, 7.534480257948],
            [7.798380142665, 7.239363744677],
            [8.467928647958, 6.916074546350],
            [9.106955336247, 6.565381975185],
            [9.713065671152, 6.188089174145],
            [10.283915981213, 5.785030445879],
            [10.817194491345, 5.357074965487],
            [11.310597231939, 4.905140497634],
            [11.761801145023, 4.430221461984],
            [12.168439348809, 3.933435715360],
            [12.528087036398, 3.416092898344],
            [12.838270143644, 2.879783081288],
            [13.096510962396, 2.326477012156],
            [13.300422499174, 1.758619150935],
            [13.447853801847, 1.179185093756],
            [13.537071384976, 0.591671946108],
        ],
    );
}

#[test]
fn offset_function_feeds_offset_sweep_the_corpus_profile() {
    let (profile, layers, _, _) = loft(
        "curve = ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100);\n\
         offset_sweep(offset(curve, delta=1), height=2, bottom=os_circle(r=1.5));",
    );
    assert_eq!(profile.len(), 100);
    assert!(
        (profile[0][0] - 13.566942190286593).abs() < 1e-9,
        "{profile:?}"
    );
    assert!(profile[0][1].abs() < 1e-9, "{profile:?}");
    assert_eq!(
        layers.first(),
        Some(&LoftLayer {
            delta: -1.5,
            z: 0.0
        })
    );
    assert_eq!(layers.last(), Some(&LoftLayer { delta: 0.0, z: 2.0 }));
}

#[test]
fn offset_function_drops_the_offset_segments_the_validity_check_rejects() {
    let curve = "curve = ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100);\n";
    let checked = offset_path(&format!("{curve}polygon(offset(curve, r=-6));"));
    assert_eq!(checked.len(), 60);
    assert_path(
        &[checked[0], checked[1], checked[30], checked[59]],
        &[
            [6.308482144405, 0.0],
            [6.070602605043, -0.190898096602],
            [-6.308482144405, 0.0],
            [6.070602605043, 0.190898096602],
        ],
    );

    let unchecked = offset_path(&format!(
        "{curve}polygon(offset(curve, r=-6, check_valid=false));"
    ));
    assert_eq!(unchecked.len(), 100);
}

#[test]
fn offset_function_needs_exactly_one_of_r_and_delta() {
    for src in [
        "x = offset([[0,0],[10,0],[10,10],[0,10]]);",
        "x = offset([[0,0],[10,0],[10,10],[0,10]], r=1, delta=1);",
    ] {
        let d = diag(src);
        assert!(d.message.contains("`r`"), "{src}: {}", d.message);
        assert!(d.message.contains("`delta`"), "{src}: {}", d.message);
        assert!(d.message.contains("offset()"), "{src}: {}", d.message);
    }
}

#[test]
fn offset_function_refuses_what_it_cannot_return() {
    for (src, named) in [
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, return_faces=true);",
            "`return_faces=true`",
        ),
        (
            "x = offset([[0,0,0],[10,0,0],[10,10,0],[0,10,0]], delta=1);",
            "3D path",
        ),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, closed=false);",
            "`closed=false`",
        ),
        (
            "x = offset([[[0,0],[10,0],[10,10],[0,10]]], delta=1);",
            "region",
        ),
        ("x = offset([[0,0],[10,0]], delta=1);", "at least 3 points"),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, chamfer=true);",
            "`chamfer=true`",
        ),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, same_length=true);",
            "`same_length=true`",
        ),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, flip_faces=true);",
            "`flip_faces`",
        ),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, firstface_index=3);",
            "`firstface_index`",
        ),
        (
            "x = offset([[0,0],[10,0],[10,10],[0,10]], delta=1, wiggle=2);",
            "`wiggle`",
        ),
    ] {
        let d = diag(src);
        assert!(d.message.contains(named), "{src}: {}", d.message);
        assert!(d.message.contains("offset()"), "{src}: {}", d.message);
    }
}

#[test]
fn offset_function_refuses_a_repeated_point_and_a_degenerate_offset() {
    let repeated = diag("x = offset([[0,0],[10,0],[10,0],[10,10]], delta=1);");
    assert!(
        repeated.message.contains("repeats a point"),
        "{}",
        repeated.message
    );

    let degenerate = diag("x = offset([[0,0],[10,0],[10,1],[0,1]], delta=-0.6);");
    assert!(
        degenerate.message.contains("degenerate"),
        "{}",
        degenerate.message
    );

    assert_eq!(
        profile("len(offset([[0,0],[10,0],[10,1],[0,1]], delta=-0.6, error=false))"),
        "0"
    );
}
