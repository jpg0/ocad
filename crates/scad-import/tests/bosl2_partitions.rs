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

fn hex(spacing: f64) -> f64 {
    spacing * (3.0f64).sqrt() / 2.0
}

fn close(got: &[[f64; 3]], want: &[[f64; 3]]) {
    assert_eq!(got.len(), want.len(), "got {got:?}, want {want:?}");
    for (i, (a, b)) in got.iter().zip(want).enumerate() {
        for (axis, (x, y)) in a.iter().zip(b).enumerate() {
            assert!(
                (x - y).abs() < 1e-9,
                "copy {i} axis {axis}: got {got:?}, want {want:?}"
            );
        }
    }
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
fn grid_copies_stagger_offsets_every_other_row() {
    let t = tree_of("grid_copies(spacing=10, n=[3,2], stagger=true) cube(1);");
    let y = hex(10.0) / 2.0;
    close(
        &copy_offsets(&t),
        &[[-5.0, -y, 0.0], [5.0, -y, 0.0], [0.0, y, 0.0]],
    );
}

#[test]
fn grid_copies_stagger_alt_shifts_the_other_rows() {
    let t = tree_of("grid_copies(spacing=10, n=[3,2], stagger=\"alt\") cube(1);");
    let y = hex(10.0) / 2.0;
    close(
        &copy_offsets(&t),
        &[[0.0, -y, 0.0], [-5.0, y, 0.0], [5.0, y, 0.0]],
    );
}

#[test]
fn grid_copies_stagger_uses_the_hexagonal_row_spacing() {
    let t = tree_of("grid_copies(spacing=10, n=[4,3], stagger=true) cube(1);");
    let y = hex(10.0);
    close(
        &copy_offsets(&t),
        &[
            [-7.5, -y, 0.0],
            [2.5, -y, 0.0],
            [-2.5, 0.0, 0.0],
            [7.5, 0.0, 0.0],
            [-7.5, y, 0.0],
            [2.5, y, 0.0],
        ],
    );
}

#[test]
fn grid_copies_stagger_keeps_a_spacing_pair_as_given() {
    let t = tree_of("grid_copies(spacing=[10,15], n=[4,3], stagger=true) cube(1);");
    close(
        &copy_offsets(&t),
        &[
            [-15.0, -15.0, 0.0],
            [5.0, -15.0, 0.0],
            [-5.0, 0.0, 0.0],
            [15.0, 0.0, 0.0],
            [-15.0, 15.0, 0.0],
            [5.0, 15.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_stagger_derives_the_count_from_size_and_spacing() {
    let t = tree_of("grid_copies(spacing=10, size=[40,30], stagger=true) cube(1);");
    let a = hex(10.0);
    let off = a * 3.0 / 2.0;
    close(
        &copy_offsets(&t),
        &[
            [-20.0, -off, 0.0],
            [-10.0, -off, 0.0],
            [0.0, -off, 0.0],
            [10.0, -off, 0.0],
            [20.0, -off, 0.0],
            [-15.0, a - off, 0.0],
            [-5.0, a - off, 0.0],
            [5.0, a - off, 0.0],
            [15.0, a - off, 0.0],
            [-20.0, 2.0 * a - off, 0.0],
            [-10.0, 2.0 * a - off, 0.0],
            [0.0, 2.0 * a - off, 0.0],
            [10.0, 2.0 * a - off, 0.0],
            [20.0, 2.0 * a - off, 0.0],
            [-15.0, 3.0 * a - off, 0.0],
            [-5.0, 3.0 * a - off, 0.0],
            [5.0, 3.0 * a - off, 0.0],
            [15.0, 3.0 * a - off, 0.0],
        ],
    );
}

#[test]
fn grid_copies_stagger_derives_the_spacing_from_size_and_count() {
    let t = tree_of("grid_copies(size=[40,30], n=3, stagger=true) cube(1);");
    close(
        &copy_offsets(&t),
        &[
            [-20.0, -15.0, 0.0],
            [20.0, -15.0, 0.0],
            [0.0, 0.0, 0.0],
            [-20.0, 15.0, 0.0],
            [20.0, 15.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_stagger_derives_the_spacing_from_size_alone() {
    let t = tree_of("grid_copies(size=[40,30], stagger=true) cube(1);");
    close(
        &copy_offsets(&t),
        &[
            [-20.0, -15.0, 0.0],
            [20.0, -15.0, 0.0],
            [0.0, 0.0, 0.0],
            [-20.0, 15.0, 0.0],
            [20.0, 15.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_stagger_maps_the_grid_onto_the_chosen_axes() {
    let y = hex(10.0) / 2.0;
    let t = tree_of("grid_copies(spacing=10, n=[3,2], stagger=true, axes=\"xz\") cube(1);");
    close(
        &copy_offsets(&t),
        &[[-5.0, 0.0, -y], [5.0, 0.0, -y], [0.0, 0.0, y]],
    );
    let t = tree_of("grid_copies(spacing=10, n=[3,2], stagger=true, axes=\"zx\") cube(1);");
    close(
        &copy_offsets(&t),
        &[[-y, 0.0, -5.0], [-y, 0.0, 5.0], [y, 0.0, 0.0]],
    );
    let t = tree_of("grid_copies(spacing=10, n=[3,2], stagger=true, axes=\"yz\") cube(1);");
    close(
        &copy_offsets(&t),
        &[[0.0, -5.0, -y], [0.0, 5.0, -y], [0.0, 0.0, y]],
    );
}

#[test]
fn grid_copies_stagger_keeps_the_default_count() {
    let t = tree_of("grid_copies(spacing=10, stagger=true) cube(1);");
    let y = hex(10.0) / 2.0;
    close(&copy_offsets(&t), &[[-2.5, -y, 0.0], [2.5, y, 0.0]]);
}

#[test]
fn grid_copies_inside_keeps_only_the_copies_the_polygon_covers() {
    let t = tree_of(
        "grid_copies(spacing=10, n=[3,3], inside=[[-10,-10],[10,-10],[10,10],[-10,10]]) cube(1);",
    );
    close(
        &copy_offsets(&t),
        &[
            [-10.0, -10.0, 0.0],
            [0.0, -10.0, 0.0],
            [10.0, -10.0, 0.0],
            [-10.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_inside_derives_the_size_from_the_polygon_bounds() {
    let t =
        tree_of("grid_copies(spacing=10, inside=[[-10,-10],[10,-10],[10,10],[-10,10]]) cube(1);");
    close(
        &copy_offsets(&t),
        &[
            [-10.0, -10.0, 0.0],
            [0.0, -10.0, 0.0],
            [10.0, -10.0, 0.0],
            [-10.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_inside_a_region_unions_the_polygons() {
    let t = tree_of(
        "grid_copies(spacing=10, n=[3,3], inside=[[[-10,-10],[10,-10],[10,10],[-10,10]]]) cube(1);",
    );
    close(
        &copy_offsets(&t),
        &[
            [-10.0, -10.0, 0.0],
            [0.0, -10.0, 0.0],
            [10.0, -10.0, 0.0],
            [-10.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [-10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
            [10.0, 10.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_inside_honours_the_nonzero_winding_rule() {
    let poly = "[[0,0],[10,0],[10,10],[0,10],[0,0],[10,0],[10,10],[0,10],[0,0]]";
    let t = tree_of(&format!(
        "grid_copies(spacing=5, n=[3,3], inside={poly}) cube(1);"
    ));
    close(
        &copy_offsets(&t),
        &[[0.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 5.0, 0.0]],
    );
    let t = tree_of(&format!(
        "grid_copies(spacing=5, n=[3,3], inside={poly}, nonzero=true) cube(1);"
    ));
    close(
        &copy_offsets(&t),
        &[
            [0.0, 0.0, 0.0],
            [5.0, 0.0, 0.0],
            [0.0, 5.0, 0.0],
            [5.0, 5.0, 0.0],
        ],
    );
}

#[test]
fn grid_copies_inside_a_self_crossing_polygon() {
    let poly = "[[-25,-25],[25,25],[-25,25],[25,-25]]";
    let t = tree_of(&format!(
        "grid_copies(spacing=5, stagger=true, inside={poly}) cube(1);"
    ));
    let got = copy_offsets(&t);
    let edge = 27.5 * (3.0f64).sqrt() / 2.0;
    assert_eq!(got.len(), 62);
    assert!(
        (got[0][0] + 20.0).abs() < 1e-9 && (got[0][1] + edge).abs() < 1e-9,
        "{:?}",
        got[0]
    );
    assert!(
        (got[61][0] - 22.5).abs() < 1e-9 && (got[61][1] - edge).abs() < 1e-9,
        "{:?}",
        got[61]
    );
}

#[test]
fn grid_copies_inside_keeps_the_copies_a_staggered_grid_lands_on_the_axes() {
    let t = tree_of(
        "grid_copies(spacing=10, stagger=true, n=[5,4], axes=\"xz\", \
inside=[[-10,-10],[10,-10],[10,10],[-10,10]]) cube(1);",
    );
    let y = hex(10.0) / 2.0;
    close(
        &copy_offsets(&t),
        &[
            [-5.0, 0.0, -y],
            [5.0, 0.0, -y],
            [-10.0, 0.0, y],
            [0.0, 0.0, y],
            [10.0, 0.0, y],
        ],
    );
}

#[test]
fn grid_copies_refuses_forms_it_cannot_honour() {
    let d = diag("grid_copies(spacing=10, stagger=2) cube(1);");
    assert!(d.message.contains("stagger"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, stagger=\"alternate\") cube(1);");
    assert!(d.message.contains("stagger"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=\"xx\") cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=\"ab\") cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=\"x\") cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=\"xyz\") cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, axes=2) cube(1);");
    assert!(d.message.contains("axes"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, inside=[[0,0],[1,0]]) cube(1);");
    assert!(d.message.contains("more than 2"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, inside=[[0,0,0],[1,0,0],[0,1,0]]) cube(1);");
    assert!(d.message.contains("inside"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, inside=5) cube(1);");
    assert!(d.message.contains("inside"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, nonzero=true) cube(1);");
    assert!(d.message.contains("nonzero"), "{}", d.message);

    let d = diag(
        "grid_copies(spacing=10, inside=[[[-10,-10],[10,-10],[10,10],[-10,10]]], nonzero=true) cube(1);",
    );
    assert!(d.message.contains("nonzero"), "{}", d.message);

    let d = diag("grid_copies(spacing=[1,2,3]) cube(1);");
    assert!(d.message.contains("pair"), "{}", d.message);

    let d = diag("grid_copies(n=[2,2]) cube(1);");
    assert!(d.message.contains("spacing"), "{}", d.message);

    let d = diag("grid_copies(spacing=10, n=[2.5,2]) cube(1);");
    assert!(d.message.contains("whole"), "{}", d.message);
}
