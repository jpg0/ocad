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

fn op(t: &Tree, id: u64) -> Op {
    t.nodes
        .get(&id)
        .cloned()
        .unwrap_or_else(|| panic!("the tree has no node {id}"))
}

fn root_op(src: &str) -> Op {
    let t = scene(src);
    op(&t, t.root)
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

fn union_of(t: &Tree, id: u64) -> (u64, u64) {
    match op(t, id) {
        Op::Union { left, right } => (left, right),
        other => panic!("expected a Union, got {other:?}"),
    }
}

fn translated(t: &Tree, id: u64) -> (u64, [f64; 3]) {
    match op(t, id) {
        Op::Translate { child, offset } => (child, offset),
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn cuboid_unions_its_child_inside_its_own_frame() {
    let t = scene("cuboid([10, 10, 10]) { cube(2); }");
    let (union, offset) = translated(&t, t.root);
    assert_eq!(
        offset,
        [-5.0, -5.0, -5.0],
        "the anchor still moves the cuboid"
    );
    let (cuboid, child) = union_of(&t, union);
    assert_eq!(
        op(&t, cuboid),
        Op::Cube {
            size: [10.0, 10.0, 10.0]
        }
    );
    let (cube, child_offset) = translated(&t, child);
    assert_eq!(
        child_offset,
        [5.0, 5.0, 5.0],
        "the child moves with the cuboid's frame, not against it"
    );
    assert_eq!(
        op(&t, cube),
        Op::Cube {
            size: [2.0, 2.0, 2.0]
        }
    );
}

#[test]
fn cyl_unions_its_child_inside_its_own_frame() {
    let t = scene("cyl(h=10, r=3) { sphere(1); }");
    let (union, offset) = translated(&t, t.root);
    assert_eq!(offset, [0.0, 0.0, -5.0]);
    let (cyl, child) = union_of(&t, union);
    assert_eq!(
        op(&t, cyl),
        Op::Cylinder {
            radius: 3.0,
            height: 10.0,
            segments: 0,
        }
    );
    let (sphere, child_offset) = translated(&t, child);
    assert_eq!(child_offset, [0.0, 0.0, 5.0]);
    assert_eq!(
        op(&t, sphere),
        Op::Sphere {
            radius: 1.0,
            segments: 0,
        }
    );
}

#[test]
fn tube_and_wedge_and_pie_slice_take_children() {
    let tube = scene("tube(h=10, od=8, id=6) { cube(2); }");
    let (tube_body, tube_child) = union_of(&tube, tube.root);
    assert!(
        matches!(op(&tube, tube_body), Op::Difference { .. }),
        "the tube is still an annulus"
    );
    assert_eq!(
        op(&tube, tube_child),
        Op::Cube {
            size: [2.0, 2.0, 2.0]
        }
    );

    let wedge = scene("wedge([4, 6, 8]) { cube(1); }");
    let (wedge_body, wedge_child) = union_of(&wedge, wedge.root);
    assert!(
        matches!(op(&wedge, wedge_body), Op::Rotate { .. }),
        "the wedge is still its triangular prism"
    );
    let (cube, offset) = translated(&wedge, wedge_child);
    assert_eq!(offset, [2.0, 3.0, 4.0]);
    assert_eq!(
        op(&wedge, cube),
        Op::Cube {
            size: [1.0, 1.0, 1.0]
        }
    );

    let pie = scene("pie_slice(h=5, r=10, ang=90) { cube(1); }");
    let (pie_body, pie_child) = union_of(&pie, pie.root);
    assert!(
        matches!(op(&pie, pie_body), Op::LinearExtrude { .. }),
        "the pie slice is still its extruded sector"
    );
    let (cube, offset) = translated(&pie, pie_child);
    assert_eq!(offset, [0.0, 0.0, 2.5]);
    assert_eq!(
        op(&pie, cube),
        Op::Cube {
            size: [1.0, 1.0, 1.0]
        }
    );
}

#[test]
fn an_anchor_places_a_cuboid_and_its_child_together() {
    let t = scene("cuboid([10, 10, 10], anchor=[0, 0, -1]) { cube(2); }");
    let (union, offset) = translated(&t, t.root);
    assert_eq!(offset, [-5.0, -5.0, 0.0]);
    let (cuboid, child) = union_of(&t, union);
    assert_eq!(
        op(&t, cuboid),
        Op::Cube {
            size: [10.0, 10.0, 10.0]
        }
    );
    assert_eq!(translated(&t, child).1, [5.0, 5.0, 5.0]);
}

#[test]
fn a_spin_rotates_a_cuboid_and_its_child_together() {
    let t = scene("cuboid([10, 10, 10], spin=90) { cube(2); }");
    let inner = match op(&t, t.root) {
        Op::Rotate { child, angles } => {
            assert_eq!(angles, [0.0, 0.0, 90.0]);
            child
        }
        other => panic!("expected the spun cuboid to be a Rotate, got {other:?}"),
    };
    let (union, offset) = translated(&t, inner);
    assert_eq!(offset, [-5.0, -5.0, -5.0]);
    union_of(&t, union);
}

#[test]
fn an_empty_block_changes_nothing() {
    for (with_block, without) in [
        ("cuboid([2, 4, 6]) { }", "cuboid([2, 4, 6]);"),
        ("cyl(h=10, r=3) { }", "cyl(h=10, r=3);"),
        ("tube(h=10, od=8, id=6) { }", "tube(h=10, od=8, id=6);"),
        ("wedge([4, 6, 8]) { }", "wedge([4, 6, 8]);"),
        (
            "pie_slice(h=5, r=10, ang=90) { }",
            "pie_slice(h=5, r=10, ang=90);",
        ),
    ] {
        assert_eq!(json(with_block), json(without), "{with_block}");
    }
}

#[test]
fn the_3d_shapes_without_a_block_are_unchanged() {
    assert_eq!(
        json("cuboid([2, 4, 6]);"),
        json("translate([-1, -2, -3]) cube([2, 4, 6]);")
    );
    assert_eq!(
        json("cyl(h=10, r=3);"),
        json("translate([0, 0, -5]) cylinder(h=10, r=3);")
    );
    assert_eq!(
        json("tube(h=10, od=8, id=6);"),
        json(
            "difference() { translate([0, 0, -5]) cylinder(h=10, r=4); \
             translate([0, 0, -6]) cylinder(h=12, r=3); }"
        )
    );
    assert_eq!(
        json("wedge([4, 6, 8]);"),
        json("wedge([4, 6, 8], anchor=[-1, -1, -1]);")
    );
    assert_eq!(
        json("pie_slice(h=5, r=10, ang=90);"),
        json("pie_slice(h=5, r=10, ang=90, anchor=[0, 0, -1]);")
    );
    assert!(
        !matches!(root_op("cuboid([2, 4, 6]);"), Op::Union { .. }),
        "a childless cuboid is not a union"
    );
    assert!(
        !matches!(root_op("cyl(h=10, r=3);"), Op::Union { .. }),
        "a childless cylinder is not a union"
    );
}

#[test]
fn the_2d_shapes_union_their_children_in_their_own_frame() {
    let rect = scene("rect([10, 20]) { circle(2); }");
    let (square, circle) = union_of(&rect, rect.root);
    assert_eq!(
        op(&rect, square),
        Op::Square {
            size: [10.0, 20.0],
            center: true,
        }
    );
    assert_eq!(
        op(&rect, circle),
        Op::Circle {
            radius: 2.0,
            segments: 0,
        }
    );

    let ring = scene("ring(r1=3, r2=5) { circle(1); }");
    let (annulus, child) = union_of(&ring, ring.root);
    assert!(matches!(op(&ring, annulus), Op::Difference { .. }));
    assert_eq!(
        op(&ring, child),
        Op::Circle {
            radius: 1.0,
            segments: 0,
        }
    );

    let ellipse = scene("ellipse(r=[3, 2], anchor=[1, 1]) { square(2); }");
    let (union, offset) = translated(&ellipse, ellipse.root);
    assert_eq!(
        offset,
        [-3.0, -2.0, 0.0],
        "the anchor moves ellipse and child"
    );
    let (polygon, child) = union_of(&ellipse, union);
    assert!(matches!(op(&ellipse, polygon), Op::Polygon { .. }));
    assert_eq!(
        op(&ellipse, child),
        Op::Square {
            size: [2.0, 2.0],
            center: false,
        }
    );
}

#[test]
fn round_corners_refuses_children_because_bosl2_has_no_such_module() {
    let d = diag("round_corners(points=[[0, 0], [10, 0], [10, 10]], radius=1) { cube(1); }");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("round_corners"), "{}", d.message);
    assert!(d.message.contains("children"), "{}", d.message);
}
