use kernel_host::geometry::{Op, Tree};
use scad_import::{import, tree, Diag, Phase};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn scene(src: &str) -> Tree {
    tree::to_tree(&shape(src))
}

fn root_op(src: &str) -> Op {
    let t = scene(src);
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

#[test]
fn a_plain_cuboid_is_centred() {
    assert_eq!(
        json("cuboid([2, 4, 6]);"),
        json("translate([-1, -2, -3]) cube([2, 4, 6]);")
    );
    match root_op("cuboid([2, 4, 6]);") {
        Op::Translate { offset, .. } => assert_eq!(offset, [-1.0, -2.0, -3.0]),
        other => panic!("expected a centred Translate, got {other:?}"),
    }
}

#[test]
fn a_cuboid_defaults_to_a_centred_unit_cube() {
    assert_eq!(json("cuboid();"), json("cube(1, center=true);"));
    assert_eq!(json("cuboid(size=3);"), json("cuboid(3);"));
    assert_eq!(json("cuboid(3, center=true);"), json("cuboid(3);"));
}

#[test]
fn cuboid_rounding_wraps_the_cube_in_an_edge_blend() {
    let t = scene("cuboid([2, 4, 6], rounding=1);");
    let root = t.nodes.get(&t.root).expect("a root op");
    let child = match root {
        Op::Translate { child, offset } => {
            assert_eq!(offset, &[-1.0, -2.0, -3.0]);
            *child
        }
        other => panic!("expected a Translate, got {other:?}"),
    };
    let grandchild = match t.nodes.get(&child).expect("an EdgeBlend") {
        Op::EdgeBlend {
            child,
            radius,
            chamfer,
        } => {
            assert_eq!(*radius, 1.0);
            assert!(!*chamfer, "rounding is a fillet, not a chamfer");
            *child
        }
        other => panic!("expected an EdgeBlend, got {other:?}"),
    };
    match t.nodes.get(&grandchild).expect("a Cube") {
        Op::Cube { size } => assert_eq!(size, &[2.0, 4.0, 6.0]),
        other => panic!("expected a Cube, got {other:?}"),
    }
}

#[test]
fn cuboid_chamfer_wraps_the_cube_in_a_chamfering_edge_blend() {
    let t = scene("cuboid([2, 4, 6], chamfer=0.5);");
    let child = match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, .. } => *child,
        other => panic!("expected a Translate, got {other:?}"),
    };
    match t.nodes.get(&child).expect("an EdgeBlend") {
        Op::EdgeBlend {
            radius, chamfer, ..
        } => {
            assert_eq!(*radius, 0.5);
            assert!(*chamfer, "chamfer is a chamfer, not a fillet");
        }
        other => panic!("expected a chamfering EdgeBlend, got {other:?}"),
    }
}

