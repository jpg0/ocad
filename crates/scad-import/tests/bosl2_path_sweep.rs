use kernel_host::geometry::{Op, SweepCap};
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

fn sweep(src: &str) -> (Vec<[f64; 2]>, Vec<[f64; 3]>, bool, SweepCap) {
    match root_op(src) {
        Op::Sweep {
            profile,
            spine,
            closed,
            caps,
        } => (profile, spine, closed, caps),
        other => panic!("expected a Sweep, got {other:?}"),
    }
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn refused(src: &str, needle: &str) {
    let d = diag(src);
    assert_eq!(d.phase, Phase::Eval);
    assert!(
        d.message.contains(needle),
        "{src:?} was refused with {:?}, which does not mention {needle:?}",
        d.message
    );
}

const CORPUS: &str = "$fn=60; path_sweep(circle(r=5.5/2), arc(r=13.5, angle=[0,180]), caps=1);";

#[test]
fn the_corpus_call_lowers_to_a_sweep_op() {
    let (profile, spine, closed, caps) = sweep(CORPUS);
    assert_eq!(profile.len(), 60, "the profile is circle(r=2.75) at $fn=60");
    assert_eq!(
        spine.len(),
        30,
        "the spine is arc(r=13.5, angle=[0,180]) at $fn=60"
    );
    assert!(!closed);
    assert_eq!(caps, SweepCap::Rounded(1.0));
}

#[test]
fn the_corpus_profile_is_the_circle_path() {
    let (profile, _, _, _) = sweep(CORPUS);
    let step = std::f64::consts::TAU / 60.0;
    assert!((profile[0][0] - 2.75).abs() < 1e-12 && profile[0][1].abs() < 1e-12);
    assert!((profile[1][0] - 2.75 * step.cos()).abs() < 1e-12);
    assert!((profile[1][1] + 2.75 * step.sin()).abs() < 1e-12);
}

#[test]
fn the_corpus_spine_is_the_arc_path() {
    let (_, spine, _, _) = sweep(CORPUS);
    assert!((spine[0][0] - 13.5).abs() < 1e-12 && spine[0][1].abs() < 1e-12);
    assert!((spine[29][0] + 13.5).abs() < 1e-12 && spine[29][1].abs() < 1e-12);
    assert!(
        spine[15][1] > 13.4,
        "the arc passes over the top: {:?}",
        spine[15]
    );
}

#[test]
fn caps_default_to_a_flat_cap() {
    let (_, _, _, caps) = sweep("path_sweep(circle(r=1), [[0,0,0],[0,0,10]]);");
    assert_eq!(caps, SweepCap::Flat);
}

#[test]
fn caps_false_leaves_the_ends_open() {
    let (_, _, _, caps) = sweep("path_sweep(circle(r=1), [[0,0,0],[0,0,10]], caps=false);");
    assert_eq!(caps, SweepCap::None);
}

#[test]
fn a_numeric_caps_is_a_rounded_cap_of_that_height() {
    let (_, _, _, caps) = sweep("path_sweep(circle(r=1), [[0,0,0],[0,0,10]], caps=2.5);");
    assert_eq!(caps, SweepCap::Rounded(2.5));
}

#[test]
fn a_two_dimensional_spine_is_lifted_to_z_zero() {
    let (_, spine, _, _) = sweep("path_sweep(circle(r=1), [[0,0],[0,10]]);");
    assert_eq!(spine, vec![[0.0, 0.0, 0.0], [0.0, 10.0, 0.0]]);
}

#[test]
fn a_three_dimensional_spine_is_kept() {
    let (_, spine, _, _) = sweep("path_sweep(circle(r=1), [[0,0,0],[0,10,5]]);");
    assert_eq!(spine, vec![[0.0, 0.0, 0.0], [0.0, 10.0, 5.0]]);
}

#[test]
fn a_closed_spine_lowers_to_a_closed_sweep() {
    let (_, _, closed, caps) =
        sweep("path_sweep(circle(r=1), [[0,0],[10,0],[10,10],[0,10]], closed=true, caps=false);");
    assert!(closed);
    assert_eq!(caps, SweepCap::None);
}

#[test]
fn a_literal_path_profile_is_taken_as_it_stands() {
    let (profile, _, _, _) = sweep("path_sweep([[0,0],[4,0],[4,4],[0,4]], [[0,0,0],[0,0,10]]);");
    assert_eq!(
        profile,
        vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]
    );
}

#[test]
fn an_explicit_incremental_method_is_accepted() {
    let (_, _, _, caps) =
        sweep("path_sweep(circle(r=1), [[0,0,0],[0,0,10]], method=\"incremental\");");
    assert_eq!(caps, SweepCap::Flat);
}

#[test]
fn a_shape_profile_that_is_a_region_is_refused_by_name() {
    refused(
        "path_sweep([[[0,0],[5,0],[5,5],[0,5]]], [[0,0,0],[0,0,10]]);",
        "region",
    );
}

#[test]
fn a_profile_that_is_not_a_path_is_refused_by_name() {
    refused(
        "path_sweep(5, [[0,0,0],[0,0,10]]);",
        "`shape` must be a 2D path",
    );
}

