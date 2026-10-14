use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase};

type Mesh = (Vec<[f64; 3]>, Vec<Vec<u32>>);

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

fn polyhedra(src: &str) -> Vec<Mesh> {
    let t = tree::to_tree(&shape(src));
    let mut found: Vec<Mesh> = Vec::new();
    for op in t.nodes.values() {
        if let Op::Polyhedron { points, faces } = op {
            let entry = (points.clone(), faces.clone());
            if !found.contains(&entry) {
                found.push(entry);
            }
        }
    }
    found
}

fn mesh(src: &str) -> Mesh {
    let mut found = polyhedra(src);
    assert_eq!(
        found.len(),
        1,
        "{src:?} lowered to {} distinct polyhedra, not one",
        found.len()
    );
    found.pop().unwrap()
}

fn volume(points: &[[f64; 3]], faces: &[Vec<u32>]) -> f64 {
    let mut total = 0.0;
    for face in faces {
        for i in 1..face.len() - 1 {
            let a = points[face[0] as usize];
            let b = points[face[i] as usize];
            let c = points[face[i + 1] as usize];
            total += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
    }
    total.abs()
}

fn bounds(points: &[[f64; 3]]) -> ([f64; 3], [f64; 3]) {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for point in points {
        for axis in 0..3 {
            low[axis] = low[axis].min(point[axis]);
            high[axis] = high[axis].max(point[axis]);
        }
    }
    (low, high)
}

fn close(a: f64, b: f64, tolerance: f64) {
    assert!(
        (a - b).abs() <= tolerance,
        "{a} and {b} differ by {}, more than {tolerance}",
        (a - b).abs()
    );
}

fn matches_openscad(src: &str, openscad: f64) {
    let (points, faces) = mesh(src);
    let got = volume(&points, &faces);
    assert!(
        (got - openscad).abs() <= openscad * 1e-6,
        "{src:?} encloses {got}, and OpenSCAD 2026.03.01 encloses {openscad}"
    );
}

fn root_shift(src: &str) -> [f64; 3] {
    match root_op(src) {
        Op::Translate { offset, .. } => offset,
        _ => [0.0; 3],
    }
}

fn placed_bounds(src: &str) -> ([f64; 3], [f64; 3]) {
    let (points, _) = mesh(src);
    let (low, high) = bounds(&points);
    let shift = root_shift(src);
    (
        [low[0] + shift[0], low[1] + shift[1], low[2] + shift[2]],
        [high[0] + shift[0], high[1] + shift[1], high[2] + shift[2]],
    )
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

const PRELUDE: &str = "include <BOSL2/std.scad>\ninclude <BOSL2/threading.scad>\n$fn=64;\n";

fn thread(call: &str) -> String {
    format!("{PRELUDE}{call}\n")
}

const TUBE_CALL: &str = "trapezoidal_threaded_rod(d=64, l=20, pitch=5, thread_angle=30, \
end_len1=3, bevel1=false, bevel2=false);";

#[test]
fn the_corpus_tube_call_lowers_to_the_thread_polyhedron() {
    let (points, faces) = mesh(&thread(TUBE_CALL));
    assert_eq!(points.len(), 1950, "65 columns of 30 vertices");
    assert_eq!(faces.len(), 2304, "the triangles OpenSCAD renders");
    let (low, high) = bounds(&points);
    close(low[0], -32.0, 1e-9);
    close(high[0], 32.0, 1e-9);
    close(low[1], -32.0, 1e-9);
    close(high[1], 32.0, 1e-9);
    close(low[2], -10.0, 1e-9);
    close(high[2], 10.0, 1e-9);
}

#[test]
fn the_corpus_tube_thread_encloses_the_volume_openscad_does() {
    matches_openscad(&thread(TUBE_CALL), 57873.112040);
}

#[test]
fn the_corpus_tube_call_uses_the_same_mesh_at_the_v2_diameter() {
    let call = "trapezoidal_threaded_rod(d=62, l=20, pitch=5, thread_angle=30, end_len1=3, \
bevel1=false, bevel2=false);";
    let (points, faces) = mesh(&thread(call));
    assert_eq!(points.len(), 1950);
    assert_eq!(faces.len(), 2304);
    let (low, high) = bounds(&points);
    close(low[0], -31.0, 1e-9);
    close(high[0], 31.0, 1e-9);
    matches_openscad(&thread(call), 54127.639307);
}

const COLLAR_CALL: &str = "trapezoidal_threaded_rod(d=64, l=23, pitch=5, thread_angle=30, \
internal=true, bevel1=true, bevel2=true, anchor=BOTTOM);";

#[test]
fn the_corpus_collar_call_lowers_to_the_internal_thread_polyhedron() {
    let source = format!("{PRELUDE}$slop=0.25;\n{COLLAR_CALL}\n");
    let (points, faces) = mesh(&source);
    assert_eq!(
        points.len(),
        2080,
        "65 columns of 32 vertices, with a bevel at each end"
    );
    assert_eq!(faces.len(), 1774, "the triangles OpenSCAD renders");
    let (low, high) = placed_bounds(&source);
    close(low[2], 0.0, 1e-9);
    close(high[2], 23.0, 1e-9);
    close(high[0], 37.8719252203859, 1e-9);
}

#[test]
fn the_corpus_collar_thread_encloses_the_volume_openscad_does() {
    let source = format!("{PRELUDE}$slop=0.25;\n{COLLAR_CALL}\n");
    matches_openscad(&source, 80293.302786);
}

#[test]
fn the_corpus_v2_collar_thread_encloses_the_volume_openscad_does() {
    let source = format!(
        "{PRELUDE}$slop=0.25;\ntrapezoidal_threaded_rod(d=62, l=23, pitch=5, thread_angle=30, \
internal=true, bevel1=true, bevel2=true, anchor=BOTTOM);\n"
    );
    let (_, faces) = mesh(&source);
    assert_eq!(faces.len(), 1810, "the triangles OpenSCAD renders");
    matches_openscad(&source, 75107.445632);
}

#[test]
fn the_slop_special_variable_widens_the_internal_thread() {
    let with = format!("{PRELUDE}$slop=0.25;\n{COLLAR_CALL}\n");
    let without = thread(COLLAR_CALL);
    let (_, tight_high) = placed_bounds(&without);
    let (_, loose_high) = placed_bounds(&with);
    close(tight_high[0], 37.3719252203859, 1e-9);
    close(loose_high[0], 37.8719252203859, 1e-9);
    close(loose_high[0] - tight_high[0], 0.5, 1e-9);
    matches_openscad(&without, 77909.926550);
}

#[test]
fn the_slop_special_variable_reaches_the_call_from_an_enclosing_module() {
    let source = format!("{PRELUDE}module collar() {{ $slop = 0.25; {COLLAR_CALL} }}\ncollar();\n");
    let (_, high) = placed_bounds(&source);
    close(high[0], 37.8719252203859, 1e-9);
}

#[test]
fn the_corpus_tube_call_takes_a_flank_angle_of_half_the_thread_angle() {
    let by_angle = thread(TUBE_CALL);
    let by_flank = thread(
        "trapezoidal_threaded_rod(d=64, l=20, pitch=5, flank_angle=15, end_len1=3, \
bevel1=false, bevel2=false);",
    );
    assert_eq!(mesh(&by_angle), mesh(&by_flank));
}

#[test]
fn a_tapered_thread_skews_the_profile_into_a_cone() {
    let call = "trapezoidal_threaded_rod(d1=62, d2=64, l=20, pitch=5, thread_angle=30, \
end_len1=3, end_len2=3, bevel1=false, bevel2=false);";
    let (points, faces) = mesh(&thread(call));
    assert_eq!(faces.len(), 2304);
    let (low, high) = bounds(&points);
    close(low[0], -31.670753, 1e-6);
    close(high[0], 31.795753, 1e-6);
    matches_openscad(&thread(call), 55288.026476);
}

#[test]
fn a_left_handed_rod_is_the_mirror_of_the_right_handed_one() {
    let right = thread(TUBE_CALL);
    let left = thread(
        "trapezoidal_threaded_rod(d=64, l=20, pitch=5, thread_angle=30, end_len1=3, \
bevel1=false, bevel2=false, left_handed=true);",
    );
    let (right_points, right_faces) = mesh(&right);
    let (left_points, left_faces) = mesh(&left);
    assert_eq!(right_faces.len(), left_faces.len());
    assert_ne!(right_points, left_points);
    let mirrored: Vec<[f64; 3]> = right_points.iter().map(|p| [p[0], -p[1], p[2]]).collect();
    for point in &left_points {
        assert!(
            mirrored.iter().any(|other| {
                (other[0] - point[0]).abs() < 1e-9
                    && (other[1] - point[1]).abs() < 1e-9
                    && (other[2] - point[2]).abs() < 1e-9
            }),
            "the left-handed rod has the point {point:?}, which is not the mirror of any point of \
             the right-handed rod"
        );
    }
    matches_openscad(&left, 57873.112040);
}

#[test]
fn the_v_threaded_rod_encloses_the_volume_openscad_does() {
    let call = thread("threaded_rod(d=10, l=20, pitch=1.5);");
    let (points, faces) = mesh(&call);
    assert_eq!(faces.len(), 7084, "the triangles OpenSCAD renders");
    let (low, high) = bounds(&points);
    close(low[0], -5.0, 1e-9);
    close(high[0], 5.0, 1e-9);
    close(low[2], -10.0, 1e-9);
    close(high[2], 10.0, 1e-9);
    matches_openscad(&call, 1289.112569);
}

#[test]
fn the_v_threaded_rod_accepts_the_root_pitch_crest_three_vector() {
    let call = thread("threaded_rod(d=[8.2, 9.0, 10], l=20, pitch=1.5);");
    let (points, faces) = mesh(&call);
    assert_eq!(faces.len(), 7082, "the triangles OpenSCAD renders");
    let (low, high) = bounds(&points);
    close(low[0], -5.0, 1e-9);
    close(high[0], 5.0, 1e-9);
    matches_openscad(&call, 1271.263999);
}

#[test]
fn a_three_vector_that_crosses_its_own_profile_is_refused_by_name() {
    refused(
        &thread("threaded_rod(d=[7.2, 8.5, 10], l=20, pitch=1.5);"),
        "crest",
    );
}

#[test]
fn a_rod_with_children_unions_them_under_the_anchor() {
    let source = thread(
        "trapezoidal_threaded_rod(d=64, l=20, pitch=5, thread_angle=30, end_len1=3, \
bevel1=false, bevel2=false, anchor=BOTTOM) cube([1,1,1]);",
    );
    let t = tree::to_tree(&shape(&source));
    let root = t.nodes.get(&t.root).cloned().expect("a root op");
    let Op::Translate { child, offset } = root else {
        panic!("a rod anchored at BOTTOM should carry a translate, got {root:?}");
    };
    close(offset[2], 10.0, 1e-9);
    let inner = t.nodes.get(&child).cloned().expect("the translated op");
    let Op::Union { .. } = inner else {
        panic!("a threaded rod with children should union them, got {inner:?}");
    };
}

#[test]
fn the_corpus_models_lower_their_threads() {
    let dir = std::path::Path::new(&std::env::var("HOME").expect("HOME"))
        .join("Documents/OpenSCAD/projects/bulkhead-connector");
    let Ok(collar) = std::fs::read_to_string(dir.join("bulkhead-connector.scad")) else {
        return;
    };
    let ops = polyhedra(&collar);
    assert!(
        ops.iter().any(|(_, faces)| faces.len() == 1774),
        "bulkhead-connector.scad should lower its collar thread to 1774 triangles, got {:?}",
        ops.iter().map(|(_, f)| f.len()).collect::<Vec<_>>()
    );
    let Ok(tube) = std::fs::read_to_string(dir.join("bulkhead-connector-v2.scad")) else {
        return;
    };
    let ops = polyhedra(&tube);
    let counts: Vec<usize> = ops.iter().map(|(_, f)| f.len()).collect();
    assert!(
        counts.contains(&2304) && counts.contains(&1810),
        "bulkhead-connector-v2.scad should lower its tube and collar threads, got {counts:?}"
    );
}

#[test]
fn thread_helix_is_refused_by_name() {
    refused(
        &thread("thread_helix(d=10, pitch=2, thread_depth=1, turns=5);"),
        "spiral_sweep",
    );
}

#[test]
fn a_multi_start_thread_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, starts=2);"),
        "`starts` must be 1",
    );
}

