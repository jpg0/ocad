use std::collections::HashSet;

use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase};

const BOSL2: &str = "include <BOSL2/std.scad>\n";

fn polyhedron(body: &str) -> (Vec<[f64; 3]>, Vec<Vec<u32>>) {
    let src = format!("{BOSL2}{body}");
    let imported = import(&src, ".").unwrap_or_else(|e| panic!("import {src:?} failed: {e}"));
    let t = tree::to_tree(&imported.shape);
    match t.nodes.get(&t.root).cloned() {
        Some(Op::Polyhedron { points, faces }) => (points, faces),
        other => panic!("expected a Polyhedron root for {body:?}, got {other:?}"),
    }
}

fn refusal(body: &str) -> String {
    let src = format!("{BOSL2}{body}");
    let d: Diag = match import(&src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    };
    assert_eq!(d.phase, Phase::Eval, "{src}");
    d.message
}

fn volume(points: &[[f64; 3]], faces: &[Vec<u32>]) -> f64 {
    let mut total = 0.0;
    for face in faces {
        let a = points[face[0] as usize];
        for pair in face[1..].windows(2) {
            let b = points[pair[0] as usize];
            let c = points[pair[1] as usize];
            total += a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]);
        }
    }
    (total / 6.0).abs()
}

fn is_closed_manifold(faces: &[Vec<u32>]) -> bool {
    let mut directed = HashSet::new();
    for face in faces {
        for k in 0..face.len() {
            if !directed.insert((face[k], face[(k + 1) % face.len()])) {
                return false;
            }
        }
    }
    directed.iter().all(|(a, b)| directed.contains(&(*b, *a)))
}

#[test]
fn sphere_function_builds_the_orig_vnf() {
    let (points, faces) = polyhedron("vnf_polyhedron(sphere(10, $fn=8));");
    assert_eq!(points.len(), 8 * 4);
    assert_eq!(faces.len(), 2 + 2 * 3 * 8);
    let phi = 22.5f64.to_radians();
    assert!((points[0][0] - 10.0 * phi.sin()).abs() < 1e-9);
    assert!(points[0][1].abs() < 1e-9);
    assert!((points[0][2] - 10.0 * phi.cos()).abs() < 1e-9);
    assert!(is_closed_manifold(&faces));
}

#[test]
fn sphere_function_takes_a_diameter() {
    let (points, _) = polyhedron("vnf_polyhedron(sphere(d=20, $fn=8));");
    let max = points.iter().map(|p| p[2]).fold(f64::MIN, f64::max);
    assert!((max - 10.0 * 22.5f64.to_radians().cos()).abs() < 1e-9);
}

#[test]
fn sphere_function_derives_its_facets_from_fa_and_fs() {
    let (points, _) = polyhedron("vnf_polyhedron(sphere(15));");
    assert_eq!(points.len(), 30 * 15);
}

#[test]
fn sphere_function_refuses_a_placement() {
    let m = refusal("v = sphere(5, anchor=TOP); cube(1);");
    assert!(m.contains("anchor"), "{m}");
}

