use scad_import::{import, tree};

const MARKER: &str = "translate([20,0,0]) cube(1);";

fn volume(src: &str) -> f64 {
    let shape = import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape;
    let tree = tree::to_tree(&shape);
    let mesh = kernel_host::realize(&tree, kernel_host::geometry::Tessellation { deg: 15.0 })
        .expect("the kernel accepts the tree")
        .mesh;
    let mut v = 0.0;
    for t in &mesh.triangles {
        let a = mesh.vertices[t[0] as usize];
        let b = mesh.vertices[t[1] as usize];
        let c = mesh.vertices[t[2] as usize];
        v += (a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]))
            / 6.0;
    }
    v.abs()
}

fn volume_with_marker(body: &str) -> f64 {
    volume(&format!("module e() {{}}\n{body}\n{MARKER}"))
}

fn assert_volume(body: &str, expected: f64) {
    let got = volume_with_marker(body);
    assert!(
        (got - expected).abs() < 1e-6,
        "{body:?}: volume {got}, expected {expected}"
    );
}

#[test]
fn difference_with_an_empty_first_child_is_empty() {
    assert_volume("difference() { e(); cube(10); }", 1.0);
}

#[test]
fn difference_with_only_empty_subtrahends_keeps_the_base() {
    assert_volume("difference() { cube(10); e(); }", 1001.0);
}

#[test]
fn intersection_with_an_empty_child_is_empty() {
    assert_volume("intersection() { e(); cube(10); }", 1.0);
    assert_volume("intersection() { cube(10); e(); }", 1.0);
    assert_volume("intersection() { e(); }", 1.0);
}

#[test]
fn hull_of_nothing_is_empty() {
    assert_volume("hull() { e(); }", 1.0);
    assert_volume("hull() { for (i = []) cube(1); }", 1.0);
}

#[test]
fn nonempty_difference_and_intersection_are_unchanged() {
    assert_volume("difference() { cube(10); translate([5,0,0]) cube(10); }", 501.0);
    assert_volume(
        "intersection() { cube(10); translate([5,0,0]) cube(10); }",
        501.0,
    );
}

#[test]
fn a_braced_block_contributes_its_children_as_separate_operands() {
    assert_volume(
        "difference() { { cube(10); translate([5,0,0]) cube(10); } translate([0,0,5]) cube(20); }",
        251.0,
    );
}

#[test]
fn an_if_is_one_operand_and_an_untaken_if_is_none() {
    assert_volume(
        "difference() { if (true) { cube(10); translate([5,0,0]) cube(10); } translate([0,0,5]) cube(20); }",
        751.0,
    );
    assert_volume("difference() { if (false) cube(1); cube(10); }", 1001.0);
    assert_volume("intersection() { cube(10); if (false) cube(1); }", 1001.0);
    assert_volume("difference() { if (true) e(); cube(10); }", 1.0);
    assert_volume("difference() { if (false) cube(1); else e(); cube(10); }", 1.0);
}

#[test]
fn a_for_and_a_let_are_each_one_operand_even_when_empty() {
    assert_volume("difference() { for (i = []) cube(1); cube(10); }", 1.0);
    assert_volume("difference() { for (i = [0:1]) e(); cube(10); }", 1.0);
    assert_volume("difference() { let (a = 1) e(); cube(10); }", 1.0);
}

#[test]
fn intersection_for_with_an_empty_iteration_is_empty() {
    assert_volume("intersection_for (i = [0:1]) { e(); }", 1.0);
    assert_volume("intersection_for (i = []) cube(1);", 1.0);
    assert_volume(
        "intersection_for (i = [0:1]) { if (i == 0) cube(10); else e(); }",
        1.0,
    );
}

#[test]
fn disabled_and_background_children_are_not_operands() {
    assert_volume("difference() { *cube(5); cube(10); }", 1001.0);
    assert_volume("difference() { %cube(5); cube(10); }", 1001.0);
}

#[test]
fn a_model_that_is_only_empty_children_reports_no_geometry() {
    for src in [
        "module e() {}\ndifference() { e(); cube(1); }",
        "module e() {}\nhull() { e(); }",
        "module e() {}\nintersection() { e(); cube(1); }",
    ] {
        let err = match import(src, ".") {
            Ok(_) => panic!("{src:?} should have no geometry"),
            Err(e) => e,
        };
        assert!(err.message.contains("no geometry"), "{src:?}: {}", err.message);
    }
}

#[test]
fn two_dimensional_ops_of_nothing_are_empty() {
    assert_volume("projection() { e(); }", 1.0);
    assert_volume("linear_extrude(1) offset(r = 1) e();", 1.0);
    assert_volume("rotate_extrude() e();", 1.0);
    assert_volume("resize([1, 1, 1]) e();", 1.0);
}
