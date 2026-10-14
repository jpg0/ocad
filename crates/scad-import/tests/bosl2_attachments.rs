use kernel_host::geometry::{Op, Tree};
use scad_import::shape::{matrix_from_vcad_euler, vcad_euler_from_matrix};
use scad_import::{import, tree, Diag, Phase};

const PRELUDE: &str = "include <BOSL2/std.scad>\n";

fn shape(src: &str) -> scad_import::Shape {
    let source = format!("{PRELUDE}{src}");
    import(&source, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    let source = format!("{PRELUDE}{src}");
    match import(&source, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

fn op(t: &Tree, id: u64) -> Op {
    t.nodes
        .get(&id)
        .cloned()
        .unwrap_or_else(|| panic!("the tree has no node {id}"))
}

fn apply(m: [f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

fn compose(a: [f64; 9], b: [f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for row in 0..3 {
        for column in 0..3 {
            let mut total = 0.0;
            for k in 0..3 {
                total += a[row * 3 + k] * b[k * 3 + column];
            }
            out[row * 3 + column] = total;
        }
    }
    out
}

fn walk(
    t: &Tree,
    id: u64,
    rotation: [f64; 9],
    origin: [f64; 3],
    out: &mut Vec<(Op, [f64; 3], [f64; 3])>,
) {
    match op(t, id) {
        Op::Translate { child, offset } => {
            let moved = [
                origin[0] + apply(rotation, offset)[0],
                origin[1] + apply(rotation, offset)[1],
                origin[2] + apply(rotation, offset)[2],
            ];
            walk(t, child, rotation, moved, out);
        }
        Op::Rotate { child, angles } => {
            walk(
                t,
                child,
                compose(matrix_from_vcad_euler(angles), rotation),
                origin,
                out,
            );
        }
        Op::Union { left, right }
        | Op::Difference { left, right }
        | Op::Intersection { left, right } => {
            walk(t, left, rotation, origin, out);
            walk(t, right, rotation, origin, out);
        }
        other => out.push((other, origin, vcad_euler_from_matrix(rotation))),
    }
}

fn leaves(src: &str) -> Vec<(Op, [f64; 3], [f64; 3])> {
    let t = tree::to_tree(&shape(src));
    let mut out = Vec::new();
    walk(&t, t.root, IDENTITY, [0.0, 0.0, 0.0], &mut out);
    out
}

fn child(src: &str, size: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    leaves(src)
        .into_iter()
        .find(|(node, _, _)| matches!(node, Op::Cube { size: found } if *found == size))
        .map(|(_, origin, angles)| (origin, angles))
        .unwrap_or_else(|| panic!("{src:?} has no cube of size {size:?}"))
}

fn child_at(src: &str, size: [f64; 3]) -> [f64; 3] {
    child(src, size).0
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
}

fn assert_child_at(src: &str, want: [f64; 3]) {
    let got = child_at(src, [1.0, 1.0, 1.0]);
    assert!(close(got, want), "{src}: got {got:?}, want {want:?}");
}

#[test]
fn attach_without_a_parent_is_refused() {
    let d = diag("attach(TOP) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("attach"), "{}", d.message);
    assert!(d.message.contains("parent"), "{}", d.message);
}

#[test]
fn position_without_a_parent_is_refused() {
    let d = diag("position(RIGHT) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("position"), "{}", d.message);
    assert!(d.message.contains("parent"), "{}", d.message);
}

#[test]
fn align_without_a_parent_is_refused() {
    let d = diag("align(RIGHT, TOP) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("align"), "{}", d.message);
    assert!(d.message.contains("parent"), "{}", d.message);
}

#[test]
fn attachment_verbs_are_reached_when_a_parent_consumes_children() {
    for src in [
        "union() { attach(TOP) cube(1); }",
        "union() { position(BACK) cube(1); }",
        "union() { align(LEFT, BOT) cube(1); }",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains("parent"), "{src} -> {}", d.message);
    }
}

#[test]
fn position_puts_the_child_at_the_parents_named_anchor() {
    for (src, want) in [
        (
            "cuboid([10,20,30]) { position(TOP+RIGHT) cube(1); }",
            [5.0, 0.0, 15.0],
        ),
        (
            "cuboid([10,20,30]) { position(FRONT+RIGHT) cube(1); }",
            [5.0, -10.0, 0.0],
        ),
        (
            "cuboid([10,20,30]) { position(BACK+LEFT+TOP) cube(1); }",
            [-5.0, 10.0, 15.0],
        ),
        (
            "cyl(h=10, r=5) { position(BOTTOM) cube(1); }",
            [0.0, 0.0, -5.0],
        ),
        (
            "cyl(h=10, r=5) { position(TOP+RIGHT) cube(1); }",
            [5.0, 0.0, 5.0],
        ),
        (
            "tube(h=10, od=8, id=6, anchor=TOP) { position(BOTTOM) cube(1); }",
            [0.0, 0.0, -10.0],
        ),
        (
            "cuboid([10,20,30], anchor=BOT) { position(TOP) cube(1); }",
            [0.0, 0.0, 30.0],
        ),
        (
            "cuboid([10,20,30], spin=90) { position(TOP+RIGHT) cube(1); }",
            [0.0, 5.0, 15.0],
        ),
    ] {
        assert_child_at(src, want);
    }
}

#[test]
fn position_follows_a_tilted_parents_orientation() {
    assert_child_at(
        "wedge([10.5,13,12], orient=DOWN) { position(RIGHT+BACK) cube(1); }",
        [-10.5, 13.0, -6.0],
    );
    assert_child_at(
        "wedge([10.5,13,12]) { position(FRONT+RIGHT) cube(1); }",
        [10.5, 0.0, 6.0],
    );
}

#[test]
fn position_places_one_child_per_anchor_in_a_list() {
    let src = "cuboid([10,20,30]) { position([TOP,BOT]) cube(1); }";
    let found: Vec<[f64; 3]> = leaves(src)
        .into_iter()
        .filter(|(node, _, _)| matches!(node, Op::Cube { size } if *size == [1.0, 1.0, 1.0]))
        .map(|(_, origin, _)| origin)
        .collect();
    assert_eq!(found.len(), 2, "one child per anchor");
    assert!(
        found.iter().any(|o| close(*o, [0.0, 0.0, 15.0])),
        "{found:?}"
    );
    assert!(
        found.iter().any(|o| close(*o, [0.0, 0.0, -15.0])),
        "{found:?}"
    );
}

#[test]
fn attach_translates_to_the_anchor_and_turns_the_child_to_face_it() {
    let (origin, angles) = child(
        "cuboid([10,20,30]) { attach(TOP) cube(1); }",
        [1.0, 1.0, 1.0],
    );
    assert!(close(origin, [0.0, 0.0, 15.0]), "{origin:?}");
    assert!(
        close(angles, [0.0, 0.0, 0.0]),
        "the top anchor leaves the child upright"
    );

    let (origin, angles) = child(
        "cuboid([10,20,30]) { attach(RIGHT) cube(1); }",
        [1.0, 1.0, 1.0],
    );
    assert!(close(origin, [5.0, 0.0, 0.0]), "{origin:?}");
    assert!(
        close(angles, [0.0, 90.0, 90.0]),
        "the right anchor stands the child's UP on RIGHT, so {angles:?}"
    );

    let (origin, angles) = child(
        "cuboid([10,20,30]) { attach(FRONT) cube(1); }",
        [1.0, 1.0, 1.0],
    );
    assert!(close(origin, [0.0, -10.0, 0.0]), "{origin:?}");
    assert!(
        close(angles, [90.0, 0.0, 0.0]),
        "the front anchor tips the child's UP to FRONT, so {angles:?}"
    );

    assert_child_at(
        "cuboid([10,20,30]) { attach(TOP, overlap=3) cube(1); }",
        [0.0, 0.0, 12.0],
    );
}

#[test]
fn attach_places_one_child_per_anchor_and_turns_each_to_its_own_anchor() {
    let src = "tube(h=10, od=8, id=6) attach([TOP,BOT]) cube(1);";
    let found: Vec<([f64; 3], [f64; 3])> = leaves(src)
        .into_iter()
        .filter(|(node, _, _)| matches!(node, Op::Cube { size } if *size == [1.0, 1.0, 1.0]))
        .map(|(_, origin, angles)| (origin, angles))
        .collect();
    assert_eq!(found.len(), 2, "one child per anchor");
    let top = found.iter().find(|(o, _)| close(*o, [0.0, 0.0, 5.0]));
    let bottom = found.iter().find(|(o, _)| close(*o, [0.0, 0.0, -5.0]));
    let (_, top_angles) = top.unwrap_or_else(|| panic!("no child at TOP: {found:?}"));
    let (_, bottom_angles) = bottom.unwrap_or_else(|| panic!("no child at BOTTOM: {found:?}"));
    assert!(close(*top_angles, [0.0, 0.0, 0.0]), "{top_angles:?}");
    assert!(
        close(*bottom_angles, [-180.0, 0.0, -180.0]),
        "the bottom anchor turns the child over, so {bottom_angles:?}"
    );
}

#[test]
fn align_moves_the_child_to_the_face_and_edge_it_names() {
    for (src, want) in [
        (
            "cuboid([10,20,30]) { align(TOP, FRONT) cube(1); }",
            [0.0, -10.0, 15.0],
        ),
        (
            "cuboid([10,20,30]) { align(TOP, BACK) cube(1); }",
            [0.0, 10.0, 15.0],
        ),
        (
            "cuboid([10,20,30]) { align(RIGHT) cube(1); }",
            [5.0, 0.0, 0.0],
        ),
        (
            "cuboid([10,20,30]) { align(RIGHT+TOP) cube(1); }",
            [5.0, 0.0, 15.0],
        ),
        (
            "cuboid([10,20,30]) { align(LEFT, BOT) cube(1); }",
            [-5.0, 0.0, -15.0],
        ),
        (
            "cuboid([10,20,30]) { align(TOP, RIGHT, shiftout=2) cube(1); }",
            [7.0, 0.0, 17.0],
        ),
        (
            "cuboid([10,20,30], anchor=BOT) { align(RIGHT, TOP) cube(1); }",
            [5.0, 0.0, 30.0],
        ),
    ] {
        assert_child_at(src, want);
    }
}

#[test]
fn align_overrides_the_anchor_the_child_was_given() {
    for (src, want) in [
        (
            "cuboid([10,20,30]) { align(RIGHT) cuboid([2,4,6]); }",
            [5.0, -2.0, -3.0],
        ),
        (
            "cuboid([10,20,30]) { align(RIGHT) cuboid([2,4,6], anchor=TOP); }",
            [5.0, -2.0, -3.0],
        ),
        (
            "cuboid([10,20,30]) { align(RIGHT) cuboid([2,4,6], orient=FRONT); }",
            [5.0, 3.0, -2.0],
        ),
        (
            "cuboid([10,20,30]) { align(TOP, FRONT) cuboid([2,4,6]); }",
            [-1.0, -10.0, 15.0],
        ),
        (
            "cuboid([10,20,30]) { align(LEFT, BOT) cuboid([2,4,6]); }",
            [-7.0, -2.0, -15.0],
        ),
    ] {
        let got = child_at(src, [2.0, 4.0, 6.0]);
        assert!(close(got, want), "{src}: got {got:?}, want {want:?}");
    }
}

#[test]
fn the_nested_align_chain_of_the_shower_door_limiter_lands_where_open_scad_puts_it() {
    let src = "cuboid([40,20,5]) { align(RIGHT) cuboid([5,20,5]) { align(RIGHT) \
               cuboid([11,20,5]) { align(RIGHT+TOP) cube(1); } } }";
    assert_child_at(src, [36.0, 0.0, 2.5]);
    let middle =
        "cuboid([40,20,5]) { align(RIGHT) cuboid([5,20,5]) { align(RIGHT) cuboid([11,20,5]); } }";
    let got = child_at(middle, [11.0, 20.0, 5.0]);
    assert!(close(got, [25.0, -10.0, -2.5]), "{got:?}");
    let outer = "cuboid([40,20,5]) { align(RIGHT) cuboid([5,20,5]); }";
    let got = child_at(outer, [5.0, 20.0, 5.0]);
    assert!(close(got, [20.0, -10.0, -2.5]), "{got:?}");
}

#[test]
fn attachable_publishes_the_size_it_declares() {
    assert_child_at(
        "attachable(size=[10,20,30]) { union(); position(TOP+RIGHT) cube(1); }",
        [5.0, 0.0, 15.0],
    );
    assert_child_at(
        "attachable(size=[20,40,60]) { union(); position(TOP+RIGHT) cube(1); }",
        [10.0, 0.0, 30.0],
    );
    assert_child_at(
        "attachable(size=[10,20,30], anchor=FRONT+TOP) { union(); position(BACK+LEFT+TOP) cube(1); }",
        [-5.0, 20.0, 0.0],
    );
    assert_child_at(
        "attachable(size=[10,20,30], spin=90) { union(); position(TOP+RIGHT) cube(1); }",
        [0.0, 5.0, 15.0],
    );
    assert_child_at(
        "attachable(size=[10,20,30], orient=FRONT) { union(); position(TOP) cube(1); }",
        [0.0, -15.0, 0.0],
    );
    assert_child_at(
        "attachable(r=5, l=10) { union(); position(TOP+RIGHT) cube(1); }",
        [5.0, 0.0, 5.0],
    );
}

#[test]
fn attachable_publishes_a_2d_size() {
    assert_child_at(
        "attachable(size=[10,20], two_d=true) { union(); position([1,1]) cube(1); }",
        [5.0, 10.0, 0.0],
    );
    assert_child_at(
        "attachable(two_d=true, r=5) { union(); position([1,0]) cube(1); }",
        [5.0, 0.0, 0.0],
    );
}

#[test]
fn a_shape_with_children_publishes_its_size_to_them() {
    assert_child_at(
        "cuboid([10,20,30]) { position(TOP) cuboid([4,4,4]) { position(TOP) cube(1); } }",
        [0.0, 0.0, 17.0],
    );
    assert_child_at(
        "cyl(h=10, r=5, orient=RIGHT) { position(TOP) cube(1); }",
        [5.0, 0.0, 0.0],
    );
}

#[test]
fn a_placement_without_a_measurable_parent_is_refused_by_name() {
    for (src, name) in [
        ("ring(r1=3, r2=5) { position(TOP) cube(1); }", "position"),
        (
            "rect([10,20], atype=\"perim\") { position(TOP) circle(1); }",
            "position",
        ),
        (
            "round_corners(points=[[0,0],[10,0],[10,10]], radius=1) { position(TOP) cube(1); }",
            "round_corners",
        ),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(name), "{src} -> {}", d.message);
    }
    let d = diag("ring(r1=3, r2=5) { position(TOP) cube(1); }");
    assert!(d.message.contains("measure"), "{}", d.message);
}

#[test]
fn attach_refuses_the_two_anchor_form_by_name() {
    let d = diag("cuboid([10,20,30]) { attach(TOP, BOT) cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("attach"), "{}", d.message);
    assert!(d.message.contains("two-anchor"), "{}", d.message);
}

#[test]
fn attach_refuses_the_arguments_that_need_a_child_anchor() {
    for (src, arg) in [
        (
            "cuboid([10,20,30]) { attach(TOP, align=BACK) cube(1); }",
            "align",
        ),
        (
            "cuboid([10,20,30]) { attach(TOP, inside=true) cube(1); }",
            "inside",
        ),
        (
            "cuboid([10,20,30]) { attach(TOP, inset=2) cube(1); }",
            "inset",
        ),
        (
            "cuboid([10,20,30]) { attach(TOP, shiftout=2) cube(1); }",
            "shiftout",
        ),
        (
            "cuboid([10,20,30]) { attach(TOP, norot=true) cube(1); }",
            "norot",
        ),
        (
            "cuboid([10,20,30]) { attach(TOP, spin=\"align\") cube(1); }",
            "spin",
        ),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn align_refuses_inside_by_name() {
    let d = diag("cuboid([10,20,30]) { align(TOP, inside=true) cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("align"), "{}", d.message);
    assert!(d.message.contains("inside"), "{}", d.message);
    assert!(d.message.contains("remove"), "{}", d.message);
}

#[test]
fn align_refuses_an_alignment_that_is_not_perpendicular_to_the_anchor() {
    let d = diag("cuboid([10,20,30]) { align(TOP, TOP) cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("align"), "{}", d.message);
    assert!(d.message.contains("parallel"), "{}", d.message);
}

#[test]
fn a_named_anchor_string_is_refused_by_name() {
    for (src, name) in [
        (
            "cuboid([10,20,30]) { position(\"top\") cube(1); }",
            "position",
        ),
        ("cuboid([10,20,30]) { attach(\"top\") cube(1); }", "attach"),
        ("cuboid([10,20,30]) { align(\"top\") cube(1); }", "align"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(name), "{src} -> {}", d.message);
        assert!(d.message.contains("string"), "{src} -> {}", d.message);
    }
}

#[test]
fn a_placement_without_children_is_refused_by_name() {
    for (src, name) in [
        ("cuboid([10,20,30]) { attach(TOP) }", "attach"),
        ("cuboid([10,20,30]) { position(TOP) }", "position"),
        ("cuboid([10,20,30]) { align(TOP) }", "align"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(name), "{src} -> {}", d.message);
        assert!(d.message.contains("children"), "{src} -> {}", d.message);
    }
}

#[test]
fn attachable_refuses_a_geometry_it_cannot_read_by_name() {
    for (src, arg) in [
        ("attachable(vnf=[[],[]]) { cube(1); union(); }", "vnf"),
        (
            "attachable(path=[[0,0],[1,0],[1,1]]) { cube(1); union(); }",
            "path",
        ),
        (
            "attachable(size=[10,20,30], anchors=[]) { cube(1); union(); }",
            "anchors",
        ),
        (
            "attachable(size=[10,20,30], parts=[]) { cube(1); union(); }",
            "parts",
        ),
        (
            "attachable(size=[10,20,30], size2=[1,1]) { cube(1); union(); }",
            "size2",
        ),
        (
            "attachable(size=[10,20,30], axis=RIGHT) { cube(1); union(); }",
            "axis",
        ),
        (
            "attachable(size=[10,20,30], cp=[1,0,0]) { cube(1); union(); }",
            "cp",
        ),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn attachable_needs_a_geometry_and_two_children() {
    let d = diag("attachable() { cube(1); union(); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("attachable"), "{}", d.message);
    assert!(d.message.contains("size"), "{}", d.message);

    let d = diag("attachable(size=[10,20,30]) { cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("two children"), "{}", d.message);
}

#[test]
fn builtin_with_bosl2_anchor_is_refused_not_ignored() {
    let corpus = diag("cylinder(5, 25, 25, anchor=TOP);");
    assert_eq!(corpus.phase, Phase::Eval);
    assert!(corpus.message.contains("cylinder"), "{}", corpus.message);
    assert!(corpus.message.contains("anchor"), "{}", corpus.message);

    for (src, arg) in [
        ("cube(5, anchor=BOTTOM);", "anchor"),
        ("sphere(r=2, anchor=RIGHT);", "anchor"),
        ("circle(r=2, anchor=RIGHT);", "anchor"),
        ("square(5, anchor=RIGHT);", "anchor"),
        ("translate([1,2,3], anchor=TOP) cube(1);", "anchor"),
        ("linear_extrude(2, anchor=BOTTOM) square(1);", "anchor"),
        ("union() { cube(1, anchor=TOP); }", "anchor"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn builtin_with_bosl2_spin_orient_and_shape_args_is_refused() {
    for (src, arg) in [
        ("cube(5, spin=90);", "spin"),
        ("cube(5, orient=UP);", "orient"),
        ("cube(5, rounding=1);", "rounding"),
        ("cube(5, chamfer=1);", "chamfer"),
        ("cube([5,5,5], edges=TOP);", "edges"),
        ("circle(r=2, atype=\"hull\");", "atype"),
        ("sphere(r=2, cp=[0,0,0]);", "cp"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn every_bosl2_argument_in_one_call_is_named() {
    let d = diag("cube(5, anchor=TOP, rounding=1);");
    assert!(d.message.contains("anchor"), "{}", d.message);
    assert!(d.message.contains("rounding"), "{}", d.message);
}

#[test]
fn builtins_without_bosl2_args_still_import() {
    assert!(json("cube(5);").contains(r#""type":"Cube","size":[5.0,5.0,5.0]"#));
    assert!(json("cube(5, center=true);").contains("Translate"));
    assert!(json("sphere(r=2);").contains(r#""type":"Sphere","radius":2.0"#));
    assert!(json("cylinder(h=5, r=2);").contains(r#""type":"Cylinder","radius":2.0,"height":5.0"#));
    assert!(json("cylinder(h=5, r=2, center=true);").contains("Translate"));
    assert!(json("square([2,3], center=true);").contains("Square"));
    assert_eq!(json("circle(r=2);"), json("circle(r=2, $fn=0);"));
    assert!(json("translate([1,2,3]) cube(1);").contains("Translate"));
    assert!(json("linear_extrude(2) square(1);").contains("LinearExtrude"));
}

#[test]
fn echo_keeps_its_open_scad_named_arguments() {
    let j = json("echo(anchor=1) cube(1);");
    assert!(j.contains(r#""type":"Cube""#), "{j}");
}
