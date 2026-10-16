use kernel_host::geometry::{OffsetJoin, Op};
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
fn hull_without_children_leaves_a_model_with_no_geometry() {
    let d = diag("hull();");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("no geometry"), "{}", d.message);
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
fn offset_r_is_a_round_join() {
    match root_op("offset(r=2) square(4);") {
        Op::Offset {
            delta,
            segments,
            join,
            ..
        } => {
            assert_eq!(delta, 2.0);
            assert_eq!(segments, 0, "an unset $fn stays analytic");
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
}

#[test]
fn a_positional_offset_is_the_same_round_join_as_r() {
    let positional = root_op("offset(2) square(4);");
    assert_eq!(positional, root_op("offset(r=2) square(4);"));
    assert_eq!(
        positional,
        root_op("offset(2, chamfer=true) square(4);"),
        "a chamfer only bites a `delta=` offset"
    );
}

#[test]
fn offset_with_no_arguments_is_a_round_grow_by_one() {
    match root_op("offset() square(4);") {
        Op::Offset { delta, join, .. } => {
            assert_eq!(delta, 1.0, "OpenSCAD's default with no argument is r = 1");
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
}

#[test]
fn offset_chamfer_with_delta_is_a_chamfer_join() {
    match root_op("offset(delta=1, chamfer=true) square(4);") {
        Op::Offset { delta, join, .. } => {
            assert_eq!(delta, 1.0);
            assert_eq!(join, OffsetJoin::Chamfer);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
}

#[test]
fn offset_prefers_r_over_delta() {
    match root_op("offset(r=2, delta=3) square(4);") {
        Op::Offset { delta, join, .. } => {
            assert_eq!(delta, 2.0, "`r` wins over `delta`, as OpenSCAD warns");
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
    match root_op("offset(delta=3, r=2) square(4);") {
        Op::Offset { delta, join, .. } => {
            assert_eq!(delta, 2.0);
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
    let imported = import("offset(r=2, delta=3) square(4);", ".").expect("import");
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0].message.contains("`delta`"),
        "dropping `delta` must not be silent: {:?}",
        imported.warnings
    );
}

#[test]
fn offset_chamfer_that_is_not_a_boolean_keeps_a_sharp_join() {
    let imported = import("offset(delta=1, chamfer=1) square(4);", ".").expect("import");
    let t = tree::to_tree(&imported.shape);
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Offset { join, .. } => assert_eq!(
            join,
            OffsetJoin::Sharp,
            "OpenSCAD only chamfers when `chamfer` is the boolean `true`"
        ),
        other => panic!("expected an Offset, got {other:?}"),
    }
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
}

#[test]
fn offset_ignores_a_distance_that_is_not_a_number() {
    let imported = import("offset(r=\"wide\") square(4);", ".").expect("import");
    let t = tree::to_tree(&imported.shape);
    match t.nodes.get(&t.root).cloned().expect("a root op") {
        Op::Offset { delta, join, .. } => {
            assert_eq!(
                delta, 1.0,
                "a non-number `r` leaves OpenSCAD's default r = 1"
            );
            assert_eq!(join, OffsetJoin::Round);
        }
        other => panic!("expected an Offset, got {other:?}"),
    }
    assert_eq!(imported.warnings.len(), 1, "{:?}", imported.warnings);
    assert!(
        imported.warnings[0].message.contains("`r`"),
        "{:?}",
        imported.warnings
    );
}

#[test]
fn offset_of_a_solid_is_refused() {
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
fn a_set_operation_the_tree_cannot_carry_is_refused() {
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
fn linear_extrude_scale_takes_a_number_or_a_pair() {
    match root_op("linear_extrude(10, scale=[0.5, 1.5]) square(4);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [0.5, 1.5]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
    match root_op("linear_extrude(10, scale=0.5) square(4);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [0.5, 0.5]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
    match root_op("linear_extrude(10) square(4);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [1.0, 1.0]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn linear_extrude_scale_pairs_reach_the_tree_verbatim() {
    let j = tree::to_json(
        &shape("linear_extrude(10, scale=[0.930987, 0.936434]) square(4);"),
        15.0,
    );
    assert!(j.contains(r#""scale":[0.930987,0.936434]"#), "{j}");
}

#[test]
fn linear_extrude_scale_clamps_each_axis_on_its_own() {
    match root_op("linear_extrude(10, scale=[-1, 2]) square(4);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [0.0, 2.0]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
    match root_op("linear_extrude(10, scale=[2, -0.5]) square(4);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, [2.0, 0.0]),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn linear_extrude_scale_of_another_shape_is_refused_by_name() {
    for src in [
        "linear_extrude(10, scale=[1, 2, 3]) square(4);",
        "linear_extrude(10, scale=[1]) square(4);",
        "linear_extrude(10, scale=\"wide\") square(4);",
        "linear_extrude(10, scale=[1, [2]]) square(4);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval);
        assert!(d.message.contains("`scale`"), "{src}: {}", d.message);
    }
}
