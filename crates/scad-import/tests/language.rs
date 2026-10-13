use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn root_op(src: &str) -> Op {
    let t = tree::to_tree(&shape(src));
    t.nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?} produced no root op"))
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn expect_cube(src: &str, want: [f64; 3]) {
    match root_op(src) {
        Op::Cube { size } => assert_eq!(size, want, "{src:?}"),
        other => panic!("{src:?} produced {other:?}, not a Cube"),
    }
}

#[test]
fn vector_members_are_the_components() {
    let t = tree::to_tree(&shape("p=[1,2,3]; translate([p.x,p.y,p.z]) cube(1);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [1.0, 2.0, 3.0]);
            match t.nodes.get(&child) {
                Some(Op::Cube { size }) => assert_eq!(*size, [1.0, 1.0, 1.0]),
                other => panic!("expected a Cube child, got {other:?}"),
            }
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn a_member_can_follow_an_index() {
    expect_cube("q=[[1,2,3]]; cube(q[0].y);", [2.0, 2.0, 2.0]);
}

#[test]
fn a_member_scales_like_a_number() {
    expect_cube("s=[1,2,3]; cube(s.x / 2);", [0.5, 0.5, 0.5]);
}

#[test]
fn an_unknown_member_is_refused_by_name() {
    let d = diag("p=[1,2,3]; cube(p.w);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains('w'), "{}", d.message);
}

#[test]
fn a_member_of_a_scalar_is_refused() {
    let d = diag("p=5; cube(p.x);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains('x'), "{}", d.message);
    assert!(d.message.contains("number"), "{}", d.message);
}

#[test]
fn a_missing_component_is_refused() {
    let d = diag("p=[1,2]; cube(p.z);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains('z'), "{}", d.message);
}

#[test]
fn a_non_numeric_component_is_refused() {
    let d = diag("p=[1,\"two\",3]; cube(p.y);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains('y'), "{}", d.message);
    assert!(d.message.contains("string"), "{}", d.message);
}

#[test]
fn a_member_of_undef_is_an_index_error() {
    let d = diag("cube(nope.x);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("undef"), "{}", d.message);
}

#[test]
fn a_module_called_before_its_definition_resolves() {
    expect_cube("shape(); module shape() { cube(3); }", [3.0, 3.0, 3.0]);
}

#[test]
fn a_function_called_before_its_definition_resolves() {
    expect_cube(
        "cube(triple(2)); function triple(x) = x * 3;",
        [6.0, 6.0, 6.0],
    );
}

#[test]
fn a_definition_before_its_call_still_resolves() {
    expect_cube("module box(s) { cube(s); } box(4);", [4.0, 4.0, 4.0]);
    expect_cube("function quad(x) = x * 4; cube(quad(2));", [8.0, 8.0, 8.0]);
}

#[test]
fn a_forward_reference_can_take_arguments_and_children() {
    let t = tree::to_tree(&shape(
        "wrap(2) cube(1); module wrap(s) { cube(s); children(); }",
    ));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Union { .. } => {}
        other => panic!("expected a Union of the module body and its children, got {other:?}"),
    }
}

#[test]
fn a_nested_module_resolves_from_its_enclosing_body() {
    expect_cube(
        "module outer(s) { module inner(t) { cube(t); } inner(s); } outer(2);",
        [2.0, 2.0, 2.0],
    );
}

#[test]
fn a_module_reads_a_global_at_call_time() {
    expect_cube("module m() { cube(size); } size = 4; m();", [4.0, 4.0, 4.0]);
    expect_cube("size = 4; module m() { cube(size); } m();", [4.0, 4.0, 4.0]);
    expect_cube(
        "size = 2; module m() { cube(size); } size = 4; m();",
        [4.0, 4.0, 4.0],
    );
}

#[test]
fn use_registers_definitions_without_rendering_and_include_renders() {
    let dir = std::env::temp_dir().join(format!("scad-import-language-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lib.scad"),
        "cube(9);\nmodule thing() { cube(3); }\n",
    )
    .unwrap();

    let used = import("use <lib.scad>\nthing();", &dir).unwrap();
    let t = tree::to_tree(&used.shape);
    match t.nodes.get(&t.root) {
        Some(Op::Cube { size }) => assert_eq!(*size, [3.0, 3.0, 3.0]),
        other => panic!("`use` should render only thing(), got {other:?}"),
    }

    let included = import("include <lib.scad>\nthing();", &dir).unwrap();
    let t = tree::to_tree(&included.shape);
    match t.nodes.get(&t.root) {
        Some(Op::Union { .. }) => {}
        other => panic!("`include` should render the file's cube and thing(), got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}
