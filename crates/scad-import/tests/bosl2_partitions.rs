use kernel_host::geometry::{Op, Tree};
use scad_import::{import, tree, Diag};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn tree_of(src: &str) -> Tree {
    tree::to_tree(&shape(src))
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to be refused"),
        Err(e) => e,
    }
}

fn op(t: &Tree, id: u64) -> Op {
    t.nodes
        .get(&id)
        .cloned()
        .unwrap_or_else(|| panic!("node {id} is missing"))
}

fn flatten_union(t: &Tree, id: u64, out: &mut Vec<u64>) {
    if let Op::Union { left, right } = op(t, id) {
        flatten_union(t, left, out);
        flatten_union(t, right, out);
    } else {
        out.push(id);
    }
}

fn copy_offsets(t: &Tree) -> Vec<[f64; 3]> {
    let mut ids = Vec::new();
    flatten_union(t, t.root, &mut ids);
    ids.iter()
        .map(|id| match op(t, *id) {
            Op::Translate { offset, .. } => offset,
            Op::Cube { .. } => [0.0, 0.0, 0.0],
            other => panic!("expected a translated copy, got {other:?}"),
        })
        .collect()
}

fn union_count(t: &Tree) -> usize {
    t.nodes
        .values()
        .filter(|o| matches!(o, Op::Union { .. }))
        .count()
}

#[test]
fn top_half_intersects_the_upper_half_space() {
    let t = tree_of("top_half() cube(10);");
    let Op::Intersection { left, right } = op(&t, t.root) else {
        panic!("expected an Intersection, got {:?}", op(&t, t.root));
    };
    match op(&t, left) {
        Op::Cube { size } => assert_eq!(size, [10.0, 10.0, 10.0]),
        other => panic!("expected the child Cube, got {other:?}"),
    }
    match op(&t, right) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [-50.0, -50.0, 0.0]);
            match op(&t, child) {
                Op::Cube { size } => assert_eq!(size, [100.0, 100.0, 100.0]),
                other => panic!("expected the masking Cube, got {other:?}"),
            }
        }
        other => panic!("expected the mask placed by a Translate, got {other:?}"),
    }
}

#[test]
fn bottom_half_intersects_the_lower_half_space() {
    let t = tree_of("bottom_half() cube(10);");
    let Op::Intersection { right, .. } = op(&t, t.root) else {
        panic!("expected an Intersection, got {:?}", op(&t, t.root));
    };
    match op(&t, right) {
        Op::Translate { offset, .. } => assert_eq!(offset, [-50.0, -50.0, -100.0]),
        other => panic!("expected the mask placed by a Translate, got {other:?}"),
    }
}

#[test]
fn half_honours_the_mask_size_and_cut_plane() {
    let t = tree_of("top_half(s=10, z=4) cube(2);");
    let Op::Intersection { right, .. } = op(&t, t.root) else {
        panic!("expected an Intersection, got {:?}", op(&t, t.root));
    };
    match op(&t, right) {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [-5.0, -5.0, 4.0]);
            match op(&t, child) {
                Op::Cube { size } => assert_eq!(size, [10.0, 10.0, 10.0]),
                other => panic!("expected the masking Cube, got {other:?}"),
            }
        }
        other => panic!("expected the mask placed by a Translate, got {other:?}"),
    }
}

#[test]
fn half_cuts_the_union_of_its_children() {
    let t = tree_of("top_half() { cube(1); translate([0,0,5]) sphere(1); }");
    let Op::Intersection { left, .. } = op(&t, t.root) else {
        panic!("expected an Intersection, got {:?}", op(&t, t.root));
    };
    assert!(
        matches!(op(&t, left), Op::Union { .. }),
        "the children should be unioned before cutting"
    );
}

#[test]
fn grid_copies_spacing_centers_a_square_grid() {
    let t = tree_of("grid_copies(spacing=10) cube(1);");
    assert_eq!(
        copy_offsets(&t),
        vec![
            [-5.0, -5.0, 0.0],
            [5.0, -5.0, 0.0],
            [-5.0, 5.0, 0.0],
            [5.0, 5.0, 0.0],
        ]
    );
    assert_eq!(union_count(&t), 3);
}

#[test]
fn grid_copies_honours_a_pair_of_spacings_and_counts() {
    let t = tree_of("grid_copies(spacing=[4,6], n=[2,2]) cube(1);");
    assert_eq!(
        copy_offsets(&t),
        vec![
            [-2.0, -3.0, 0.0],
            [2.0, -3.0, 0.0],
            [-2.0, 3.0, 0.0],
            [2.0, 3.0, 0.0],
        ]
    );
}

