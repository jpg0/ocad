use scad_import::{import, tree, Diag, Phase};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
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
