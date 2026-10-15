use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase, Shape};

const PRELUDE: &str = "include <BOSL2/std.scad>\n";

fn shape(src: &str) -> Shape {
    let source = format!("{PRELUDE}{src}");
    import(&source, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    let source = format!("{PRELUDE}{src}");
    match import(&source, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn root(src: &str) -> Op {
    let t = tree::to_tree(&shape(src));
    t.nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?} produced no root op"))
}

fn offset(src: &str) -> [f64; 3] {
    match root(src) {
        Op::Translate { offset, .. } => offset,
        _ => [0.0, 0.0, 0.0],
    }
}

fn child_of(src: &str) -> Op {
    let t = tree::to_tree(&shape(src));
    let id = match t.nodes.get(&t.root) {
        Some(Op::Translate { child, .. }) => *child,
        _ => t.root,
    };
    t.nodes
        .get(&id)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?}: the root has no child"))
}

fn leaves(src: &str) -> Vec<(Op, [f64; 3])> {
    let t = tree::to_tree(&shape(src));
    let mut out = Vec::new();
    let mut stack = vec![(t.root, [0.0; 3])];
    while let Some((id, origin)) = stack.pop() {
        match t.nodes.get(&id) {
            Some(Op::Translate { child, offset }) => stack.push((
                *child,
                [
                    origin[0] + offset[0],
                    origin[1] + offset[1],
                    origin[2] + offset[2],
                ],
            )),
            Some(Op::Rotate { child, .. }) => stack.push((*child, origin)),
            Some(Op::Union { left, right }) => {
                stack.push((*left, origin));
                stack.push((*right, origin));
            }
            Some(node) => out.push((node.clone(), origin)),
            None => {}
        }
    }
    out
}

fn origin_of(src: &str, size: [f64; 3]) -> [f64; 3] {
    let found: Vec<[f64; 3]> = leaves(src)
        .into_iter()
        .filter(|(node, _)| matches!(node, Op::Cube { size: s } if *s == size))
        .map(|(_, origin)| origin)
        .collect();
    assert_eq!(
        found.len(),
        1,
        "{src:?} has {found:?} cubes of size {size:?}"
    );
    found[0]
}

fn cylinder_origin(src: &str) -> [f64; 3] {
    let found: Vec<[f64; 3]> = leaves(src)
        .into_iter()
        .filter(|(node, _)| matches!(node, Op::Cylinder { .. }))
        .map(|(_, origin)| origin)
        .collect();
    assert_eq!(found.len(), 1, "{src:?} has {found:?} cylinders");
    found[0]
}

fn close(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
}

#[test]
fn cylinder_places_the_corpus_call_at_its_top_anchor() {
    assert!(
        close(offset("cylinder(5, 25, 25, anchor=TOP);"), [0.0, 0.0, -5.0]),
        "{:?}",
        offset("cylinder(5, 25, 25, anchor=TOP);")
    );
    match child_of("cylinder(5, 25, 25, anchor=TOP);") {
        Op::Cylinder { radius, height, .. } => {
            assert_eq!(radius, 25.0);
            assert_eq!(height, 5.0);
        }
        other => panic!("expected a Cylinder, got {other:?}"),
    }
}

#[test]
fn cylinder_keeps_its_uncentered_body_when_no_placement_is_given() {
    assert!(
        json("cylinder(5, 25, 25);").contains(r#""type":"Cylinder","radius":25.0,"height":5.0"#)
    );
    assert!(!json("cylinder(5, 25, 25);").contains("Translate"));
    assert!(json("cylinder(h=5, r=2, center=true);").contains("Translate"));
}

#[test]
fn cylinder_center_overrides_an_anchor_as_bosl2_does() {
    assert!(close(
        offset("cylinder(h=5, r=2, center=true, anchor=TOP);"),
        [0.0, 0.0, -2.5]
    ));
    assert!(close(
        offset("cylinder(h=5, r=2, center=false, anchor=TOP);"),
        [0.0, 0.0, 0.0]
    ));
}

#[test]
fn cylinder_side_anchor_on_a_cone_sits_on_the_surface_at_that_height() {
    assert!(close(
        offset("cylinder(h=10, r1=5, r2=2, anchor=[1,0,0]);"),
        [-3.5, 0.0, -5.0]
    ));
    assert!(close(
        offset("cylinder(h=10, r1=5, r2=2, anchor=[1,0,1]);"),
        [-2.0, 0.0, -10.0]
    ));
    assert!(close(
        offset("cylinder(h=10, r1=5, r2=2, anchor=[0,0,-1]);"),
        [0.0, 0.0, 0.0]
    ));
}

#[test]
fn cube_anchors_by_the_half_extents() {
    assert!(close(
        offset("cube([2,4,6], anchor=[1,-1,0]);"),
        [-2.0, 0.0, -3.0]
    ));
    assert!(close(
        offset("cube([2,4,6], anchor=[-1,-1,-1]);"),
        [0.0, 0.0, 0.0]
    ));
    assert!(close(
        offset("cube([2,4,6], center=true, anchor=TOP);"),
        [-1.0, -2.0, -3.0]
    ));
    assert!(!json("cube([2,4,6]);").contains("Translate"));
}

#[test]
fn cube_spin_and_orient_turn_the_anchored_shape() {
    assert!(close(
        offset("cube([2,4,6], anchor=BOT, spin=90);"),
        [0.0, 0.0, 0.0]
    ));
    assert!(
        json("cube([2,4,6], anchor=BOT, spin=90);").contains(r#""type":"Rotate""#),
        "{}",
        json("cube([2,4,6], anchor=BOT, spin=90);")
    );
    assert!(
        json("cube([2,4,6], anchor=BOT, orient=RIGHT);").contains(r#""type":"Rotate""#),
        "{}",
        json("cube([2,4,6], anchor=BOT, orient=RIGHT);")
    );
    assert!(!json("cube([2,4,6], anchor=BOT, spin=0, orient=UP);").contains("Rotate"));
}

#[test]
fn sphere_anchors_on_its_surface() {
    assert!(close(offset("sphere(r=5, anchor=TOP);"), [0.0, 0.0, -5.0]));
    assert!(close(offset("sphere(r=5, anchor=FRONT);"), [0.0, 5.0, 0.0]));
    assert!(close(
        offset("sphere(r=5, anchor=[1,1,1]);"),
        [-2.886751345948129, -2.886751345948129, -2.886751345948129]
    ));
    assert!(!json("sphere(r=5);").contains("Translate"));
    assert!(close(
        offset("sphere(r=5, anchor=CENTER);"),
        [0.0, 0.0, 0.0]
    ));
}

#[test]
fn an_anchored_builtin_publishes_its_geometry_to_its_children() {
    assert!(close(
        origin_of(
            "cylinder(h=10, r=5, anchor=TOP) { position(BOTTOM) cube(1); }",
            [1.0, 1.0, 1.0]
        ),
        [0.0, 0.0, -10.0]
    ));
    assert!(close(
        origin_of(
            "cube([10,20,30], anchor=BOT) { attach(TOP) cube(1); }",
            [1.0, 1.0, 1.0]
        ),
        [0.0, 0.0, 30.0]
    ));
    assert!(close(
        origin_of("sphere(r=5) { position(FRONT) cube(1); }", [1.0, 1.0, 1.0]),
        [0.0, -5.0, 0.0]
    ));
}

#[test]
fn a_child_moves_with_the_parent_it_is_anchored_to() {
    assert!(close(
        origin_of("cube([10,20,30], anchor=TOP) { cube(1); }", [1.0, 1.0, 1.0]),
        [0.0, 0.0, -15.0]
    ));
    assert!(close(
        origin_of("cube([10,20,30]) { cube(1); }", [1.0, 1.0, 1.0]),
        [5.0, 10.0, 15.0]
    ));
}

#[test]
fn align_overrides_the_anchor_of_an_anchored_builtin() {
    assert!(close(
        origin_of(
            "cuboid([10,20,30]) { align(RIGHT) cube(1); }",
            [1.0, 1.0, 1.0]
        ),
        [5.0, -0.5, -0.5]
    ));
    assert!(close(
        cylinder_origin("cuboid([10,20,30]) { align(TOP, FRONT) cylinder(h=2, r=1); }"),
        [0.0, -9.0, 15.0]
    ));
}

#[test]
fn an_anchor_the_shape_cannot_be_placed_by_is_refused_by_name() {
    for src in [
        "cube(5, anchor=undef);",
        "cube(5, anchor=\"top\");",
        "cube(5, anchor=[2,0,0]);",
        "cube(5, anchor=[1,2,3]);",
        "cylinder(h=1, r=1, anchor=[0,0,0.5]);",
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains("anchor"), "{src} -> {}", d.message);
    }
}

#[test]
fn a_spin_or_orient_the_importer_cannot_honour_is_refused_by_name() {
    for (src, want) in [
        ("cube(5, spin=undef);", "spin"),
        ("cube(5, spin=1/0);", "spin"),
        ("cube(5, orient=undef);", "orient"),
        ("cube(5, orient=[0,0,0]);", "orient"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(want), "{src} -> {}", d.message);
    }
}

#[test]
fn the_other_builtins_still_refuse_bosl2_placement_by_name() {
    for (src, want) in [
        ("polyhedron(points=[[0,0,0],[1,0,0],[0,1,0],[0,0,1]], faces=[[0,1,2],[0,1,3],[0,2,3],[1,2,3]], anchor=TOP);", "anchor"),
        ("square(2, anchor=RIGHT);", "anchor"),
        ("circle(r=2, spin=90);", "spin"),
        ("linear_extrude(2, anchor=BOTTOM) square(1);", "anchor"),
        ("rotate([0,0,90], anchor=TOP) cube(1);", "anchor"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(want), "{src} -> {}", d.message);
    }
}

#[test]
fn a_shape_argument_bosl2_does_not_give_an_anchored_builtin_is_refused() {
    for (src, want) in [
        ("cube(5, anchor=TOP, rounding=1);", "rounding"),
        ("cube(5, anchor=TOP, chamfer=1, edges=TOP);", "chamfer"),
        ("cylinder(h=1, r=1, anchor=TOP, realign=true);", "realign"),
        ("cylinder(h=1, r=1, anchor=TOP, teardrop=true);", "teardrop"),
        ("sphere(r=1, anchor=TOP, cp=[0,0,0]);", "cp"),
        ("cube(5, anchor=TOP, atype=\"hull\");", "atype"),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(want), "{src} -> {}", d.message);
    }
}

#[test]
fn an_anchored_builtin_still_reads_the_facets_it_is_given() {
    assert!(json("cylinder(5, 25, 25, anchor=TOP, $fn=64);").contains("Cylinder"));
    assert!(json("sphere(r=5, anchor=TOP, $fn=64);").contains("Sphere"));
    assert!(
        json("cylinder(5, 25, 25, anchor=TOP, $fn=64);")
            == json("cylinder(5, 25, 25, anchor=TOP, $fn=64);")
    );
}

#[test]
fn an_empty_child_list_leaves_the_anchored_builtin_alone() {
    assert_eq!(
        json("cube([2,4,6], anchor=TOP) { }"),
        json("cube([2,4,6], anchor=TOP);")
    );
    assert_eq!(
        json("cylinder(h=5, r=2, anchor=TOP) { }"),
        json("cylinder(h=5, r=2, anchor=TOP);")
    );
}