#[test]
fn cuboid_edges_subset_is_refused_not_widened_to_all() {
    let d = diag("cuboid([2, 4, 6], rounding=1, edges=[0, 1]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("edges"), "{}", d.message);
    let d = diag("cuboid([2, 4, 6], rounding=1, except=[0, 1]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("except"), "{}", d.message);
}

#[test]
fn cuboid_anchor_translates_by_the_half_extents() {
    assert_eq!(
        json("cuboid([2, 4, 6], anchor=[-1, -1, -1]);"),
        json("cube([2, 4, 6]);")
    );
    assert_eq!(
        offset("cuboid([2, 4, 6], anchor=[0, 0, 1]);"),
        [-1.0, -2.0, -6.0]
    );
    assert_eq!(
        offset("cuboid([2, 4, 6], anchor=[1, 0, 0]);"),
        [-2.0, -2.0, -3.0]
    );
    assert_eq!(
        json("cuboid([2, 4, 6], anchor=[0, 0, 0]);"),
        json("cuboid([2, 4, 6]);")
    );
}

#[test]
fn cuboid_center_false_puts_the_min_corner_at_the_origin() {
    assert_eq!(
        json("cuboid([2, 4, 6], center=false);"),
        json("cube([2, 4, 6]);")
    );
}

#[test]
fn cuboid_spin_rotates_about_z_after_anchoring() {
    assert_eq!(
        json("cuboid([2, 4, 6], spin=90);"),
        json("rotate([0, 0, 90]) translate([-1, -2, -3]) cube([2, 4, 6]);")
    );
}

#[test]
fn bad_cuboid_arguments_are_named_refusals() {
    let d = diag("cuboid([2, 4, 6], rounding=2);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("fit"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], rounding=1, chamfer=1);");
    assert!(d.message.contains("rounding"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], rounding=-1);");
    assert!(d.message.contains("negative"), "{}", d.message);

    let d = diag("cuboid([2, 4, 6], p1=[0, 0, 0]);");
    assert!(d.message.contains("p1"), "{}", d.message);

    let d = diag("cuboid(2, anchor=[2, 0, 0]);");
    assert!(d.message.contains("anchor"), "{}", d.message);

    let d = diag("cuboid(2, nonsense=1);");
    assert!(d.message.contains("nonsense"), "{}", d.message);
}

#[test]
fn extra_positional_arguments_are_refused_not_ignored() {
    let d = diag("cuboid([2, 4, 6], [0, 0, 0]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("positional"), "{}", d.message);

    let d = diag("cyl(10, 3, true, 5);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("positional"), "{}", d.message);

    let d = diag("cyl(h=1, l=2, r=1);");
    assert!(d.message.contains("only one"), "{}", d.message);
}

#[test]
fn cyl_is_centred_on_z_by_default() {
    assert_eq!(
        json("cyl(h=10, r=3);"),
        json("translate([0, 0, -5]) cylinder(h=10, r=3);")
    );
    assert_eq!(json("cyl(10, 3);"), json("cyl(h=10, r=3);"));
    assert_eq!(json("cyl(h=4, d=6);"), json("cyl(h=4, r=3);"));
}

#[test]
fn cyl_center_false_sits_on_the_origin() {
    assert_eq!(
        json("cyl(h=10, r=3, center=false);"),
        json("cylinder(h=10, r=3);")
    );
    assert_eq!(
        json("cyl(h=10, r=3, anchor=[0, 0, -1]);"),
        json("cyl(h=10, r=3, center=false);")
    );
}

#[test]
fn cyl_becomes_a_cone_when_the_radii_differ() {
    assert_eq!(
        json("cyl(h=10, r1=3, r2=1);"),
        json("translate([0, 0, -5]) cylinder(h=10, r1=3, r2=1);")
    );
    assert_eq!(
        offset("cyl(h=10, r=3, anchor=[0, 0, 1]);"),
        [0.0, 0.0, -10.0]
    );
}

#[test]
fn cyl_chamfered_or_rounded_ends_are_refused() {
    for (src, arg) in [
        ("cyl(h=10, r=3, chamfer=1);", "chamfer"),
        ("cyl(h=10, r=3, rounding=1);", "rounding"),
        ("cyl(h=10, r=3, chamfer2=1);", "chamfer2"),
        ("cyl(h=10, r=3, realign=true);", "realign"),
        ("cyl(h=10, r=3, $fn=40, circum=true);", "circum"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn tube_is_an_annulus_extended_past_both_ends() {
    assert_eq!(
        json("tube(h=10, od=8, id=6);"),
        json(
            "difference() { translate([0, 0, -5]) cylinder(h=10, r=4); \
             translate([0, 0, -6]) cylinder(h=12, r=3); }"
        )
    );
    match root_op("tube(h=10, od=8, id=6);") {
        Op::Difference { left, right } => {
            let t = scene("tube(h=10, od=8, id=6);");
            assert!(matches!(t.nodes.get(&left), Some(Op::Translate { .. })));
            assert!(matches!(t.nodes.get(&right), Some(Op::Translate { .. })));
        }
        other => panic!("expected a Difference, got {other:?}"),
    }
}

#[test]
fn tube_uses_or_ir_and_wall_too() {
    assert_eq!(
        json("tube(h=10, or=4, ir=3);"),
        json("tube(h=10, od=8, id=6);")
    );
    assert_eq!(
        json("tube(h=10, or=4, wall=1);"),
        json("tube(h=10, od=8, id=6);")
    );
}

#[test]
fn tube_anchor_moves_the_whole_difference() {
    assert_eq!(
        offset("tube(h=10, od=8, id=6, anchor=[0, 0, -1]);"),
        [0.0, 0.0, 5.0]
    );
    let t = scene("tube(h=10, od=8, id=6, anchor=[0, 0, -1]);");
    match t.nodes.get(&t.root) {
        Some(Op::Translate { child, .. }) => {
            assert!(matches!(t.nodes.get(child), Some(Op::Difference { .. })));
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn tube_with_differing_end_radii_is_refused() {
    for (src, arg) in [
        ("tube(h=10, od1=8, od2=6, id=4);", "od1"),
        ("tube(h=10, od=8, id=6, chamfer=1);", "chamfer"),
        ("tube(h=10, od=8, id=6, teardrop=true);", "teardrop"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(arg), "{src} -> {}", d.message);
    }
}

#[test]
fn wedge_is_a_triangular_prism_in_its_min_corner() {
    let t = scene("wedge([4, 6, 8]);");
    let extrude = match t.nodes.get(&t.root).expect("a root op") {
        Op::Rotate { child, angles } => {
            assert_eq!(angles, &[0.0, 90.0, 0.0]);
            *child
        }
        other => panic!("expected a Rotate, got {other:?}"),
    };
    let polygon = match t.nodes.get(&extrude).expect("a LinearExtrude") {
        Op::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            assert_eq!(*height, 4.0);
            assert!(!*center);
            assert_eq!(*twist, 0.0);
            assert_eq!(*scale, 1.0);
            assert_eq!(*slices, 0);
            *child
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    };
    match t.nodes.get(&polygon).expect("a Polygon") {
        Op::Polygon { points } => {
            assert_eq!(points, &vec![[0.0, 0.0], [0.0, 6.0], [-8.0, 0.0]]);
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

#[test]
fn wedge_defaults_to_its_corner_and_anchors_elsewhere() {
    assert_eq!(
        json("wedge([4, 6, 8]);"),
        json("wedge([4, 6, 8], anchor=[-1, -1, -1]);")
    );
    assert_eq!(offset("wedge([4, 6, 8], center=true);"), [-2.0, -3.0, -4.0]);
    assert_eq!(
        json("wedge([4, 6, 8], anchor=[0, 0, 0]);"),
        json("translate([-2, -3, -4]) wedge([4, 6, 8]);")
    );
}

#[test]
fn pie_slice_is_a_polygon_sector_extruded_upwards() {
    let t = scene("pie_slice(h=5, r=10, ang=90);");
    let polygon = match t.nodes.get(&t.root).expect("a root op") {
        Op::LinearExtrude {
            child,
            height,
            center,
            scale,
            ..
        } => {
            assert_eq!(*height, 5.0);
            assert!(
                !*center,
                "the default anchor is BOTTOM, so it grows from z = 0"
            );
            assert_eq!(*scale, 1.0);
            *child
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    };
    match t.nodes.get(&polygon).expect("a Polygon") {
        Op::Polygon { points } => {
            assert_eq!(points.first(), Some(&[10.0, 0.0]));
            assert_eq!(points.last(), Some(&[0.0, 0.0]));
            assert!(
                points
                    .iter()
                    .any(|p| p[0].abs() < 1e-9 && (p[1] - 10.0).abs() < 1e-9),
                "the 90-degree ray is missing: {points:?}"
            );
        }
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

#[test]
fn pie_slice_anchors_and_tapers() {
    assert_eq!(
        json("pie_slice(h=5, r=10, ang=90, anchor=[0, 0, -1]);"),
        json("pie_slice(h=5, r=10, ang=90);")
    );
    assert_eq!(
        offset("pie_slice(h=5, r=10, ang=90, center=true);"),
        [0.0, 0.0, -2.5]
    );
    match root_op("pie_slice(h=5, r1=10, r2=5, ang=90);") {
        Op::LinearExtrude { scale, .. } => assert_eq!(scale, 0.5),
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn pie_slice_full_turn_is_refused() {
    let d = diag("pie_slice(h=5, r=10, ang=360);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("ang"), "{}", d.message);
}

#[test]
fn children_of_a_shape_module_are_unioned_with_it_not_dropped() {
    let j = json("cuboid(2) cube(1);");
    assert!(j.contains(r#""type":"Union""#), "{j}");
    assert!(j.contains(r#""type":"Cube","size":[1.0,1.0,1.0]"#), "{j}");
    let t = scene("cuboid(2) cube(1);");
    match t.nodes.get(&t.root).expect("a root op") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, &[-1.0, -1.0, -1.0]);
            assert!(matches!(t.nodes.get(child), Some(Op::Union { .. })));
        }
        other => panic!("expected the anchored cuboid to be a Translate, got {other:?}"),
    }
}