#[test]
fn grid_copies_scalar_count_keeps_the_center_copy() {
    let t = tree_of("grid_copies(spacing=2, n=3) cube(1);");
    assert_eq!(
        copy_offsets(&t),
        vec![
            [-2.0, -2.0, 0.0],
            [0.0, -2.0, 0.0],
            [2.0, -2.0, 0.0],
            [-2.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [-2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [2.0, 2.0, 0.0],
        ]
    );
    assert_eq!(union_count(&t), 8);
}

#[test]
fn grid_copies_derives_the_count_from_size_and_spacing() {
    let t = tree_of("grid_copies(size=[30,30], spacing=10) cube(1);");
    let got = copy_offsets(&t);
    assert_eq!(got.len(), 16);
    assert_eq!(got[0], [-15.0, -15.0, 0.0]);
    assert_eq!(got[3], [15.0, -15.0, 0.0]);
    assert_eq!(got[15], [15.0, 15.0, 0.0]);
}

#[test]
fn grid_copies_derives_the_spacing_from_size_and_count() {
    let t = tree_of("grid_copies(size=30, n=3) cube(1);");
    assert_eq!(
        copy_offsets(&t),
        vec![
            [-15.0, -15.0, 0.0],
            [0.0, -15.0, 0.0],
            [15.0, -15.0, 0.0],
            [-15.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [15.0, 0.0, 0.0],
            [-15.0, 15.0, 0.0],
            [0.0, 15.0, 0.0],
            [15.0, 15.0, 0.0],
        ]
    );
}

#[test]
fn yflip_copy_unions_the_shape_with_its_y_mirror() {
    let t = tree_of("yflip_copy() cube([2,4,6]);");
    let Op::Union { left, right } = op(&t, t.root) else {
        panic!("expected a Union, got {:?}", op(&t, t.root));
    };
    match op(&t, left) {
        Op::Cube { size } => assert_eq!(size, [2.0, 4.0, 6.0]),
        other => panic!("expected the original Cube first, got {other:?}"),
    }
    match op(&t, right) {
        Op::Mirror {
            child,
            plane_origin,
            plane_normal,
        } => {
            assert_eq!(plane_origin, [0.0, 0.0, 0.0]);
            assert_eq!(plane_normal, [0.0, 1.0, 0.0]);
            assert!(
                matches!(op(&t, child), Op::Cube { .. }),
                "the mirror should wrap a copy of the shape"
            );
        }
        other => panic!("expected the y-mirror, got {other:?}"),
    }
}

#[test]
fn yflip_copy_mirrors_across_the_given_y_plane() {
    let t = tree_of("yflip_copy(y=5) cube(1);");
    let Op::Union { right, .. } = op(&t, t.root) else {
        panic!("expected a Union, got {:?}", op(&t, t.root));
    };
    match op(&t, right) {
        Op::Mirror { plane_origin, .. } => assert_eq!(plane_origin, [0.0, 5.0, 0.0]),
        other => panic!("expected the y-mirror, got {other:?}"),
    }
}

#[test]
fn yflip_copy_offsets_both_copies() {
    let t = tree_of("yflip_copy(offset=4) cube(1);");
    let Op::Union { left, right } = op(&t, t.root) else {
        panic!("expected a Union, got {:?}", op(&t, t.root));
    };
    match op(&t, left) {
        Op::Translate { offset, .. } => assert_eq!(offset, [0.0, 4.0, 0.0]),
        other => panic!("expected the offset original, got {other:?}"),
    }
    match op(&t, right) {
        Op::Mirror { child, .. } => match op(&t, child) {
            Op::Translate { offset, .. } => assert_eq!(offset, [0.0, 4.0, 0.0]),
            other => panic!("expected the offset mirror copy, got {other:?}"),
        },
        other => panic!("expected the y-mirror, got {other:?}"),
    }
}

#[test]
fn half_refuses_arguments_it_cannot_honour() {
    let d = diag("top_half(dir=[0,0,1]) cube(1);");
    assert!(d.message.contains("dir"), "{}", d.message);
    let d = diag("bottom_half(planar=true) cube(1);");
    assert!(d.message.contains("planar"), "{}", d.message);
    let d = diag("top_half(s=0) cube(1);");
    assert!(d.message.contains("positive"), "{}", d.message);
}

#[test]
fn grid_copies_refuses_forms_it_cannot_honour() {
    let d = diag("grid_copies(spacing=10, stagger=true) cube(1);");
    assert!(d.message.contains("stagger"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, inside=[[0,0],[1,0],[0,1]]) cube(1);");
    assert!(d.message.contains("inside"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=\"xz\") cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=[1,2,3]) cube(1);");
    assert!(d.message.contains("pair"), "{}", d.message);

    let d = diag("grid_copies(n=[2,2]) cube(1);");
    assert!(d.message.contains("spacing"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, n=[2.5,2]) cube(1);");
    assert!(d.message.contains("whole"), "{}", d.message);
}
