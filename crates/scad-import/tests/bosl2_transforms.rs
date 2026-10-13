use kernel_host::geometry::Op;
use scad_import::shape::matrix_from_vcad_euler;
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

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn offset(src: &str) -> [f64; 3] {
    match root_op(src) {
        Op::Translate { offset, .. } => offset,
        other => panic!("expected a Translate, got {other:?}"),
    }
}

fn angles(src: &str) -> [f64; 3] {
    match root_op(src) {
        Op::Rotate { angles, .. } => angles,
        other => panic!("expected a Rotate, got {other:?}"),
    }
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let n = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / n, v[1] / n, v[2] / n]
}

fn rotate_vec(m: [f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

#[test]
fn directional_translates_choose_the_right_axis_and_sign() {
    assert_eq!(offset("up(5) cube(1);"), [0.0, 0.0, 5.0]);
    assert_eq!(offset("up(z=5) cube(1);"), [0.0, 0.0, 5.0]);
    assert_eq!(offset("zmove(5) cube(1);"), [0.0, 0.0, 5.0]);
    assert_eq!(offset("down(5) cube(1);"), [0.0, 0.0, -5.0]);
    assert_eq!(offset("left(5) cube(1);"), [-5.0, 0.0, 0.0]);
    assert_eq!(offset("right(5) cube(1);"), [5.0, 0.0, 0.0]);
    assert_eq!(offset("fwd(5) cube(1);"), [0.0, -5.0, 0.0]);
    assert_eq!(offset("back(5) cube(1);"), [0.0, 5.0, 0.0]);
}

#[test]
fn a_zero_translate_leaves_the_child_alone() {
    assert!(matches!(root_op("up() cube(1);"), Op::Cube { .. }));
    assert!(matches!(root_op("fwd(0) cube(1);"), Op::Cube { .. }));
}

#[test]
fn single_axis_rotations() {
    assert_eq!(angles("xrot(90) cube(1);"), [90.0, 0.0, 0.0]);
    assert_eq!(
        json("xrot(-30) cube(1);"),
        json("rotate([-30,0,0]) cube(1);")
    );
    assert_eq!(angles("yrot(90) cube(1);"), [0.0, 90.0, 0.0]);
    assert_eq!(angles("zrot(90) cube(1);"), [0.0, 0.0, 90.0]);
    assert_eq!(angles("zrot([0,0,90]) cube(1);"), [0.0, 0.0, 90.0]);
    assert!(matches!(root_op("xrot(0) cube(1);"), Op::Cube { .. }));
}

#[test]
fn rot_scalar_is_a_z_rotation() {
    assert_eq!(
        json("rot(90) cube([1,2,3]);"),
        json("rotate([0,0,90]) cube([1,2,3]);")
    );
    assert_eq!(json("rot(a=90) cube(1);"), json("zrot(90) cube(1);"));
}

#[test]
fn rot_vector_matches_the_builtin_rotate_order() {
    assert_eq!(
        json("rot([30,20,10]) cube([1,2,3]);"),
        json("rotate([30,20,10]) cube([1,2,3]);")
    );
    assert_eq!(
        json("rot([0,45,0]) cube([1,2,3]);"),
        json("rotate([0,45,0]) cube([1,2,3]);")
    );
}

#[test]
fn rot_axis_matches_the_builtin_axis_form() {
    assert_eq!(
        json("rot(a=90, v=[0,0,1]) cube(1);"),
        json("rotate(a=90, v=[0,0,1]) cube(1);")
    );
    assert_eq!(
        json("rot(a=30, v=[1,1,0]) cube(1);"),
        json("rotate(a=30, v=[1,1,0]) cube(1);")
    );
}

#[test]
fn rot_from_to_aligns_the_vectors() {
    assert_eq!(
        json("rot(from=[0,0,1], to=[1,0,0]) cube([1,2,3]);"),
        json("rotate(a=90, v=[0,1,0]) cube([1,2,3]);")
    );
    for (from, to) in [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([1.0, 1.0, 1.0], [1.0, -1.0, 0.0]),
        ([1.0, 2.0, 0.0], [3.0, 0.0, 0.0]),
        ([1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, -1.0, 0.0]),
        ([0.0, 0.0, 1.0], [0.0, 0.0, -1.0]),
        ([1.0, 1.0, 1.0], [1.0, 1.0, 1.0]),
    ] {
        let src = format!(
            "rot(from=[{}, {}, {}], to=[{}, {}, {}]) cube(1);",
            from[0], from[1], from[2], to[0], to[1], to[2]
        );
        if from == to {
            assert!(matches!(root_op(&src), Op::Cube { .. }), "{src}");
            continue;
        }
        let m = matrix_from_vcad_euler(angles(&src));
        let got = rotate_vec(m, unit(from));
        let want = unit(to);
        for i in 0..3 {
            assert!(
                (got[i] - want[i]).abs() < 1e-9,
                "{src}: component {i}: got {got:?}, want {want:?}"
            );
        }
    }
}

#[test]
fn rot_refuses_both_forms_at_once() {
    let d = diag("rot(a=30, from=[0,0,1], to=[1,0,0]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("from"), "{}", d.message);
    let d = diag("rot(v=[0,1,0], from=[0,0,1], to=[1,0,0]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("from"), "{}", d.message);
    let d = diag("rot(from=[0,0,1]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("together"), "{}", d.message);
}

fn affine_matrix(src: &str) -> [f64; 12] {
    match root_op(src) {
        Op::Affine { matrix, .. } => matrix,
        other => panic!("expected an Affine, got {other:?}"),
    }
}

#[test]
fn skew_lowers_to_the_bosl2_affine_matrix() {
    assert_eq!(
        affine_matrix("skew(sxy=0.5) cube(1);"),
        [1.0, 0.5, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        affine_matrix("skew(szx=-0.1) cube(1);"),
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -0.1, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        affine_matrix("skew(sxy=0.5, syx=0.3, szy=0.75) cube(1);"),
        [1.0, 0.5, 0.0, 0.0, 0.3, 1.0, 0.0, 0.0, 0.0, 0.75, 1.0, 0.0]
    );
    assert_eq!(
        affine_matrix("skew(sxz=1, syz=1, szx=1) cube(1);"),
        [1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0]
    );
}

#[test]
fn skew_angles_are_tangents() {
    for (angle, factor) in [
        ("axy", "sxy"),
        ("axz", "sxz"),
        ("ayx", "syx"),
        ("ayz", "syz"),
        ("azx", "szx"),
        ("azy", "szy"),
    ] {
        let by_angle = affine_matrix(&format!("skew({angle}=30) cube(1);"));
        let by_factor = affine_matrix(&format!("skew({factor}=tan(30)) cube(1);"));
        assert_eq!(by_angle, by_factor, "{angle} does not match {factor}");
    }
}

#[test]
fn a_shear_free_skew_leaves_the_child_alone() {
    assert!(matches!(root_op("skew() cube(1);"), Op::Cube { .. }));
    assert!(matches!(root_op("skew(sxy=0) cube(1);"), Op::Cube { .. }));
    for src in ["skew();", "skew(szx=-0.1);"] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval);
        assert!(d.message.contains("no geometry"), "{src}: {}", d.message);
    }
}

#[test]
fn skew_refuses_a_parameter_form_it_cannot_honour() {
    let d = diag("skew(p=[[1,0,0,0],[0,1,0,0],[0,0,1,0],[0,0,0,1]]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("p="), "{}", d.message);
    let d = diag("skew(0.5) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("p"), "{}", d.message);
    let d = diag("skew(sxy=0.5, axy=30) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("sxy"), "{}", d.message);
    assert!(d.message.contains("axy"), "{}", d.message);
    let d = diag("skew(sxy=[1,2]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("sxy"), "{}", d.message);
    let d = diag("skew(silly=1) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("silly"), "{}", d.message);
}

#[test]
fn zscale_scales_along_z_only() {
    match root_op("zscale(2) cube(1);") {
        Op::Scale { factor, .. } => assert_eq!(factor, [1.0, 1.0, 2.0]),
        other => panic!("expected a Scale, got {other:?}"),
    }
    match root_op("zscale([1,1,3]) cube(1);") {
        Op::Scale { factor, .. } => assert_eq!(factor, [1.0, 1.0, 3.0]),
        other => panic!("expected a Scale, got {other:?}"),
    }
    assert!(matches!(root_op("zscale() cube(1);"), Op::Cube { .. }));
    let d = diag("zscale([2,2,2]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("zscale"), "{}", d.message);
}

#[test]
fn a_center_point_is_wrapped_in_translates() {
    assert_eq!(
        json("rot([0,0,90], cp=[10,0,0]) cube(1);"),
        json("translate([10,0,0]) rotate([0,0,90]) translate([-10,0,0]) cube(1);")
    );
    assert_eq!(
        json("yrot(180, cp=[5,0,0]) cube(1);"),
        json("translate([5,0,0]) rotate([0,180,0]) translate([-5,0,0]) cube(1);")
    );
    assert_eq!(
        json("zrot([0,0,90], cp=[1,2]) cube(1);"),
        json("translate([1,2,0]) rotate([0,0,90]) translate([-1,-2,0]) cube(1);")
    );
}

#[test]
fn a_transform_without_children_contributes_nothing() {
    let d = diag("up(5);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("no geometry"), "{}", d.message);
}

#[test]
fn an_argument_that_cannot_be_honoured_is_refused() {
    let d = diag("up(silly=3) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("silly"), "{}", d.message);
    let d = diag("xrot(30, p=[1,2,3]) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("p="), "{}", d.message);
    let d = diag("rot(a=30, reverse=true) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("reverse"), "{}", d.message);
}
