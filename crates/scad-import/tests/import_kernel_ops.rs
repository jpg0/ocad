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

#[test]
fn hull_of_two_cubes_is_a_hull_op() {
    let t = tree::to_tree(&shape("hull() { cube(1); translate([10,0,0]) cube(1); }"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Hull { child } => match t.nodes.get(&child).expect("the hull child") {
            Op::Union { .. } => {}
            other => panic!("expected the children union under the hull, got {other:?}"),
        },
        other => panic!("expected a Hull, got {other:?}"),
    }
}

#[test]
fn hull_without_children_is_refused() {
    let d = diag("hull();");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("hull"), "{}", d.message);
}

#[test]
fn offset_delta_is_an_offset_inside_a_linear_extrude() {
    let t = tree::to_tree(&shape("linear_extrude(2) offset(delta=1) square(4);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::LinearExtrude { child, height, .. } => {
            assert_eq!(height, 2.0);
            match t.nodes.get(&child).expect("the extrusion child") {
                Op::Offset {
                    child: inner,
                    delta,
                    segments,
                    join,
                } => {
                    assert_eq!(*delta, 1.0);
                    assert_eq!(*segments, 0, "an unset $fn stays analytic");
                    assert_eq!(*join, kernel_host::geometry::OffsetJoin::Sharp);
                    assert!(matches!(t.nodes.get(inner), Some(Op::Square { .. })));
                }
                other => panic!("expected an Offset, got {other:?}"),
            }
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn offset_r_is_refused_by_name() {
    let d = diag("offset(r=1) square(4);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`r=`"), "{}", d.message);
}

#[test]
fn offset_chamfer_and_solids_are_refused() {
    let d = diag("offset(delta=1, chamfer=true) square(4);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("chamfer"), "{}", d.message);

    let d = diag("offset(delta=1) cube(2);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("3D"), "{}", d.message);
}

#[test]
fn rotate_extrude_revolves_a_2d_profile() {
    let t = tree::to_tree(&shape("rotate_extrude(angle=90) circle(r=2);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::RotateExtrude {
            child,
            angle,
            segments,
        } => {
            assert_eq!(angle, 90.0);
            assert_eq!(segments, 0);
            assert!(matches!(
                t.nodes.get(&child),
                Some(Op::Circle { radius, .. }) if *radius == 2.0
            ));
        }
        other => panic!("expected a RotateExtrude, got {other:?}"),
    }
}

#[test]
fn rotate_extrude_defaults_the_angle_and_maps_fn_to_segments() {
    match root_op("rotate_extrude($fn=24) square(1);") {
        Op::RotateExtrude {
            angle, segments, ..
        } => {
            assert_eq!(angle, 360.0, "a missing angle is a full turn");
            assert_eq!(segments, 24);
        }
        other => panic!("expected a RotateExtrude, got {other:?}"),
    }
    match root_op("rotate_extrude(angle=0) square(1);") {
        Op::RotateExtrude { angle, .. } => assert_eq!(angle, 0.0),
        other => panic!("expected a RotateExtrude, got {other:?}"),
    }
}

#[test]
fn rotate_extrude_of_a_solid_is_refused() {
    let d = diag("rotate_extrude() cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("2D"), "{}", d.message);

    let d = diag("rotate_extrude(angle=-90) square(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("angle"), "{}", d.message);
}

#[test]
fn projection_cut_is_a_projection_op() {
    let t = tree::to_tree(&shape("projection(cut=true) sphere(3);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Projection { child, cut } => {
            assert!(cut);
            assert!(matches!(t.nodes.get(&child), Some(Op::Sphere { .. })));
        }
        other => panic!("expected a Projection, got {other:?}"),
    }
}

#[test]
fn projection_without_cut_passes_false_through() {
    match root_op("projection() cube(1);") {
        Op::Projection { cut, .. } => assert!(!cut, "OpenSCAD's cut defaults to false"),
        other => panic!("expected a Projection, got {other:?}"),
    }
    match root_op("projection(true) cube(1);") {
        Op::Projection { cut, .. } => assert!(cut),
        other => panic!("expected a Projection, got {other:?}"),
    }
}

#[test]
fn resize_passes_the_target_size() {
    let t = tree::to_tree(&shape("resize([10,5,3]) cube(2);"));
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Resize { child, size, auto } => {
            assert_eq!(size, [10.0, 5.0, 3.0]);
            assert_eq!(auto, [false, false, false]);
            assert!(matches!(t.nodes.get(&child), Some(Op::Cube { .. })));
        }
        other => panic!("expected a Resize, got {other:?}"),
    }
}

#[test]
fn resize_takes_a_scalar_and_an_auto_vector() {
    match root_op("resize(4) cube(2);") {
        Op::Resize { size, auto, .. } => {
            assert_eq!(size, [4.0, 4.0, 4.0]);
            assert_eq!(auto, [false, false, false]);
        }
        other => panic!("expected a Resize, got {other:?}"),
    }
    match root_op("resize([10,0,3], auto=[false,true,false]) cube(2);") {
        Op::Resize { size, auto, .. } => {
            assert_eq!(size, [10.0, 0.0, 3.0]);
            assert_eq!(
                auto,
                [false, true, false],
                "a 0 entry scales from the explicit axes when auto asks for it"
            );
        }
        other => panic!("expected a Resize, got {other:?}"),
    }
}

#[test]
fn resize_zero_without_auto_is_refused() {
    let d = diag("resize([10,0,3]) cube(2);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("newsize"), "{}", d.message);
}

#[test]
fn unknown_named_arguments_are_refused_by_name() {
    for src in [
        "hull(anchor=[0,0,0]) { cube(1); }",
        "offset(delta=1, rounding=2) square(2);",
        "rotate_extrude(angle=90, anchor=[0,0,1]) circle(1);",
        "projection(cut=true, tease=1) sphere(1);",
        "resize([1,1,1], tease=1) cube(1);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval);
        assert!(
            d.message.contains("is not an argument"),
            "{src}: {}",
            d.message
        );
    }
}

#[test]
fn minkowski_and_text_are_still_refused() {
    let d = diag("minkowski() { cube(1); cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("minkowski"), "{}", d.message);

    let d = diag("text(\"x\");");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("text"), "{}", d.message);
}
