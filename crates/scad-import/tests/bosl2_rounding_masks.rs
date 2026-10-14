use scad_import::{import, Diag, Phase};

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn message(src: &str) -> String {
    let d = diag(src);
    assert_eq!(d.phase, Phase::Eval, "{src}");
    d.message
}

#[test]
fn diff_is_refused_by_name() {
    let text = message("diff(){ cube(10); cube(5); }");
    assert!(text.contains("`diff()`"), "{text}");
}

#[test]
fn diff_is_not_silently_unioned_when_its_children_are_tag_free() {
    let text = message("diff(){ cube(10); cube(5); }");
    assert!(text.contains("tag"), "{text}");
    assert!(
        text.contains("union"),
        "the refusal must say that a tag-free diff() is a union: {text}"
    );
    assert!(
        import("union(){ cube(10); cube(5); }", ".").is_ok(),
        "the union spelling is the one the importer accepts"
    );
    assert!(message("diff(){ translate([1, 0, 0]) cube(1); }").contains("`diff()`"));
}

#[test]
fn diff_with_a_mask_child_is_refused_by_name() {
    let text = message(
        "include <BOSL2/std.scad>\n\
         diff(){ cuboid(10){ edge_mask(TOP+RIGHT) rounding_edge_mask(l=10, r=2); } }",
    );
    assert!(text.contains("`diff()`"), "{text}");
}

#[test]
fn edge_mask_is_refused_by_name() {
    let text = message(
        "include <BOSL2/std.scad>\n\
         cuboid(10){ edge_mask(TOP+RIGHT) rounding_edge_mask(l=10, r=2); }",
    );
    assert!(text.contains("`edge_mask()`"), "{text}");
    assert!(
        text.contains("parent"),
        "the refusal must say that the mask is placed against the enclosing shape: {text}"
    );
}

#[test]
fn edge_mask_of_every_edge_is_refused_not_lowered_to_a_blend() {
    let text = message(
        "include <BOSL2/std.scad>\n\
         cuboid(10){ edge_mask() rounding_edge_mask(l=10, r=2); }",
    );
    assert!(text.contains("`edge_mask()`"), "{text}");
    assert!(
        text.contains("EdgeBlend"),
        "the refusal must say that the tree has no edge selection: {text}"
    );
}

#[test]
fn edge_mask_except_is_refused_too() {
    let text = message(
        "include <BOSL2/std.scad>\n\
         cuboid(10){ edge_mask([TOP, \"Z\"], except=BACK) rounding_edge_mask(l=10, r=2); }",
    );
    assert!(text.contains("`edge_mask()`"), "{text}");
}

#[test]
fn rounding_edge_mask_is_refused_by_name() {
    let text = message("rounding_edge_mask(l=10, r=2);");
    assert!(text.contains("`rounding_edge_mask()`"), "{text}");
    assert!(
        text.contains("polyhedron"),
        "the refusal must say the mask is a mesh: {text}"
    );
}

#[test]
fn rounding_edge_mask_tapered_and_end_rounded_forms_are_refused_too() {
    for src in [
        "rounding_edge_mask(l=10, r1=1, r2=3);",
        "rounding_edge_mask(l=10, r=2, ang=45);",
        "rounding_edge_mask(l=10, r=2, rounding=0.5);",
        "rounding_edge_mask(l=10, r=2, chamfer=0.5);",
        "rounding_edge_mask(l=10, d=4, excess=1);",
    ] {
        let text = message(src);
        assert!(text.contains("`rounding_edge_mask()`"), "{src} -> {text}");
    }
}

#[test]
fn the_three_refusals_are_distinct_and_name_their_own_module() {
    let diff = message("diff(){ cube(1); }");
    let edge = message("edge_mask() rounding_edge_mask(l=10, r=2);");
    let mask = message("rounding_edge_mask(l=10, r=2);");
    assert!(diff.starts_with("`diff()`"), "{diff}");
    assert!(edge.starts_with("`edge_mask()`"), "{edge}");
    assert!(mask.starts_with("`rounding_edge_mask()`"), "{mask}");
    assert_ne!(diff, edge);
    assert_ne!(edge, mask);
}

#[test]
fn the_corpus_chamfer_edge_mask_is_refused_by_name() {
    let text = message("chamfer_edge_mask(l=10, chamfer=2);");
    assert!(text.contains("chamfer_edge_mask"), "{text}");
}
