use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag};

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

fn polygon(src: &str) -> Vec<[f64; 2]> {
    match root_op(src) {
        Op::Polygon { points } => points,
        other => panic!("expected a Polygon, got {other:?}"),
    }
}

fn matrix(src: &str) -> [f64; 12] {
    match root_op(src) {
        Op::Affine { matrix, .. } => matrix,
        other => panic!("expected an Affine, got {other:?}"),
    }
}

fn close(got: f64, want: f64) -> bool {
    (got - want).abs() < 1e-9
}

fn close_point(got: [f64; 2], want: [f64; 2]) -> bool {
    close(got[0], want[0]) && close(got[1], want[1])
}

#[test]
fn circle_function_returns_the_path_its_module_samples() {
    let points = polygon("polygon(circle(r=5));");
    assert_eq!(points.len(), 16, "BOSL2's segs(5) at the default $fn is 16");
    assert!(close_point(points[0], [5.0, 0.0]));
    assert!(close_point(
        points[1],
        [4.619397662556434, -1.9134171618254479]
    ));
    assert!(close_point(
        points[15],
        [4.619397662556434, 1.9134171618254494]
    ));

    assert_eq!(polygon("polygon(circle(d=10));").len(), 16);
    assert_eq!(polygon("polygon(circle(r=5, $fn=8));").len(), 8);
    assert_eq!(
        polygon("polygon(circle(r=5, $fn=8));"),
        polygon("polygon(circle(d=10, $fn=8));")
    );
}

#[test]
fn ellipse_function_matches_the_corpus_call() {
    let points = polygon("polygon(ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100));");
    assert_eq!(points.len(), 100);
    assert!(close_point(points[0], [12.565668612589091, 0.0]));
    assert!(close_point(
        points[1],
        [12.540873135936108, -0.49114135938333403]
    ));
    assert!(close_point(points[50], [-12.565668612589091, 0.0]));
}

#[test]
fn ring_function_returns_the_partial_ring_path() {
    let points = polygon("polygon(ring(r1=130, r2=110, angle=27, $fn=300));");
    assert_eq!(points.len(), 46, "two 23-point arcs, outer then inner");
    assert!(close_point(
        points[0],
        [115.83084814448783, 59.018764966141084]
    ));
    assert!(close_point(
        points[1],
        [117.06835905939008, 56.52432491540017]
    ));
    assert!(close_point(points[22], [130.0, 0.0]));
    assert!(close_point(points[23], [110.0, 0.0]));
    assert!(close_point(
        points[45],
        [98.01071766072047, 49.93895497135015]
    ));
}

#[test]
fn ring_function_refuses_the_region_form() {
    let d = diag("polygon(ring(r1=5, r2=7));");
    assert!(d.message.contains("region"), "{}", d.message);
}

#[test]
fn round_corners_function_returns_the_rounded_path() {
    let points = polygon("polygon(round_corners([[0,0],[10,0],[10,10]], r=2));");
    assert_eq!(points.len(), 9);
    assert!(close_point(
        points[0],
        [3.4142135623730945, 3.414213562373094]
    ));
    assert!(close_point(
        points[1],
        [2.980668059723617, 1.2346331352698199]
    ));
    assert!(close_point(points[3], [8.0, 0.0]));
    assert!(close_point(
        points[8],
        [6.585786437626906, 6.585786437626906]
    ));
}

#[test]
fn round_corners_function_skips_undef_positional_placeholders() {
    let points =
        polygon("polygon(round_corners([[0,0],[10,0],[10,10]], \"chamfer\", undef, undef, 2));");
    assert_eq!(points.len(), 6);
    assert!(close_point(
        points[0],
        [1.5307337294603591, 1.5307337294603591]
    ));
    assert!(close_point(points[1], [2.164784400584788, 0.0]));
}

#[test]
fn packer2_outline_imports_through_the_function_forms() {
    let points =
        polygon("polygon(round_corners(ring(r1=130, r2=110, angle=27, $fn=300), r=2, $fn=300));");
    assert_eq!(points.len(), 428);
    assert!(close_point(
        points[0],
        [114.02964684473316, 58.101007064253636]
    ));
    assert!(close_point(
        points[1],
        [114.06742278478168, 58.1197558420331]
    ));
}

#[test]
fn an_enclosing_fn_reaches_the_function_forms() {
    let points = polygon(
        "$fn = 300;\n\
         ring2d = ring(r1=130, r2=110, angle=27, $fn=300);\n\
         polygon(round_corners(ring2d, r=2), $fn=300);",
    );
    assert_eq!(points.len(), 428);
    assert!(close_point(
        points[0],
        [114.02964684473316, 58.101007064253636]
    ));
    assert!(close_point(
        points[1],
        [114.06742278478168, 58.1197558420331]
    ));
    assert!(close_point(
        points[427],
        [99.77374687073572, 50.83726322205498]
    ));

    let args = polygon(
        "$fn = 300;\n\
         polygon(round_corners(ring(r1=130, r2=110, angle=27, $fn=300), r=2), $fn=300);",
    );
    assert_eq!(args, points);
}

#[test]
fn arc_function_returns_a_spine_path() {
    let points = polygon("polygon(arc(r=5, angle=[0,90], $fn=8));");
    assert_eq!(points.len(), 3);
    assert!(close_point(points[0], [5.0, 0.0]));
    assert!(close_point(
        points[1],
        [3.5355339059327378, 3.5355339059327373]
    ));
    assert!(close_point(points[2], [0.0, 5.0]));

    let wedge = polygon("polygon(arc(r=5, angle=[0,90], $fn=8, wedge=true));");
    assert_eq!(wedge.len(), 4);
    assert!(close_point(wedge[0], [0.0, 0.0]));
}

#[test]
fn axis_functions_return_bosl2_translation_matrices() {
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    assert_eq!(
        matrix("multmatrix(left(5)) cube(1);"),
        [1.0, 0.0, 0.0, -5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        matrix("multmatrix(right(5)) cube(1);"),
        [1.0, 0.0, 0.0, 5.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        matrix("multmatrix(fwd(5)) cube(1);"),
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -5.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        matrix("multmatrix(back(5)) cube(1);"),
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 5.0, 0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(
        matrix("multmatrix(up(5)) cube(1);"),
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 5.0]
    );
    assert_eq!(
        matrix("multmatrix(down(5)) cube(1);"),
        [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, -5.0]
    );
    assert_eq!(matrix("multmatrix(left()) cube(1);"), identity);
}

#[test]
fn axis_function_refuses_the_point_form() {
    let d = diag("multmatrix(left(5, p=[1,2])) cube(1);");
    assert!(d.message.contains("left"), "{}", d.message);
    assert!(d.message.contains("`p=`"), "{}", d.message);
}

#[test]
fn sphere_function_is_refused_by_name() {
    let d = diag("v = sphere(5); cube(1);");
    assert!(d.message.contains("`sphere()`"), "{}", d.message);
    assert!(d.message.contains("VNF"), "{}", d.message);
}