#[test]
fn a_half_cut_through_the_vertices_closes_with_one_cap() {
    let (points, faces) = polyhedron("vnf_polyhedron(top_half(p=sphere(10, $fn=30)));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] >= -1e-9));
    let (full, full_faces) = polyhedron("vnf_polyhedron(sphere(10, $fn=30));");
    let whole = volume(&full, &full_faces);
    let half = volume(&points, &faces);
    assert!(
        (half - whole / 2.0).abs() < 1e-6 * whole,
        "{half} vs {whole}"
    );
}

#[test]
fn a_half_cut_between_rings_closes_with_one_cap() {
    let (points, faces) = polyhedron("vnf_polyhedron(bottom_half(z=2, sphere(10, $fn=16)));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] <= 2.0 + 1e-9));
    assert!(points.iter().any(|p| (p[2] - 2.0).abs() < 1e-9));
    let (full, full_faces) = polyhedron("vnf_polyhedron(sphere(10, $fn=16));");
    let part = volume(&points, &faces);
    let whole = volume(&full, &full_faces);
    assert!(part > whole / 2.0 && part < whole, "{part} vs {whole}");
}

#[test]
fn the_two_halves_of_a_cut_add_up() {
    let (top, top_faces) = polyhedron("vnf_polyhedron(top_half(z=3, sphere(10, $fn=16)));");
    let (bottom, bottom_faces) =
        polyhedron("vnf_polyhedron(bottom_half(z=3, sphere(10, $fn=16)));");
    let (full, full_faces) = polyhedron("vnf_polyhedron(sphere(10, $fn=16));");
    let sum = volume(&top, &top_faces) + volume(&bottom, &bottom_faces);
    let whole = volume(&full, &full_faces);
    assert!((sum - whole).abs() < 1e-6 * whole, "{sum} vs {whole}");
}

#[test]
fn the_dome_pipeline_keeps_every_piece_closed() {
    let body = "vnf = top_half(p=sphere(15)); \
         top = zmove(15/4, p=zscale(0.5, p=top_half(z=15/2, vnf))); \
         vnf_polyhedron(top);";
    let (points, faces) = polyhedron(body);
    assert!(is_closed_manifold(&faces));
    let lowest = points.iter().map(|p| p[2]).fold(f64::MAX, f64::min);
    assert!((lowest - 7.5).abs() < 1e-9, "{lowest}");
}

#[test]
fn zscale_by_a_negative_factor_keeps_the_solid_outward() {
    let (points, faces) =
        polyhedron("vnf_polyhedron(zscale(-1, p=top_half(p=sphere(10, $fn=16))));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] <= 1e-9));
    let (reference, reference_faces) =
        polyhedron("vnf_polyhedron(bottom_half(p=sphere(10, $fn=16)));");
    let flipped = volume(&points, &faces);
    let expected = volume(&reference, &reference_faces);
    assert!((flipped - expected).abs() < 1e-6 * expected);
}

#[test]
fn zmove_and_zscale_take_a_point_a_path_and_a_centre() {
    let (points, _) =
        polyhedron("vnf_polyhedron(zmove(5, [[[0,0,0],[1,0,0],[0,1,0]], [[0,1,2]]]));");
    assert!(points.iter().all(|p| p[2] == 5.0));
    let (points, _) = polyhedron(
        "vnf_polyhedron(zscale(2, p=[[[0,0,1],[1,0,1],[0,1,1]], [[0,1,2]]], cp=[0,0,1]));",
    );
    assert!(points.iter().all(|p| p[2] == 1.0));
    let (points, _) = polyhedron("p = zmove(1, p=[[0,0,0],[1,0,0]]); vnf_polyhedron([[ [0,0,p[0][2]], [1,0,p[1][2]], [0,1,3] ], [[0,1,2]]]);");
    assert_eq!(points[0][2], 1.0);
    assert_eq!(points[1][2], 1.0);
}

#[test]
fn an_open_cut_outline_is_refused() {
    let m = refusal("vnf_polyhedron(top_half(p=[[[0,0,-1],[1,0,-1],[0,0,1]], [[0,1,2]]]));");
    assert!(m.contains("open"), "{m}");
}

#[test]
fn a_cut_with_two_outlines_is_refused() {
    let body = "ring = [for (a=[0:45:315]) [cos(a), sin(a)]]; \
         outer = [for (a=[0:45:315]) [4*cos(a), 4*sin(a)]]; \
         pts = [for (r=[outer, ring]) for (z=[-1, 1]) for (q=r) [q.x, q.y, z]]; \
         faces = [for (k=[0:7]) let(n=(k+1)%8) each [[k, n, 8+n, 8+k], [16+k, 24+k, 24+n, 16+n]]]; \
         vnf_polyhedron(top_half(p=[pts, faces]));";
    let m = refusal(body);
    assert!(m.contains("more than one outline"), "{m}");
}

#[test]
fn vnf_polyhedron_refuses_what_it_cannot_honour() {
    let m = refusal("vnf_polyhedron(sphere(5, $fn=8), anchor=TOP);");
    assert!(m.contains("anchor"), "{m}");
}

#[test]
fn vnf_polyhedron_of_an_empty_vnf_renders_nothing() {
    let m = refusal("vnf_polyhedron([[], []]);");
    assert!(m.contains("no geometry"), "{m}");
}

#[test]
fn half_functions_refuse_paths() {
    let m = refusal("v = top_half(p=[[0,0],[1,1],[2,0]]); cube(1);");
    assert!(m.contains("VNF"), "{m}");
}
