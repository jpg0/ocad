use scad_import::{import, Shape};

const PI: f64 = std::f64::consts::PI;

fn polygons(shape: &Shape, out: &mut Vec<Vec<[f64; 2]>>) {
    match shape {
        Shape::Polygon(points) => out.push(points.clone()),
        Shape::Union(a, b) => {
            polygons(a, out);
            polygons(b, out);
        }
        Shape::LinearExtrude { child, .. } => polygons(child, out),
        other => panic!("unexpected node in a stroke: {other:?}"),
    }
}

fn stroke(args: &str) -> Vec<Vec<[f64; 2]>> {
    let src = format!("include <BOSL2/std.scad>\n$fn=360;\nlinear_extrude(1) stroke({args});");
    let shape = import(&src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape;
    let mut out = Vec::new();
    polygons(&shape, &mut out);
    out
}

fn area(points: &[[f64; 2]]) -> f64 {
    let mut sum = 0.0;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum / 2.0
}

fn bounds(points: &[[f64; 2]]) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in points {
        b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
    }
    b
}

fn assert_bounds(points: &[[f64; 2]], want: [f64; 4]) {
    let got = bounds(points);
    for i in 0..4 {
        assert!(
            (got[i] - want[i]).abs() < 1e-6,
            "bounds {got:?}, expected {want:?}"
        );
    }
}

fn refusal(body: &str) -> String {
    let src = format!("include <BOSL2/std.scad>\nlinear_extrude(1) {body}");
    match import(&src, ".") {
        Ok(_) => panic!("{body:?} should have been refused"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_segment_is_a_rectangle_of_the_stroke_width() {
    let polys = stroke("[[0,0],[10,0]], width=2, endcaps=\"butt\"");
    assert_eq!(polys.len(), 1);
    assert!((area(&polys[0]) - 20.0).abs() < 1e-9);
    assert_bounds(&polys[0], [0.0, -1.0, 10.0, 1.0]);
}

#[test]
fn false_is_a_butt_cap() {
    assert_eq!(stroke("[[0,0],[10,0]], endcaps=false").len(), 1);
}

#[test]
fn round_caps_are_the_default_and_use_the_facet_count() {
    let polys = stroke("[[0,0],[10,0]], width=2");
    assert_eq!(polys.len(), 3);
    for (cap, centre) in [(&polys[1], 0.0), (&polys[2], 10.0)] {
        assert_eq!(cap.len(), 360);
        assert!((area(cap) - PI).abs() < 0.001);
        assert_bounds(cap, [centre - 1.0, -1.0, centre + 1.0, 1.0]);
    }
}

#[test]
fn round_caps_use_at_least_eight_facets() {
    let src = "include <BOSL2/std.scad>\nlinear_extrude(1) stroke([[0,0],[10,0]], width=2);";
    let mut polys = Vec::new();
    polygons(&import(src, ".").expect("imports").shape, &mut polys);
    assert_eq!(polys[1].len(), 8);
}

#[test]
fn square_caps_extend_the_stroke_by_the_cap_size() {
    let polys = stroke("[[0,0],[10,0]], width=2, endcaps=\"square\"");
    assert_eq!(polys.len(), 3);
    assert_bounds(&polys[1], [-1.0, -1.0, 1.0, 1.0]);
    assert_bounds(&polys[2], [9.0, -1.0, 11.0, 1.0]);
    assert!((area(&polys[1]) - 4.0).abs() < 1e-9);
}

#[test]
fn each_end_takes_its_own_cap() {
    let polys = stroke("[[0,0],[10,0]], width=2, endcap1=\"butt\", endcap2=\"square\"");
    assert_eq!(polys.len(), 2);
    assert_bounds(&polys[1], [9.0, -1.0, 11.0, 1.0]);
}

#[test]
fn a_chisel_cap_is_a_diamond() {
    let polys = stroke("[[0,0],[10,0]], width=2, endcaps=\"chisel\"");
    assert_eq!(polys[1].len(), 4);
    assert!((area(&polys[1]) - 2.0).abs() < 1e-9);
}

#[test]
fn a_corner_gets_a_round_wedge_on_the_outside() {
    let polys = stroke("[[0,0],[10,0],[10,10]], width=2, endcaps=\"butt\"");
    assert_eq!(polys.len(), 3);
    let wedge = &polys[2];
    for p in wedge {
        let d = ((p[0] - 10.0).powi(2) + p[1].powi(2)).sqrt();
        assert!(d <= 1.0 + 1e-9, "wedge point {p:?} is {d} from the corner");
    }
    let near = |target: [f64; 2]| {
        wedge
            .iter()
            .any(|p| (p[0] - target[0]).abs() < 1e-6 && (p[1] - target[1]).abs() < 1e-6)
    };
    assert!(near([10.0, -1.0]));
    assert!(near([11.0, 0.0]));
}

#[test]
fn collinear_points_get_no_wedge() {
    let polys = stroke("[[0,0],[5,0],[10,0]], width=2, endcaps=\"butt\"");
    assert_eq!(polys.len(), 2);
}

#[test]
fn a_square_joint_has_two_arc_points() {
    let polys = stroke("[[0,0],[10,0],[10,10]], width=2, endcaps=\"butt\", joints=\"square\"");
    assert_eq!(polys[2].len(), 5);
}

#[test]
fn a_closed_path_has_a_joint_at_every_corner_and_no_caps() {
    let polys = stroke("[[0,0],[10,0],[10,10],[0,10]], width=2, closed=true");
    assert_eq!(polys.len(), 9);
}

#[test]
fn a_region_is_stroked_closed() {
    let polys = stroke("[[[0,0],[10,0],[10,10],[0,10]]], width=2");
    assert_eq!(polys.len(), 9);
}

#[test]
fn every_path_of_a_region_is_stroked() {
    let polys = stroke("[[[0,0],[10,0],[10,10]], [[20,0],[30,0],[30,10]]], width=2");
    assert!(polys.len() > 6);
    assert!(polys.iter().any(|p| bounds(p)[0] >= 19.0));
}

#[test]
fn an_arc_path_is_stroked_along_its_points() {
    let polys = stroke("arc(r=10, angle=[0,180]), width=2, endcaps=\"butt\"");
    assert!(polys.len() > 100);
    for p in polys.iter().flatten() {
        let d = (p[0] * p[0] + p[1] * p[1]).sqrt();
        assert!((8.99..=11.01).contains(&d), "{p:?} is {d} from the arc centre");
    }
    assert!(polys.iter().flatten().any(|p| p[0] > 10.99));
    assert!(polys.iter().flatten().any(|p| p[0] < -10.99));
}

#[test]
fn closed_with_endcaps_is_refused() {
    let message = refusal("stroke([[0,0],[10,0],[10,10]], closed=true, endcaps=\"round\");");
    assert!(message.contains("closed"), "{message}");
}

#[test]
fn shapes_the_importer_does_not_build_are_refused_by_name() {
    assert!(refusal("stroke([[0,0],[10,0]], endcaps=\"arrow\");").contains("arrow"));
    assert!(refusal("stroke([[0,0],[10,0]], joints=\"diamond\");").contains("diamond"));
    assert!(refusal("stroke([[0,0],[10,0]], dots=true);").contains("dots"));
    assert!(refusal("stroke([[0,0],[10,0]], width=[1,2]);").contains("width"));
    assert!(refusal("stroke([[0,0]]);").contains("one-point"));
    assert!(refusal("stroke([[0,0],[10,0]]) cube(1);").contains("children"));
}