#[test]
fn twist_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], twist=90);",
        "twist",
    );
}

#[test]
fn scale_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], scale=2);",
        "scale",
    );
}

#[test]
fn normal_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], normal=[0,1,0]);",
        "normal",
    );
}

#[test]
fn an_unknown_method_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], method=\"natural\");",
        "method",
    );
}

#[test]
fn anchor_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], anchor=\"start\");",
        "anchor",
    );
}

#[test]
fn spin_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], spin=90);",
        "spin",
    );
}

#[test]
fn orient_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], orient=[1,0,0]);",
        "orient",
    );
}

#[test]
fn a_caps_list_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], caps=[true,2]);",
        "caps",
    );
}

#[test]
fn a_negative_caps_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], caps=-3);",
        "caps",
    );
}

#[test]
fn capping_a_closed_spine_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0],[10,0],[10,10]], closed=true, caps=true);",
        "caps",
    );
}

#[test]
fn a_profile_with_too_few_points_is_refused_by_name() {
    refused("path_sweep([[0,0],[5,0]], [[0,0,0],[0,0,10]]);", "three");
}

#[test]
fn a_spine_with_too_few_points_is_refused_by_name() {
    refused("path_sweep(circle(r=1), [[0,0,0]]);", "two");
}

#[test]
fn an_unknown_argument_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], wibble=1);",
        "wibble",
    );
}

#[test]
fn texture_is_refused_by_name() {
    refused(
        "path_sweep(circle(r=1), [[0,0,0],[0,0,10]], texture=\"bricks\");",
        "texture",
    );
}

const V2_PATHS: &str = r#"
function s_offset(t, off) = off * (1 - cos(180 * t)) / 2;
curve_steps = 24;
smooth_len = 110;
offset_distance = 10;
overlap = 0.05;
mid_path = [
    for (i = [0:curve_steps])
        let(t = i / curve_steps, x = s_offset(t, offset_distance),
            z = (-smooth_len/2 - overlap) + t * (smooth_len + 2 * overlap))
        [x, 0, z]
];
bore_path = [
    [0, 0, -(smooth_len/2 + 22)],
    [0, 0, -smooth_len/2],
    for (i = [1:curve_steps-1])
        let(t = i / curve_steps, x = s_offset(t, offset_distance), z = -smooth_len/2 + t * smooth_len)
        [x, 0, z],
    [offset_distance, 0, smooth_len/2],
    [offset_distance, 0, (smooth_len/2 + 22)]
];
"#;

#[test]
fn the_corpus_shape_argument_is_bosl2s_circle_function_path() {
    let (profile, spine, closed, caps) = sweep(&format!(
        "$fn=64;\n{V2_PATHS}\npath_sweep(circle(d=62), mid_path, caps=true);"
    ));
    assert_eq!(
        profile.len(),
        64,
        "`circle(d=62)` in an argument is BOSL2's circle() function, which returns a 64-point path \
         at $fn=64, not the circle() module"
    );
    assert!((profile[0][0] - 31.0).abs() < 1e-12 && profile[0][1].abs() < 1e-12);
    assert_eq!(spine.len(), 25, "the S-curve path has 25 points");
    assert_eq!(spine[0], [0.0, 0.0, -55.05]);
    assert_eq!(spine[24], [10.0, 0.0, 55.05]);
    assert!(!closed);
    assert_eq!(caps, SweepCap::Flat);
}

#[test]
fn the_corpus_bore_call_lowers_to_a_sweep() {
    let (profile, spine, _, caps) = sweep(&format!(
        "$fn=64;\n{V2_PATHS}\npath_sweep(circle(d=55), bore_path, caps=true);"
    ));
    assert_eq!(profile.len(), 64);
    assert!((profile[0][0] - 27.5).abs() < 1e-12);
    assert_eq!(spine.len(), 27, "the bore path has 27 points");
    assert_eq!(spine[0], [0.0, 0.0, -77.0]);
    assert_eq!(spine[26], [10.0, 0.0, 77.0]);
    assert_eq!(caps, SweepCap::Flat);
}

#[test]
fn a_square_argument_is_refused_as_a_function_the_importer_lacks() {
    refused("path_sweep(square(10), [[0,0,0],[0,0,10]]);", "square");
}

#[test]
fn the_whole_corpus_model_lowers_with_both_cap_kinds() {
    let source = std::fs::read_to_string(
        std::path::Path::new(&std::env::var("HOME").expect("HOME"))
            .join("Documents/OpenSCAD/projects/zipper-pull-loop/zipper_pull_loop.v1.scad"),
    );
    let Ok(source) = source else {
        return;
    };
    let t = tree::to_tree(&shape(&source));
    let mut rounded = 0;
    let mut flat = 0;
    for op in t.nodes.values() {
        if let Op::Sweep { caps, .. } = op {
            match caps {
                SweepCap::Rounded(1.0) => rounded += 1,
                SweepCap::Flat => flat += 1,
                other => panic!("unexpected cap {other:?}"),
            }
        }
    }
    assert_eq!(rounded, 1, "the `caps=1` call");
    assert_eq!(flat, 1, "the two default calls share one interned op");
}