#[test]
fn a_blunt_start_off_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, blunt_start=false);"),
        "`blunt_start=false`",
    );
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, blunt_start1=false);"),
        "`blunt_start1=false`",
    );
}

#[test]
fn a_teardrop_thread_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, teardrop=true);"),
        "teardrop",
    );
}

#[test]
fn an_unbuilt_lead_in_shape_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, lead_in_shape=\"cut\");"),
        "`lead_in_shape` must be \"default\"",
    );
}

#[test]
fn the_default_lead_in_shape_is_accepted() {
    let (_, faces) = mesh(&thread(
        "trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, lead_in_shape=\"sqrt\");",
    ));
    assert!(!faces.is_empty());
}

#[test]
fn spin_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, spin=90);"),
        "`spin` must be 0",
    );
}

#[test]
fn orient_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, orient=[1,0,0]);"),
        "`orient` must be UP",
    );
}

#[test]
fn an_off_axis_anchor_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, anchor=[1,0,0]);"),
        "`anchor` must be TOP, BOTTOM or CENTER",
    );
}

#[test]
fn an_unknown_argument_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, wibble=1);"),
        "wibble",
    );
}

#[test]
fn a_positional_argument_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(8, 20, 1.5);"),
        "by name, not positionally",
    );
}

#[test]
fn an_argument_of_the_other_thread_module_is_refused_by_name() {
    refused(
        &thread("threaded_rod(d=8, l=20, pitch=1.5, thread_angle=30);"),
        "`thread_angle` is not an argument of threaded_rod()",
    );
}

