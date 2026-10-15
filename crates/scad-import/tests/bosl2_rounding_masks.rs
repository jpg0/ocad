use kernel_host::geometry::{Op, Tree};
use scad_import::{import, tree, Diag, Phase};

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn message(src: &str) -> String {
    let d = diag(src);
    assert_eq!(d.phase, Phase::Eval, "{src}");
    d.message
}

fn scene(src: &str) -> Tree {
    let imported = import(src, ".").unwrap_or_else(|e| panic!("import {src:?} failed: {e}"));
    tree::to_tree(&imported.shape)
}

fn root(t: &Tree) -> &Op {
    t.nodes.get(&t.root).expect("a root op")
}

fn count(t: &Tree, matches: impl Fn(&Op) -> bool) -> usize {
    t.nodes.values().filter(|op| matches(op)).count()
}

fn children(op: &Op) -> Vec<u64> {
    match op {
        Op::Union { left, right }
        | Op::Difference { left, right }
        | Op::Intersection { left, right } => vec![*left, *right],
        Op::Translate { child, .. }
        | Op::Rotate { child, .. }
        | Op::Mirror { child, .. }
        | Op::Scale { child, .. }
        | Op::LinearExtrude { child, .. }
        | Op::RotateExtrude { child, .. }
        | Op::EdgeBlend { child, .. } => vec![*child],
        _ => Vec::new(),
    }
}

fn reaches(t: &Tree, id: u64, matches: &impl Fn(&Op) -> bool) -> bool {
    let op = t.nodes.get(&id).expect("a node");
    matches(op) || children(op).into_iter().any(|c| reaches(t, c, matches))
}

fn is_unit_cube(op: &Op) -> bool {
    matches!(op, Op::Cube { size } if *size == [1.0, 1.0, 1.0])
}

fn is_difference(t: &Tree) -> bool {
    matches!(root(t), Op::Difference { .. })
}

const BOSL2: &str = "include <BOSL2/std.scad>\n";

#[test]
fn a_tag_free_diff_is_the_union_of_its_children() {
    let t = scene(&format!("{BOSL2}diff() {{ cuboid(10); cuboid(5); }}"));
    assert!(matches!(root(&t), Op::Union { .. }), "{:?}", root(&t));
}

#[test]
fn diff_subtracts_the_children_tagged_remove() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"remove\") position(TOP) cuboid(4); }}"
    ));
    assert!(is_difference(&t), "{:?}", root(&t));
}

#[test]
fn diff_unions_the_children_tagged_keep_after_subtracting() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"remove\") cuboid(4); tag(\"keep\") cuboid(2); }}"
    ));
    assert!(
        matches!(root(&t), Op::Union { .. }),
        "the kept child is added back outside the difference: {:?}",
        root(&t)
    );
}

#[test]
fn diff_takes_its_own_tag_names() {
    let t = scene(&format!(
        "{BOSL2}diff(\"cut\") cuboid(10) {{ tag(\"cut\") cuboid(4); tag(\"remove\") cuboid(2); }}"
    ));
    assert!(is_difference(&t), "{:?}", root(&t));
    let default = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"cut\") cuboid(4); }}"
    ));
    assert!(
        !is_difference(&default),
        "a tag diff() was not told to remove subtracts nothing"
    );
}

#[test]
fn a_tag_applies_to_everything_inside_it() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"remove\") {{ cuboid(4); position(TOP) cuboid(3); }} }}"
    ));
    assert!(is_difference(&t));
}

#[test]
fn tag_this_leaves_the_tag_off_the_attached_children() {
    let inherited = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"remove\") cuboid(4) {{ position(TOP) cuboid(1); }} }}"
    ));
    let this_only = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag_this(\"remove\") cuboid(4) {{ position(TOP) cuboid(1); }} }}"
    ));
    let kept = |t: &Tree| match root(t) {
        Op::Difference { left, .. } => reaches(t, *left, &is_unit_cube),
        other => panic!("expected a Difference, got {other:?}"),
    };
    assert!(!kept(&inherited), "the tag reaches the attached child");
    assert!(kept(&this_only), "tag_this() stops at the shape it tags");
}

#[test]
fn default_tag_does_not_override_a_tag_already_set() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ tag(\"keep\") default_tag(\"remove\") cuboid(4); }}"
    ));
    assert!(!is_difference(&t), "{:?}", root(&t));
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(10) {{ default_tag(\"remove\") cuboid(4); }}"
    ));
    assert!(is_difference(&t));
}

#[test]
fn hide_and_show_only_filter_by_tag() {
    let hidden = import(
        &format!("{BOSL2}hide(\"a\") {{ tag(\"a\") cuboid(4); cuboid(2); }}"),
        ".",
    )
    .unwrap();
    assert!(matches!(hidden.shape, scad_import::Shape::Translate(..)));
    let shown = import(
        &format!("{BOSL2}show_only(\"a\") {{ tag(\"a\") cuboid(4); cuboid(2); }}"),
        ".",
    )
    .unwrap();
    assert!(matches!(shown.shape, scad_import::Shape::Translate(..)));
}

#[test]
fn a_tag_with_a_space_is_refused() {
    let text = message(&format!("{BOSL2}tag(\"a b\") cuboid(2);"));
    assert!(text.contains("space"), "{text}");
}

