use scad_import::{import, tree};

fn json(src: &str) -> String {
    let shape = import(src, ".")
        .unwrap_or_else(|e| panic!("import failed: {e}"))
        .shape;
    tree::to_json(&shape, 15.0)
}

fn error(src: &str) -> String {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn bosl2_include_is_accepted_without_reading_the_library() {
    let tree = json("include <BOSL2/std.scad>\ncube(5);");
    assert!(tree.contains("Cube"), "got:\n{tree}");
}

#[test]
fn bosl2_sub_includes_are_accepted() {
    let tree = json("include <BOSL2/rounding.scad>\ninclude <BOSL2/std.scad>\ncube(5);");
    assert!(tree.contains("Cube"), "got:\n{tree}");
}

#[test]
fn use_imports_bosl2_too() {
    let tree = json("use <BOSL2/std.scad>\ncube(5);");
    assert!(tree.contains("Cube"), "got:\n{tree}");
}

#[test]
fn anchor_constants_resolve_after_the_include() {
    let tree = json("include <BOSL2/std.scad>\ntranslate(TOP) cube(5);");
    assert!(tree.contains("\"offset\":[0.0,0.0,1.0]"), "got:\n{tree}");
}

#[test]
fn compound_anchors_add_their_components() {
    let tree = json("include <BOSL2/std.scad>\ntranslate(BOTTOM + BACK) cube(5);");
    assert!(tree.contains("\"offset\":[0.0,1.0,-1.0]"), "got:\n{tree}");
}

#[test]
fn the_constants_are_not_defined_without_the_include() {
    let message = error("translate(TOP) cube(5);");
    assert!(
        message.contains("undef"),
        "a missing constant must be reported as undefined, got: {message}"
    );
}

#[test]
fn a_bosl2_constructor_honours_an_anchor_constant() {
    let tree = json("include <BOSL2/std.scad>\ncuboid([10,10,10], anchor=BOTTOM);");
    assert!(tree.contains("Cube"), "got:\n{tree}");
    assert!(
        tree.contains("Translate"),
        "the anchor should become a translate:\n{tree}"
    );
}