#[test]
fn a_thread_angle_and_a_flank_angle_together_are_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, thread_angle=30, flank_angle=15);"),
        "`thread_angle` is twice `flank_angle`",
    );
}

#[test]
fn an_out_of_range_thread_angle_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, thread_angle=200);"),
        "under 180 degrees",
    );
}

#[test]
fn a_thread_angle_past_ninety_without_a_depth_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, thread_angle=100);"),
        "`thread_depth`",
    );
}

#[test]
fn an_impossible_trapezoid_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=2, thread_angle=60, thread_depth=5);"),
        "Specified thread geometry is impossible",
    );
}

#[test]
fn an_overlapping_lead_in_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, end_len1=100, end_len2=100);"),
        "lead in length are too long",
    );
}

#[test]
fn a_missing_diameter_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(l=20, pitch=1.5);"),
        "needs `d`",
    );
}

#[test]
fn a_diameter_given_twice_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, d1=8, l=20, pitch=1.5);"),
        "not both",
    );
}

#[test]
fn a_length_given_twice_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, h=20, pitch=1.5);"),
        "length once",
    );
}

#[test]
fn a_missing_length_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, pitch=1.5);"),
        "length",
    );
}

#[test]
fn a_non_positive_pitch_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=0);"),
        "`pitch` must be a positive number",
    );
}

#[test]
fn a_bevel_that_is_not_a_height_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, bevel1=[1,2]);"),
        "a bevel must be a height",
    );
}

#[test]
fn a_thread_depth_that_is_not_a_number_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, thread_depth=\"deep\");"),
        "`thread_depth` must be a number",
    );
}

#[test]
fn a_lead_in_given_by_length_and_angle_is_refused_by_name() {
    refused(
        &thread("trapezoidal_threaded_rod(d=8, l=20, pitch=1.5, lead_in=1, lead_in_ang=10);"),
        "both at once",
    );
}
