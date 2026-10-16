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

fn holds(condition: &str) {
    expect_cube(&format!("assert({condition}); cube(1);"), [1.0, 1.0, 1.0]);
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
fn a_missing_component_is_undef_rather_than_an_error() {
    expect_cube("p=[1,2]; cube([p.x,p.y,2]);", [1.0, 2.0, 2.0]);
    expect_cube("p=[1,2]; assert(is_undef(p.z)); cube(1);", [1.0, 1.0, 1.0]);
}

#[test]
fn an_undef_component_is_undef() {
    expect_cube(
        "p=[1,undef,3]; assert(is_undef(p.y)); cube(1);",
        [1.0, 1.0, 1.0],
    );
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
fn an_out_of_range_index_is_undef_rather_than_an_error() {
    expect_cube(
        "p=[1,2,3]; assert(is_undef(p[5])); cube(1);",
        [1.0, 1.0, 1.0],
    );
    expect_cube("assert(is_undef([1,2][5])); cube(1);", [1.0, 1.0, 1.0]);
}

#[test]
fn the_indices_open_scad_calls_undef_are_undef() {
    for src in [
        "assert(is_undef([1,2,3][-5])); cube(1);",
        "assert(is_undef([1,2,3][\"a\"])); cube(1);",
        "assert(is_undef([1,2,3][true])); cube(1);",
        "assert(is_undef([1,2,3][[0,2]])); cube(1);",
        "assert(is_undef([1,2,3][0/0])); cube(1);",
        "assert(is_undef([1,2,3][1/0])); cube(1);",
        "assert(is_undef((5)[0])); cube(1);",
        "assert(is_undef(true[0])); cube(1);",
        "assert(is_undef(undef[0])); cube(1);",
        "assert(is_undef(\"abc\"[9])); cube(1);",
    ] {
        expect_cube(src, [1.0, 1.0, 1.0]);
    }
}

#[test]
fn an_index_truncates_toward_zero_and_a_string_index_is_a_character() {
    expect_cube("assert([1,2,3][1.7] == 2); cube(1);", [1.0, 1.0, 1.0]);
    expect_cube("assert([0:5][2] == 2); cube(1);", [1.0, 1.0, 1.0]);
    expect_cube("assert(\"abc\"[1] == \"b\"); cube(1);", [1.0, 1.0, 1.0]);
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
fn a_sibling_module_defined_later_in_the_same_body_resolves() {
    expect_cube(
        "module outer(s) { inner(s); module inner(t) { cube(t); } } outer(2);",
        [2.0, 2.0, 2.0],
    );
}

#[test]
fn a_sibling_function_defined_later_in_the_same_body_resolves() {
    expect_cube(
        "module outer(s) { cube(twice(s)); function twice(x) = x * 2; } outer(3);",
        [6.0, 6.0, 6.0],
    );
}

#[test]
fn a_module_defined_inside_a_module_is_not_visible_in_a_sibling() {
    let d = diag(
        "module a() { module hidden() { cube(9); } cube(1); } \
         module b() { hidden(); } a(); b();",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("hidden"), "{}", d.message);
    assert!(d.message.contains("not defined"), "{}", d.message);
    assert!(
        !d.message.contains("not supported by the OpenSCAD importer"),
        "{}",
        d.message
    );
}

#[test]
fn a_module_defined_inside_a_module_is_not_visible_at_file_scope() {
    let d = diag("module a() { module hidden() { cube(9); } hidden(); } a(); hidden();");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("hidden"), "{}", d.message);
    assert!(d.message.contains("not defined"), "{}", d.message);
    assert!(
        !d.message.contains("not supported by the OpenSCAD importer"),
        "{}",
        d.message
    );
}

#[test]
fn children_do_not_see_a_module_defined_inside_the_module_they_are_passed_to() {
    let d = diag("module b() { module inner() { cube(2); } children(0); } b() inner();");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("inner"), "{}", d.message);
    assert!(d.message.contains("not defined"), "{}", d.message);
}

#[test]
fn an_unknown_module_is_reported_as_undefined_not_as_an_importer_gap() {
    let d = diag("nosuchmodule(3);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("nosuchmodule"), "{}", d.message);
    assert!(d.message.contains("not defined"), "{}", d.message);
    assert!(
        !d.message.contains("not supported by the OpenSCAD importer"),
        "{}",
        d.message
    );
}

#[test]
fn a_refused_builtin_is_still_named_rather_than_called_undefined() {
    let d = diag("minkowski() { cube(1); cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("minkowski"), "{}", d.message);
    assert!(
        d.message.contains("not supported by the OpenSCAD importer"),
        "{}",
        d.message
    );
}

#[test]
fn children_resolve_against_the_frame_they_were_captured_in() {
    expect_cube(
        "module b(){ children(0); } module a(){ b() children(0); } a() cube(1);",
        [1.0, 1.0, 1.0],
    );
    expect_cube(
        "module inner(){ children(0); } module outer(){ inner() children(0); } outer() cube(2);",
        [2.0, 2.0, 2.0],
    );
    expect_cube(
        "module c(){ children(0); } module b(){ c() children(0); } \
         module a(){ b() children(0); } a() cube(3);",
        [3.0, 3.0, 3.0],
    );
}

#[test]
fn children_one_selects_the_second_child() {
    let t = tree::to_tree(&shape(
        "module two(){ children(0); children(1); } two(){ cube(1); sphere(1); }",
    ));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Union { left, right } => {
            assert!(
                matches!(t.nodes.get(&left), Some(Op::Cube { size }) if *size == [1.0, 1.0, 1.0]),
                "the first child is the cube, got {:?}",
                t.nodes.get(&left)
            );
            assert!(
                matches!(t.nodes.get(&right), Some(Op::Sphere { .. })),
                "the second child is the sphere, got {:?}",
                t.nodes.get(&right)
            );
        }
        other => panic!("expected a Union of both children, got {other:?}"),
    }
}

#[test]
fn a_module_renders_its_own_geometry_and_its_children() {
    let t = tree::to_tree(&shape(
        "module both(){ cube(2); children(); } both() sphere(1);",
    ));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Union { left, right } => {
            assert!(
                matches!(t.nodes.get(&left), Some(Op::Cube { size }) if *size == [2.0, 2.0, 2.0]),
                "the body's cube comes first, got {:?}",
                t.nodes.get(&left)
            );
            assert!(
                matches!(t.nodes.get(&right), Some(Op::Sphere { .. })),
                "the child's sphere comes second, got {:?}",
                t.nodes.get(&right)
            );
        }
        other => panic!("expected a Union of the body and its children, got {other:?}"),
    }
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

#[test]
fn a_vector_adds_and_subtracts_elementwise() {
    holds("[1,2]+[3,4] == [4,6]");
    holds("[1,2,3]-[4,5,6] == [-3,-3,-3]");
    holds("[[1,2],[3,4]]+[[1,2],[3,4]] == [[2,4],[6,8]]");
    holds("[[1,2],3]+[[5,6],4] == [[6,8],7]");
    holds("[]+[] == []");
}

#[test]
fn a_vector_sum_truncates_to_the_shorter_operand() {
    holds("[1,2]+[3,4,5] == [4,6]");
    holds("[1,2,3]+[4,5] == [5,7]");
    holds("[[1,2],[3,4]]+[[5,6]] == [[6,8]]");
    holds("[1,2]+[3,[4]] == [4,undef]");
    holds("[[1,2],[3,4]]-[5,6] == [undef,undef]");
}

#[test]
fn a_vector_and_a_number_do_not_add_or_subtract() {
    holds("is_undef([1,2]+3)");
    holds("is_undef(3+[1,2])");
    holds("is_undef([1,2]-3)");
    holds("is_undef(3-[1,2])");
    holds("is_undef([[1,2],[3,4]]+1)");
}

#[test]
fn a_vector_times_a_vector_is_a_dot_product() {
    holds("[1,2]*[3,4] == 11");
    holds("[1,2,3]*[4,5,6] == 32");
    holds("[2]*[3] == 6");
    holds("[1,2,3]*[1,2,3]/2 == 7");
    holds("is_undef([1,2]*[3,4,5])");
    holds("is_undef([1,\"a\"]*[3,4])");
}

#[test]
fn a_vector_scales_by_a_number() {
    holds("[1,2]*3 == [3,6]");
    holds("3*[1,2] == [3,6]");
    holds("[[1,2],[3,4]]*3 == [[3,6],[9,12]]");
    holds("[1,\"a\"]*3 == [3,undef]");
    holds("[true,1]*2 == [undef,2]");
    holds("is_undef(\"abc\"*2)");
}

#[test]
fn a_matrix_product_matches_open_scad() {
    holds("[[1,2],[3,4]]*[5,6] == [17,39]");
    holds("[5,6]*[[1,2],[3,4]] == [23,34]");
    holds("[1,2]*[[1,2],[3,4]] == [7,10]");
    holds("[[1,2],[3,4]]*[[5,6],[7,8]] == [[19,22],[43,50]]");
    holds("[[1,2],[3,4]]*[[1,0],[0,1]] == [[1,2],[3,4]]");
    holds("[1,2]*[[],[]] == []");
    holds("is_undef([[1,2],[3,4]]*[5,6,7])");
    holds("is_undef([1,2,3]*[[1,2,3],[4,5,6]])");
    holds("is_undef([[1,2],[3,4]]*[[5,6]])");
    holds("is_undef([[],[]]*[1,2])");
    holds("is_undef([]*[])");
    holds("is_undef([1,2]*[])");
}

#[test]
fn a_vector_divides_by_a_number_elementwise() {
    holds("[4,2,0]/2 == [2,1,0]");
    holds("[[1,2],[3,4]]/2 == [[0.5,1],[1.5,2]]");
    holds("[1,2,3]/2/2 == [0.25,0.5,0.75]");
    holds("[]/2 == []");
    holds("2/[] == []");
    holds("[1,2,3]/0 == [1/0,1/0,1/0]");
}

#[test]
fn a_number_divides_by_a_vector_elementwise() {
    holds("2/[4,2,0] == [0.5,1,1/0]");
    holds("2/[[1,2],[4,0]] == [[2,1],[0.5,1/0]]");
    holds("2/[1,\"a\"] == [2,undef]");
}

#[test]
fn a_vector_divided_by_a_vector_is_undef() {
    holds("is_undef([4,2,0]/[2,2,2])");
    holds("is_undef([4,2,0]/[2,2])");
    holds("is_undef([1,2,3]/[2])");
}

#[test]
fn division_by_zero_yields_the_float_that_results() {
    holds("0/0 != 0/0");
    holds("1/0 == 1/0");
    holds("-1/0 == -1/0");
}

#[test]
fn the_modulo_is_numeric_only() {
    holds("5%3 == 2");
    holds("-5%3 == -2");
    holds("5%-3 == 2");
    holds("5%0 != 5%0");
    holds("is_undef([1,2]%3)");
    holds("is_undef(5%[1,2])");
    holds("is_undef([1,2]%[3,4])");
}

#[test]
fn a_unary_minus_negates_a_vector() {
    holds("-[1,2,3] == [-1,-2,-3]");
    holds("-[[1,2],[3,4]] == [[-1,-2],[-3,-4]]");
    holds("-[1,\"a\"] == [-1,undef]");
    holds("-[true,false] == [undef,undef]");
    holds("is_undef(-\"a\")");
    holds("is_undef(-true)");
}

#[test]
fn a_list_against_a_string_is_undef() {
    holds("is_undef([1,2]+\"a\")");
    holds("is_undef([1,2]*\"a\")");
    holds("is_undef([1,2]/\"a\")");
    holds("is_undef(\"a\"+[1,2])");
    holds("is_undef(\"abc\"/2)");
}

#[test]
fn a_range_is_not_a_vector_for_arithmetic() {
    holds("is_undef([1,2]+[0:1])");
    holds("is_undef([0:2]/2)");
    holds("is_undef(2*[0:2])");
    holds("is_undef(-[0:2])");
}

#[test]
fn a_boolean_is_not_a_number_for_arithmetic() {
    holds("is_undef(true+true)");
    holds("is_undef(1+true)");
    holds("is_undef(true*true)");
    holds("is_undef(true/2)");
}

#[test]
fn arithmetic_on_undef_is_refused_by_name() {
    for src in [
        "cube([1,2] + undef);",
        "cube(undef + [1,2]);",
        "cube([1,2] * undef);",
        "cube(undef / [1,2]);",
        "cube([1,2] % undef);",
        "cube(2 ^ undef);",
        "cube(-undef);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src:?}");
        assert!(d.message.contains("undefined"), "{src:?}: {}", d.message);
    }
}

#[test]
fn a_vector_halves_into_a_translate() {
    let t = tree::to_tree(&shape("s=[4,2,0]; translate(s/2) cube(1);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [2.0, 1.0, 0.0]);
            assert!(
                matches!(t.nodes.get(&child), Some(Op::Cube { size }) if *size == [1.0, 1.0, 1.0]),
                "expected a Cube child, got {:?}",
                t.nodes.get(&child)
            );
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn a_two_element_rect_halves_into_a_translate() {
    let t = tree::to_tree(&shape(
        "rect_size=[91.5,4]; translate(rect_size/2) cube(1);",
    ));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Translate { offset, .. } => assert_eq!(offset, [45.75, 2.0, 0.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn a_negated_vector_places_a_translate() {
    let t = tree::to_tree(&shape("trans=[3,4,5]; translate(-trans) cube(1);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Translate { offset, .. } => assert_eq!(offset, [-3.0, -4.0, -5.0]),
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn sign_of_zero_is_zero_rather_than_one() {
    for condition in [
        "sign(0) == 0",
        "sign(-0) == 0",
        "sign(0/0) == 0",
        "sign(1/0) == 1",
        "sign(-1/0) == -1",
        "sign(5) == 1",
        "sign(-5) == -1",
        "sign(1e-300) == 1",
        "sign(-1e-300) == -1",
    ] {
        holds(condition);
    }
}

#[test]
fn a_colinear_winding_is_zero_so_a_degenerate_offset_leaves_the_point_alone() {
    holds("sign((62-62)*(-30+-32) + (62-62)*(-32+-64) + (62-62)*(-64+-30)) == 0");
    holds("sign((0-0)*(1+2) + (0-0)*(2+3) + (0-0)*(3+1)) == 0");
}

#[test]
fn a_right_angle_is_exact_as_in_open_scad() {
    for condition in [
        "sin(0) == 0",
        "cos(0) == 1",
        "tan(0) == 0",
        "sin(-0) == 0",
        "cos(-0) == 1",
        "tan(-0) == 0",
        "sin(90) == 1",
        "cos(90) == 0",
        "tan(90) == 1/0",
        "sin(-90) == -1",
        "cos(-90) == 0",
        "tan(-90) == -1/0",
        "sin(180) == 0",
        "cos(180) == -1",
        "tan(180) == 0",
        "sin(270) == -1",
        "cos(270) == 0",
        "tan(270) == -1/0",
        "sin(-270) == 1",
        "cos(-270) == 0",
        "tan(-270) == 1/0",
        "sin(360) == 0",
        "cos(360) == 1",
        "tan(360) == 0",
        "sin(-360) == 0",
        "cos(720180) == -1",
        "sin(450) == 1",
        "cos(450) == 0",
        "tan(450) == 1/0",
        "sin(-450) == -1",
        "tan(-450) == -1/0",
        "sin(630) == -1",
        "tan(630) == -1/0",
        "sin(-630) == 1",
        "sin(810) == 1",
        "tan(810) == 1/0",
        "sin(36090) == 1",
        "cos(36090) == 0",
        "tan(36090) == 1/0",
        "sin(3600) == 0",
    ] {
        holds(condition);
    }
}

#[test]
fn an_angle_that_is_not_a_right_angle_is_not_snapped() {
    for condition in [
        "sin(89.999999) != 1",
        "cos(90.000001) != 0",
        "tan(90.000001) != 1/0",
        "tan(90.000001) < 0",
        "cos(90.000001) < 0",
        "sin(1000000) < -0.98",
        "abs(tan(45) - 1) < 1e-15",
        "abs(cos(45) - sin(45)) < 1e-15",
    ] {
        holds(condition);
    }
}

#[test]
fn a_math_builtin_refuses_a_non_number_instead_of_propagating_undef() {
    for src in [
        "cube(cos(undef));",
        "cube(sin(undef));",
        "cube(tan(undef));",
        "cube(asin(undef));",
        "cube(acos(undef));",
        "cube(atan(undef));",
        "cube(sqrt(undef));",
        "cube(exp(undef));",
        "cube(ln(undef));",
        "cube(log(undef));",
        "cube(abs(undef));",
        "cube(sign(undef));",
        "cube(floor(undef));",
        "cube(ceil(undef));",
        "cube(round(undef));",
        "cube(cos(\"error\"));",
        "cube(cos([1,2]));",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src:?}");
        assert!(
            d.message.contains("needs a number"),
            "{src:?}: {}",
            d.message
        );
        assert!(d.message.contains("argument 1"), "{src:?}: {}", d.message);
    }
    let d = diag("cube(pow(2, undef));");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("needs a number"), "{}", d.message);
    assert!(d.message.contains("argument 2"), "{}", d.message);
    let d = diag("cube(atan2(undef, 1));");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("argument 1"), "{}", d.message);
}

#[test]
fn the_arithmetic_undef_refusal_names_the_misspelling_risk() {
    for src in [
        "cube([1,2] + undef);",
        "cube(undef + [1,2]);",
        "cube(2 * undef);",
        "cube(undef / 2);",
        "cube(2 ^ undef);",
        "cube(-undef);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src:?}");
        assert!(d.message.contains("undefined"), "{src:?}: {}", d.message);
        assert!(d.message.contains("misspelled"), "{src:?}: {}", d.message);
    }
}