#[test]
fn edge_mask_with_diff_cuts_a_rounding_into_the_edge() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=4); }}"
    ));
    assert!(is_difference(&t), "{:?}", root(&t));
    assert_eq!(count(&t, |op| matches!(op, Op::LinearExtrude { .. })), 1);
    assert_eq!(count(&t, |op| matches!(op, Op::Circle { .. })), 1);
}

#[test]
fn edge_mask_without_diff_leaves_the_mask_in_the_model() {
    let t = scene(&format!(
        "{BOSL2}cuboid(20) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=4); }}"
    ));
    assert!(!is_difference(&t));
    assert!(count(&t, |op| matches!(op, Op::Union { .. })) >= 1);
}

#[test]
fn edge_mask_places_one_mask_per_selected_edge() {
    let one = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) chamfer_edge_mask(chamfer=2); }}"
    ));
    let four = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(\"Z\") chamfer_edge_mask(chamfer=2); }}"
    ));
    let placements = |t: &Tree| {
        count(t, |op| match op {
            Op::Translate { child, .. } => matches!(
                t.nodes.get(child),
                Some(Op::Rotate { .. } | Op::LinearExtrude { .. })
            ),
            _ => false,
        })
    };
    assert_eq!(placements(&one), 1);
    assert_eq!(placements(&four), 4);
}

#[test]
fn edge_mask_except_drops_the_named_edges() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(\"Z\", except=BACK) chamfer_edge_mask(chamfer=2); }}"
    ));
    let placements = count(&t, |op| match op {
        Op::Translate { child, .. } => matches!(
            t.nodes.get(child),
            Some(Op::Rotate { .. } | Op::LinearExtrude { .. })
        ),
        _ => false,
    });
    assert_eq!(placements, 2);
}

#[test]
fn the_mask_takes_the_length_of_the_edge_it_sits_on() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid([10, 20, 30]) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=2); }}"
    ));
    let height = t.nodes.values().find_map(|op| match op {
        Op::LinearExtrude { height, .. } => Some(*height),
        _ => None,
    });
    assert_eq!(height, Some(20.0));
}

#[test]
fn end_rounding_adds_a_revolved_flare_at_each_end() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=6, rounding=2); }}"
    ));
    let revolves = |t: &Tree| {
        count(
            t,
            |op| matches!(op, Op::RotateExtrude { angle, .. } if *angle == 90.0),
        )
    };
    let mirrors = |t: &Tree| count(t, |op| matches!(op, Op::Mirror { .. }));
    assert_eq!((revolves(&t), mirrors(&t)), (1, 1));
    let bottom = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=6, rounding1=2); }}"
    ));
    assert_eq!((revolves(&bottom), mirrors(&bottom)), (1, 1));
    let top = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) rounding_edge_mask(r=6, rounding2=2); }}"
    ));
    assert_eq!((revolves(&top), mirrors(&top)), (1, 0));
}

#[test]
fn the_chamfer_mask_is_a_diamond_prism() {
    let t = scene(&format!(
        "{BOSL2}diff() cuboid(20) {{ edge_mask(TOP+RIGHT) chamfer_edge_mask(chamfer=3); }}"
    ));
    let diamond = t.nodes.values().find_map(|op| match op {
        Op::Polygon { points } => Some(points.clone()),
        _ => None,
    });
    assert_eq!(
        diamond,
        Some(vec![[3.0, 0.0], [0.0, 3.0], [-3.0, 0.0], [0.0, -3.0]])
    );
}

#[test]
fn edge_mask_needs_a_prismoid_parent() {
    let text = message(&format!(
        "{BOSL2}cyl(h=10, r=5) {{ edge_mask(TOP) rounding_edge_mask(l=10, r=1); }}"
    ));
    assert!(text.contains("`edge_mask()`"), "{text}");
    assert!(text.contains("prismoid"), "{text}");
}

#[test]
fn edge_mask_without_a_parent_is_refused() {
    let text = message(&format!(
        "{BOSL2}edge_mask(TOP) rounding_edge_mask(l=10, r=1);"
    ));
    assert!(text.contains("`edge_mask()`"), "{text}");
    assert!(text.contains("parent"), "{text}");
}

#[test]
fn a_mask_with_no_length_is_refused() {
    let text = message(&format!("{BOSL2}rounding_edge_mask(r=2);"));
    assert!(text.contains("rounding_edge_mask"), "{text}");
    assert!(text.contains("length"), "{text}");
}

#[test]
fn forms_the_importer_does_not_build_are_refused_by_name() {
    for src in [
        "rounding_edge_mask(l=10, r1=1, r2=3);",
        "rounding_edge_mask(l=10, r=2, ang=45);",
        "rounding_edge_mask(l=10, r=2, spin=30);",
        "rounding_edge_mask(l=10, r=2, rounding=1, chamfer=1);",
        "rounding_edge_mask(l=10);",
        "chamfer_edge_mask(l=10, chamfer=2, orient=RIGHT);",
    ] {
        let text = message(&format!("{BOSL2}{src}"));
        assert!(text.contains("_edge_mask()"), "{src} -> {text}");
    }
}

#[test]
fn a_standalone_mask_renders_without_a_parent() {
    let t = scene(&format!("{BOSL2}rounding_edge_mask(l=10, r=2);"));
    assert_eq!(count(&t, |op| matches!(op, Op::LinearExtrude { .. })), 1);
}
