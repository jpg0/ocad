use kernel_host::geometry::Op;
use scad_import::{dsl, import, tree, Diag, Phase};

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

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn volume(src: &str) -> f64 {
    let tree = tree::to_tree(&shape(src));
    let evaluation = kernel_host::realize(&tree, kernel_host::geometry::Tessellation { deg: 15.0 })
        .expect("the kernel accepts the tree");
    let mesh = evaluation.mesh;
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

fn bbox(src: &str) -> ([f64; 3], [f64; 3]) {
    let tree = tree::to_tree(&shape(src));
    let evaluation = kernel_host::realize(&tree, kernel_host::geometry::Tessellation { deg: 15.0 })
        .expect("the kernel accepts the tree");
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in &evaluation.mesh.vertices {
        for i in 0..3 {
            min[i] = min[i].min(v[i]);
            max[i] = max[i].max(v[i]);
        }
    }
    (min, max)
}

#[test]
fn cube_corner_and_centered() {
    let raw = json("cube([2, 4, 6]);");
    assert!(raw.contains(r#""type":"Cube","size":[2.0,4.0,6.0]"#));
    assert!(!raw.contains("Translate"), "raw cube needs no translate");

    let centered = json("cube([2, 4, 6], center=true);");
    assert!(centered.contains(r#""type":"Translate","child":1,"offset":[-1.0,-2.0,-3.0]"#));
}

#[test]
fn cube_positional_center_is_honored() {
    let j = json("cube([2, 4, 6], true);");
    assert!(
        j.contains(r#""type":"Translate","child":1,"offset":[-1.0,-2.0,-3.0]"#),
        "{j}"
    );
    assert_eq!(json("cube(2, false);"), json("cube(2);"));
}

#[test]
fn multi_axis_rotate_uses_the_kernels_euler_order() {
    use scad_import::shape::{matrix_from_euler, matrix_from_vcad_euler};

    for oscad in [[30.0, 20.0, 10.0], [45.0, 45.0, 0.0], [0.0, 45.0, 45.0]] {
        let j = json(&format!(
            "rotate([{}, {}, {}]) cube([10,2,2], center=true);",
            oscad[0], oscad[1], oscad[2]
        ));
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        let angles = v["tree"]["nodes"]
            .as_object()
            .unwrap()
            .values()
            .find_map(|n| {
                (n["type"] == "Rotate").then(|| {
                    let a = n["angles"].as_array().unwrap();
                    [
                        a[0].as_f64().unwrap(),
                        a[1].as_f64().unwrap(),
                        a[2].as_f64().unwrap(),
                    ]
                })
            })
            .expect("a Rotate node");
        let want = matrix_from_euler(oscad);
        let got = matrix_from_vcad_euler(angles);
        for i in 0..9 {
            assert!(
                (want[i] - got[i]).abs() < 1e-9,
                "rotate({oscad:?}) -> angles {angles:?}\nwant {want:?}\ngot  {got:?}"
            );
        }
    }
}

#[test]
fn sphere_and_cylinder() {
    assert!(json("sphere(r=3);").contains(r#""type":"Sphere","radius":3.0"#));
    assert!(json("sphere(d=6);").contains(r#""type":"Sphere","radius":3.0"#));
    let cyl = json("cylinder(h=10, r=2);");
    assert!(cyl.contains(r#""type":"Cylinder","radius":2.0,"height":10.0"#));
    assert!(!cyl.contains("Translate"));
    let cone = json("cylinder(h=10, r1=4, r2=1);");
    assert!(cone.contains(r#""type":"Cone","radius_bottom":4.0,"radius_top":1.0,"height":10.0"#));
}

#[test]
fn cylinder_center_and_positional_forms() {
    let c = json("cylinder(10, 5, true);");
    assert!(c.contains("Translate"));
    assert!(c.contains(r#""type":"Cylinder","radius":5.0,"height":10.0"#));
}

#[test]
fn a_two_vector_translate_pads_z_with_zero() {
    let two = bbox("translate([5,7]) cube([1,1,1]);");
    let three = bbox("translate([5,7,0]) cube([1,1,1]);");
    assert_eq!(
        two, three,
        "a 2-vector translate must match its 3-vector form"
    );
    assert_eq!(two, ([5.0, 7.0, 0.0], [6.0, 8.0, 1.0]));

    let flat = json("linear_extrude(1) translate([5,7]) square([1,1]);");
    assert_eq!(
        flat,
        json("linear_extrude(1) translate([5,7,0]) square([1,1]);"),
        "a 2-vector translate must pad z with 0 in 2D context too"
    );

    assert_eq!(
        json("scale([2,3]) cube([1,1,5]);"),
        json("scale([2,3,1]) cube([1,1,5]);")
    );
    assert_eq!(
        json("mirror([1,0]) translate([1,2,3]) cube(1);"),
        json("mirror([1,0,0]) translate([1,2,3]) cube(1);")
    );
    assert_eq!(
        json("rotate([45,0]) cube([4,1,1]);"),
        json("rotate([45,0,0]) cube([4,1,1]);")
    );
}

#[test]
fn primitive_sizes_degrade_the_way_open_scad_does() {
    assert_eq!(json("cube(undef);"), json("cube(1);"));
    assert_eq!(json("cube([1,2]);"), json("cube(1);"));
    assert_eq!(json("cube([1,2,3,4]);"), json("cube(1);"));
    assert_eq!(json("cube([1,undef,3]);"), json("cube(1);"));
    assert_eq!(json("cube([1,2,undef]);"), json("cube([1,2,1]);"));

    assert_eq!(
        json("cube([1,2,0]); cube([3,4,5]);"),
        json("cube([3,4,5]);")
    );
    assert_eq!(json("cube(0); cube([3,4,5]);"), json("cube([3,4,5]);"));
    assert_eq!(json("cube(-1); cube([3,4,5]);"), json("cube([3,4,5]);"));
    assert_eq!(json("cube(1/0); cube([3,4,5]);"), json("cube([3,4,5]);"));
    assert_eq!(
        json("cube([1,2,0/0]); cube([3,4,5]);"),
        json("cube([3,4,5]);")
    );
    assert_eq!(
        json("cube([1,2,0], center=true); cube([3,4,5]);"),
        json("cube([3,4,5]);")
    );

    assert_eq!(json("sphere(undef);"), json("sphere(1);"));
    assert_eq!(json("sphere(0); cube([3,4,5]);"), json("cube([3,4,5]);"));
    assert_eq!(json("sphere(-1); cube([3,4,5]);"), json("cube([3,4,5]);"));
    assert_eq!(json("sphere(1/0); cube([3,4,5]);"), json("cube([3,4,5]);"));

    assert_eq!(json("square(undef);"), json("square(1);"));
    match root_op("square([1,2]);") {
        Op::Square { size, .. } => assert_eq!(size, [1.0, 2.0]),
        other => panic!("expected a Square, got {other:?}"),
    }
    assert_eq!(json("square([1,2,3]);"), json("square(1);"));
    assert_eq!(json("square([1,0]); cube(1);"), json("cube(1);"));
    assert_eq!(json("square([1,1/0]); cube(1);"), json("cube(1);"));
    assert_eq!(json("square(0/0); cube(1);"), json("cube(1);"));

    assert_eq!(json("circle(undef);"), json("circle(1);"));
    assert_eq!(json("circle(0); cube(1);"), json("cube(1);"));
    assert_eq!(json("circle(1/0); cube(1);"), json("cube(1);"));
}

#[test]
fn a_lone_empty_primitive_reports_no_geometry() {
    let d = diag("cube(0);");
    assert!(d.message.contains("no geometry"), "{}", d.message);
    let d = diag("cube([1,2,0]);");
    assert!(d.message.contains("no geometry"), "{}", d.message);
}

#[test]
fn transforms_map_to_ops() {
    assert!(json("translate([1,2,3]) cube(1);").contains(r#""type":"Translate""#));
    assert!(json("rotate([0,0,45]) cube(1);").contains(r#""type":"Rotate""#));
    assert!(json("rotate(90) cube(1);").contains(r#""angles":[0.0,0.0,90.0]"#));
    assert!(json("scale([2,1,1]) cube(1);").contains(r#""type":"Scale""#));
    assert!(json("mirror([1,0,0]) cube(1);").contains(r#""type":"Mirror""#));
}

#[test]
fn axis_angle_rotate_becomes_euler() {
    let j = json("rotate(a=90, v=[0,0,1]) cube(1);");
    assert!(j.contains(r#""type":"Rotate""#));
    assert!(j.contains(r#""angles":[0.0,0.0,90.0]"#));
}

#[test]
fn cube_minus_cylinder_matches_the_dsl_fixture() {
    let src =
        "difference() { translate([-10,-10,-10]) cube(20); cylinder(h=40, r=5, center=true); }";
    let v = volume(src);
    let expected = 8000.0 - std::f64::consts::PI * 25.0 * 20.0;
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
}

#[test]
fn nary_difference_subtracts_the_union_of_the_rest() {
    let j =
        json("difference() { cube(10); translate([1,1,1]) cube(2); translate([5,5,5]) cube(2); }");
    assert_eq!(j.matches(r#""type":"Difference""#).count(), 1, "{j}");
    assert_eq!(j.matches(r#""type":"Union""#).count(), 1, "{j}");
    assert_eq!(j.matches(r#""type":"Translate""#).count(), 2, "{j}");
}

#[test]
fn intersection_and_union() {
    assert!(json("intersection() { cube(2); sphere(1); }").contains("Intersection"));
    assert!(json("union() { cube(2); sphere(1); }").contains("Union"));
}

#[test]
fn square_maps_to_the_square_op() {
    match root_op("square([10,20]);") {
        Op::Square { size, center } => {
            assert_eq!(size, [10.0, 20.0]);
            assert!(!center);
        }
        other => panic!("expected a Square, got {other:?}"),
    }
    match root_op("square(5);") {
        Op::Square { size, center } => {
            assert_eq!(size, [5.0, 5.0]);
            assert!(!center);
        }
        other => panic!("expected a Square, got {other:?}"),
    }
}

#[test]
fn square_center_fills_the_op_field() {
    match root_op("square(5, center=true);") {
        Op::Square { size, center } => {
            assert_eq!(size, [5.0, 5.0]);
            assert!(center);
        }
        other => panic!("expected a Square, got {other:?}"),
    }
    assert_eq!(
        json("square([1,2], true);"),
        json("square([1,2], center=true);")
    );
}

#[test]
fn circle_radius_and_fn_segments() {
    match root_op("circle(r=5);") {
        Op::Circle { radius, segments } => {
            assert_eq!(radius, 5.0);
            assert_eq!(segments, 0, "an unset $fn stays analytic");
        }
        other => panic!("expected a Circle, got {other:?}"),
    }
    match root_op("circle(r=5, $fn=8);") {
        Op::Circle { radius, segments } => {
            assert_eq!(radius, 5.0);
            assert_eq!(segments, 8);
        }
        other => panic!("expected a Circle, got {other:?}"),
    }
    match root_op("circle(d=10);") {
        Op::Circle { radius, .. } => assert_eq!(radius, 5.0),
        other => panic!("expected a Circle, got {other:?}"),
    }
    match root_op("$fn = 6; circle(r=1);") {
        Op::Circle { segments, .. } => assert_eq!(segments, 6),
        other => panic!("expected a Circle, got {other:?}"),
    }
}

#[test]
fn polygon_keeps_points_in_order() {
    match root_op("polygon(points=[[0,0],[10,0],[10,10]]);") {
        Op::Polygon { points } => {
            assert_eq!(points, vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
    assert_eq!(
        json("polygon([[0,0],[1,0],[0,1]]);"),
        json("polygon(points=[[0,0],[1,0],[0,1]]);")
    );
}

#[test]
fn polygon_paths_is_refused_not_ignored() {
    let d = diag("polygon(points=[[0,0],[1,0],[1,1]], paths=[[0,1,2]]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("paths"), "{}", d.message);
}

#[test]
fn linear_extrude_wraps_a_2d_child() {
    let t = tree::to_tree(&shape("linear_extrude(height=5) square([10,10]);"));
    let root = t.nodes.get(&t.root).cloned().expect("a root op");
    match root {
        Op::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            assert_eq!(height, 5.0);
            assert!(!center);
            assert_eq!(twist, 0.0);
            assert_eq!(scale, [1.0, 1.0]);
            assert_eq!(slices, 0);
            match t.nodes.get(&child).expect("the child op") {
                Op::Square { size, .. } => assert_eq!(*size, [10.0, 10.0]),
                other => panic!("expected a Square child, got {other:?}"),
            }
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn linear_extrude_passes_twist_scale_slices_through() {
    let j =
        json("linear_extrude(height=3, center=true, twist=90, scale=0.5, slices=12) circle(r=2);");
    assert!(j.contains(r#""type":"LinearExtrude""#), "{j}");
    assert!(j.contains(r#""height":3.0"#), "{j}");
    assert!(j.contains(r#""center":true"#), "{j}");
    assert!(j.contains(r#""twist":90.0"#), "{j}");
    assert!(j.contains(r#""scale":[0.5,0.5]"#), "{j}");
    assert!(j.contains(r#""slices":12"#), "{j}");
}

#[test]
fn transforms_carry_2d_geometry() {
    let t = tree::to_tree(&shape("translate([1,2,0]) square(2);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [1.0, 2.0, 0.0]);
            assert!(matches!(t.nodes.get(&child), Some(Op::Square { .. })));
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn variables_arithmetic_and_ternary() {
    let j = json("x = 3; y = x * 2; cube([x, y, x > 2 ? 1 : 5]);");
    assert!(j.contains(r#""size":[3.0,6.0,1.0]"#));
}

#[test]
fn for_loop_builds_a_union() {
    let j = json("for (i = [0:2]) translate([i*10 + 5, 0, 0]) cube(1);");
    assert_eq!(j.matches(r#""type":"Translate""#).count(), 3, "{j}");
    assert!(j.contains("Union"));
}

#[test]
fn nested_for_is_a_cartesian_product() {
    let j = json("for (i=[0:1], j=[0:1]) translate([i+5,j+5,0]) cube(1);");
    assert_eq!(j.matches(r#""type":"Translate""#).count(), 4, "{j}");
}

#[test]
fn if_else_selects_geometry() {
    assert!(json("if (true) cube(1); else sphere(1);").contains("Cube"));
    assert!(json("if (false) cube(1); else sphere(1);").contains("Sphere"));
}

#[test]
fn list_comprehensions() {
    assert!(
        json("v = [for (i=[0:3]) i*i]; cube([v[0]+1, v[1]+1, v[2]+1]);")
            .contains(r#""size":[1.0,2.0,5.0]"#)
    );
    assert!(json("v = [1, 2, each [3,4], 5]; cube([v[0], v[3], v[4]]);")
        .contains(r#""size":[1.0,4.0,5.0]"#));
}

#[test]
fn user_module_with_parameters_and_children() {
    let src = r#"
        module post(len = 10, r = 2) {
            cylinder(h = len, r = r);
            children();
        }
        post() cube(1);
    "#;
    let j = json(src);
    assert!(j.contains("Cylinder"));
    assert!(j.contains("Cube"));
}

#[test]
fn user_function_is_callable() {
    let j = json("function double(x) = x * 2; cube(double(3));");
    assert!(j.contains(r#""size":[6.0,6.0,6.0]"#));
}

#[test]
fn function_literal_value() {
    let j = json("f = function (x) x + 1; cube(f(4));");
    assert!(j.contains(r#""size":[5.0,5.0,5.0]"#));
}

#[test]
fn children_index_selects_one_child() {
    let src = r#"
        module pick() { children(1); }
        pick() { cube(2); sphere(3); }
    "#;
    assert!(json(src).contains("Sphere"));
}

#[test]
fn disable_and_background_modifiers_drop_geometry() {
    let only_sphere = json("* cube(1); sphere(2);");
    assert!(!only_sphere.contains("Cube"));
    assert!(only_sphere.contains("Sphere"));

    let no_bg = json("% cube(1); sphere(2);");
    assert!(!no_bg.contains("Cube"));
    assert!(no_bg.contains("Sphere"));
}

#[test]
fn root_modifier_overrides_the_model() {
    let j = json("cube(1); ! sphere(2);");
    assert!(j.contains("Sphere"));
    assert!(
        !j.contains("Cube"),
        "the `!` subtree should be the whole model: {j}"
    );
}

#[test]
fn builtin_math_is_in_degrees() {
    let j = json("cube(sin(90));");
    assert!(j.contains(r#""size":[1.0,1.0,1.0]"#));
}

#[test]
fn vector_arithmetic() {
    let j = json("v = [1,2,3] + [1,1,1]; cube(v);");
    assert!(j.contains(r#""size":[2.0,3.0,4.0]"#));
}

#[test]
fn a_negative_index_is_undef_like_open_scad() {
    let j = json("v = [10,20,30]; assert(is_undef(v[-1])); cube([v[0], v[1], v[2]]);");
    assert!(j.contains(r#""size":[10.0,20.0,30.0]"#), "{j}");
    let j = json("v = [10,20,30]; assert(is_undef(v[-3])); assert(is_undef(v[-4])); cube(1);");
    assert!(j.contains(r#""size":[1.0,1.0,1.0]"#), "{j}");
    let j = json("assert(is_undef([10,20,30][-1])); assert(is_undef(\"abc\"[-1])); cube(1);");
    assert!(j.contains(r#""size":[1.0,1.0,1.0]"#), "{j}");
}

#[test]
fn unsupported_construct_is_named() {
    let d = diag("minkowski() { cube(1); cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("minkowski"), "{}", d.message);
    assert_eq!(d.pos.line, 1);
}

#[test]
fn minkowski_is_still_refused() {
    let d = diag("minkowski() { cube(1); cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("minkowski"), "{}", d.message);
}

#[test]
fn parse_error_has_a_position() {
    let d = diag("cube(;");
    assert_eq!(d.phase, Phase::Parse);
    assert_eq!(d.pos.line, 1);
}

#[test]
fn eval_error_has_a_position() {
    let d = diag("x = 1;\ncube(nope + 1);");
    assert_eq!(d.phase, Phase::Eval);
    assert_eq!(d.pos.line, 2);
}

#[test]
fn empty_program_is_reported() {
    let d = diag("x = 1;");
    assert!(d.message.contains("no geometry"), "{}", d.message);
}

#[test]
fn dsl_parenthesises_negative_literals() {
    let src = "translate([-10, 0, 0]) cube(1);";
    let printed = dsl::to_dsl(&shape(src));
    assert!(printed.contains("(-10.0)"), "{printed}");
    assert!(!printed.contains(" -10.0"), "{printed}");
}

#[test]
fn dsl_restores_the_raw_frame_with_anchors() {
    let printed = dsl::to_dsl(&shape("cube(2);"));
    assert!(
        printed.contains("~anchor:(dir [bottom; left; front])"),
        "{printed}"
    );
    let printed = dsl::to_dsl(&shape("cylinder(h=3, r=1);"));
    assert!(printed.contains("~anchor:bottom"), "{printed}");
}

#[test]
fn include_inlines_definitions_and_geometry() {
    let dir = std::env::temp_dir().join(format!("scad-import-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.scad"), "module thing() { cube(3); }\n").unwrap();
    let src = "include <lib.scad>\nthing();\n";
    let j = tree::to_json(&import(src, &dir).unwrap().shape, 15.0);
    assert!(j.contains(r#""size":[3.0,3.0,3.0]"#));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_include_is_reported() {
    let d = diag("include <does-not-exist.scad>");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("does-not-exist"), "{}", d.message);
}

#[test]
fn to_stl_writes_a_binary_stl() {
    let bytes = scad_import::to_stl(&shape("cube(2);"), 15.0).expect("realizing STL");
    assert!(bytes.len() >= 84, "expected a header and a triangle count");
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    assert!(count > 0, "expected at least one triangle");
    assert_eq!(bytes.len(), 84 + 50 * count);
}
