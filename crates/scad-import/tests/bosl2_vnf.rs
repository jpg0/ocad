use std::collections::HashSet;

use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase};

const BOSL2: &str = "include <BOSL2/std.scad>\n";

const MESH_OF_A_VNF: &str =
    "module __mesh(v) { polyhedron(points = v[0], faces = v[1]); }\n";

fn mesh(body: &str) -> (Vec<[f64; 3]>, Vec<Vec<u32>>) {
    let body = body.replace("vnf_polyhedron(", "__mesh(");
    let src = format!("{BOSL2}{MESH_OF_A_VNF}{body}");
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
    let (points, faces) = mesh("vnf_polyhedron(sphere(10, $fn=8));");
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
    let (points, _) = mesh("vnf_polyhedron(sphere(d=20, $fn=8));");
    let max = points.iter().map(|p| p[2]).fold(f64::MIN, f64::max);
    assert!((max - 10.0 * 22.5f64.to_radians().cos()).abs() < 1e-9);
}

#[test]
fn sphere_function_derives_its_facets_from_fa_and_fs() {
    let (points, _) = mesh("vnf_polyhedron(sphere(15));");
    assert_eq!(points.len(), 30 * 15);
}

#[test]
fn sphere_function_refuses_a_placement() {
    let m = refusal("v = sphere(5, anchor=TOP); cube(1);");
    assert!(m.contains("anchor"), "{m}");
}

#[test]
fn a_half_cut_through_the_vertices_closes_with_one_cap() {
    let (points, faces) = mesh("vnf_polyhedron(top_half(p=sphere(10, $fn=30)));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] >= -1e-9));
    let (full, full_faces) = mesh("vnf_polyhedron(sphere(10, $fn=30));");
    let whole = volume(&full, &full_faces);
    let half = volume(&points, &faces);
    assert!(
        (half - whole / 2.0).abs() < 1e-6 * whole,
        "{half} vs {whole}"
    );
}

#[test]
fn a_half_cut_between_rings_closes_with_one_cap() {
    let (points, faces) = mesh("vnf_polyhedron(bottom_half(z=2, sphere(10, $fn=16)));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] <= 2.0 + 1e-9));
    assert!(points.iter().any(|p| (p[2] - 2.0).abs() < 1e-9));
    let (full, full_faces) = mesh("vnf_polyhedron(sphere(10, $fn=16));");
    let part = volume(&points, &faces);
    let whole = volume(&full, &full_faces);
    assert!(part > whole / 2.0 && part < whole, "{part} vs {whole}");
}

#[test]
fn the_two_halves_of_a_cut_add_up() {
    let (top, top_faces) = mesh("vnf_polyhedron(top_half(z=3, sphere(10, $fn=16)));");
    let (bottom, bottom_faces) =
        mesh("vnf_polyhedron(bottom_half(z=3, sphere(10, $fn=16)));");
    let (full, full_faces) = mesh("vnf_polyhedron(sphere(10, $fn=16));");
    let sum = volume(&top, &top_faces) + volume(&bottom, &bottom_faces);
    let whole = volume(&full, &full_faces);
    assert!((sum - whole).abs() < 1e-6 * whole, "{sum} vs {whole}");
}

#[test]
fn the_dome_pipeline_keeps_every_piece_closed() {
    let body = "vnf = top_half(p=sphere(15)); \
         top = zmove(15/4, p=zscale(0.5, p=top_half(z=15/2, vnf))); \
         vnf_polyhedron(top);";
    let (points, faces) = mesh(body);
    assert!(is_closed_manifold(&faces));
    let lowest = points.iter().map(|p| p[2]).fold(f64::MAX, f64::min);
    assert!((lowest - 7.5).abs() < 1e-9, "{lowest}");
}

#[test]
fn zscale_by_a_negative_factor_keeps_the_solid_outward() {
    let (points, faces) =
        mesh("vnf_polyhedron(zscale(-1, p=top_half(p=sphere(10, $fn=16))));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().all(|p| p[2] <= 1e-9));
    let (reference, reference_faces) =
        mesh("vnf_polyhedron(bottom_half(p=sphere(10, $fn=16)));");
    let flipped = volume(&points, &faces);
    let expected = volume(&reference, &reference_faces);
    assert!((flipped - expected).abs() < 1e-6 * expected);
}

#[test]
fn zmove_and_zscale_take_a_point_a_path_and_a_centre() {
    let (points, _) =
        mesh("vnf_polyhedron(zmove(5, [[[0,0,0],[1,0,0],[0,1,0]], [[0,1,2]]]));");
    assert!(points.iter().all(|p| p[2] == 5.0));
    let (points, _) = mesh(
        "vnf_polyhedron(zscale(2, p=[[[0,0,1],[1,0,1],[0,1,1]], [[0,1,2]]], cp=[0,0,1]));",
    );
    assert!(points.iter().all(|p| p[2] == 1.0));
    let (points, _) = mesh("p = zmove(1, p=[[0,0,0],[1,0,0]]); vnf_polyhedron([[ [0,0,p[0][2]], [1,0,p[1][2]], [0,1,3] ], [[0,1,2]]]);");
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

fn signed_volume(points: &[[f64; 3]], faces: &[Vec<u32>]) -> f64 {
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
    total / 6.0
}

fn facet_area(sides: f64, radius: f64) -> f64 {
    0.5 * sides * radius * radius * (std::f64::consts::TAU / sides).sin()
}

#[test]
fn cyl_function_builds_a_closed_prism_wound_outward() {
    let (points, faces) = mesh("vnf_polyhedron(cyl(r=10, h=2, $fn=24));");
    assert_eq!(points.len(), 48);
    assert!(is_closed_manifold(&faces));
    assert!(signed_volume(&points, &faces) < 0.0);
    let expected = facet_area(24.0, 10.0) * 2.0;
    assert!((volume(&points, &faces) - expected).abs() < 1e-9 * expected);
}

#[test]
fn cyl_function_is_centred_unless_told_otherwise() {
    let (centred, _) = mesh("vnf_polyhedron(cyl(r=3, h=4, $fn=8));");
    let (lifted, _) = mesh("vnf_polyhedron(cyl(r=3, h=4, center=false, $fn=8));");
    let range = |points: &[[f64; 3]]| {
        let lo = points.iter().map(|p| p[2]).fold(f64::MAX, f64::min);
        let hi = points.iter().map(|p| p[2]).fold(f64::MIN, f64::max);
        (lo, hi)
    };
    assert_eq!(range(&centred), (-2.0, 2.0));
    assert_eq!(range(&lifted), (0.0, 4.0));
}

#[test]
fn cyl_function_takes_diameters_and_cones() {
    let (points, faces) = mesh("vnf_polyhedron(cyl(d1=8, d2=4, h=3, $fn=16));");
    assert!(is_closed_manifold(&faces));
    let bottom = points.iter().filter(|p| p[2] < 0.0).map(|p| p[0].hypot(p[1]));
    let top = points.iter().filter(|p| p[2] > 0.0).map(|p| p[0].hypot(p[1]));
    assert!(bottom.into_iter().all(|r| (r - 4.0).abs() < 1e-9));
    assert!(top.into_iter().all(|r| (r - 2.0).abs() < 1e-9));
}

#[test]
fn chamfered_cyl_function_removes_the_corner_wedges() {
    let (points, faces) =
        mesh("vnf_polyhedron(cyl(r=13.5, h=1.5, chamfer=0.75, $fn=50));");
    assert!(is_closed_manifold(&faces));
    assert!(signed_volume(&points, &faces) < 0.0);
    let (r, c, l) = (13.5f64, 0.75f64, 1.5f64);
    let ring = (r.powi(3) - (r - c).powi(3)) / 3.0;
    let expected = facet_area(50.0, 1.0) * (r * r * (l - 2.0 * c) + 2.0 * ring);
    assert!((volume(&points, &faces) - expected).abs() < 1e-9 * expected);
}

#[test]
fn a_chamfer_as_large_as_the_radius_closes_on_the_axis() {
    let (points, faces) = mesh("vnf_polyhedron(cyl(r=2, h=6, chamfer1=2, $fn=12));");
    assert!(is_closed_manifold(&faces));
    assert!(points.iter().any(|p| p[0] == 0.0 && p[1] == 0.0 && p[2] == -3.0));
}

#[test]
fn cyl_function_refuses_what_it_cannot_honour() {
    for body in [
        "x = cyl(r=1, h=2, rounding=0.5);",
        "x = cyl(r=1, h=2, anchor=TOP);",
        "x = cyl(r1=2, r2=1, h=2, chamfer=0.2);",
        "x = cyl(r=1, h=2, chamfer=-0.2);",
        "x = cyl(r=1, h=2, chamfer=1.5);",
        "x = cyl(r=1, h=2, chamfer=1.5, chamfer2=1.5);",
        "x = cyl(r=1, r1=2, d1=3, h=2);",
        "x = cyl(r=1, h=2, l=3);",
    ] {
        let message = refusal(&format!("{body}\nvnf_polyhedron(x);"));
        assert!(message.contains("cyl()"), "{body}: {message}");
    }
}

#[test]
fn axis_rotations_move_a_vnf_and_return_matrices_without_one() {
    let (points, _) = mesh("vnf_polyhedron(xrot(90, p=cyl(r=3, h=10, $fn=50)));");
    let extent = |axis: usize| {
        let lo = points.iter().map(|p| p[axis]).fold(f64::MAX, f64::min);
        let hi = points.iter().map(|p| p[axis]).fold(f64::MIN, f64::max);
        (lo, hi)
    };
    assert!((extent(1).1 - 5.0).abs() < 1e-9 && (extent(1).0 + 5.0).abs() < 1e-9);
    assert!(extent(2).1 <= 3.0 + 1e-9);
    let (spun, _) = mesh("vnf_polyhedron(zrot(90, p=cyl(r=3, h=2, $fn=4)));");
    assert!(spun.iter().any(|p| (p[1] - 3.0).abs() < 1e-9 && p[0].abs() < 1e-9));
    let (moved, _) = mesh(
        "m = yrot(90);\nvnf_polyhedron(up(1, p=cyl(r=1, h=2, $fn=6)));\nassert(m[0][2] == 1);",
    );
    assert!(!moved.is_empty());
}

#[test]
fn vnf_bend_wraps_a_slab_around_the_y_axis() {
    let flat = "bar = up(10, p=cyl(r=2, h=1, $fn=40));\n";
    let (flat_points, flat_faces) = mesh(&format!("{flat}vnf_polyhedron(bar);"));
    let (points, faces) = mesh(&format!("{flat}vnf_polyhedron(vnf_bend(bar, axis=\"Y\"));"));
    assert!(is_closed_manifold(&faces));
    assert!(signed_volume(&points, &faces) < 0.0);
    assert!(points.len() > flat_points.len());
    for p in &points {
        let radial = p[0].hypot(p[2]);
        assert!((9.5 - 1e-9..=10.5 + 1e-9).contains(&radial), "{p:?}");
    }
    let ratio = volume(&points, &faces) / volume(&flat_points, &flat_faces);
    assert!((0.945..0.96).contains(&ratio), "{ratio}");
}

#[test]
fn vnf_bend_slices_more_finely_for_a_smaller_radius() {
    let flat = "bar = up(10, p=cyl(r=4, h=1, $fn=40));\n";
    let count = |radius: &str| {
        mesh(&format!(
            "{flat}vnf_polyhedron(vnf_bend(bar, r={radius}, axis=\"Y\"));"
        ))
        .0
        .len()
    };
    assert!(count("10") > count("40"));
}

#[test]
fn vnf_bend_axes_keep_the_distance_from_the_bend_axis() {
    let (x_points, x_faces) = mesh(
        "vnf_polyhedron(vnf_bend(up(10, p=cyl(r=2, h=1, $fn=24)), axis=\"X\"));",
    );
    assert!(is_closed_manifold(&x_faces));
    for p in &x_points {
        assert!((9.5 - 1e-9..=10.5 + 1e-9).contains(&p[1].hypot(p[2])), "{p:?}");
    }
    let (z_points, z_faces) = mesh(
        "vnf_polyhedron(vnf_bend(fwd(10, p=xrot(90, p=cyl(r=2, h=1, $fn=24)))));",
    );
    assert!(is_closed_manifold(&z_faces));
    for p in &z_points {
        assert!((9.5 - 1e-9..=10.5 + 1e-9).contains(&p[0].hypot(p[1])), "{p:?}");
    }
}

#[test]
fn vnf_bend_refuses_what_it_cannot_honour() {
    for (body, needle) in [
        ("x = vnf_bend(cyl(r=2, h=2, $fn=8), axis=\"Y\");", "above or below z=0"),
        ("x = vnf_bend(up(5, p=cyl(r=2, h=1, $fn=8)), axis=\"W\");", "axis"),
        ("x = vnf_bend(up(5, p=cyl(r=2, h=1, $fn=8)), r=3, d=6, axis=\"Y\");", "not both"),
        ("x = vnf_bend(up(5, p=cyl(r=2, h=1, $fn=8)), r=-3, axis=\"Y\");", "positive"),
        ("x = vnf_bend(up(5, p=cyl(r=2, h=1, $fn=8)), segments=3, axis=\"Y\");", "segments"),
        ("x = vnf_bend(axis=\"Y\");", "needs a `vnf`"),
    ] {
        let message = refusal(&format!("{body}\nvnf_polyhedron(x);"));
        assert!(message.contains(needle), "{body}: {message}");
    }
}
fn spine(body: &str) -> Vec<Op> {
    let src = format!("{BOSL2}{body}");
    let imported = import(&src, ".").unwrap_or_else(|e| panic!("import {src:?} failed: {e}"));
    let t = tree::to_tree(&imported.shape);
    let mut out = Vec::new();
    let mut id = t.root;
    while let Some(op) = t.nodes.get(&id).cloned() {
        let next = match &op {
            Op::Translate { child, .. }
            | Op::Rotate { child, .. }
            | Op::Scale { child, .. }
            | Op::Mirror { child, .. } => Some(*child),
            _ => None,
        };
        out.push(op);
        match next {
            Some(child) => id = child,
            None => break,
        }
    }
    out
}

fn root_and_children(body: &str) -> (Op, Vec<Op>) {
    let src = format!("{BOSL2}{body}");
    let imported = import(&src, ".").unwrap_or_else(|e| panic!("import {src:?} failed: {e}"));
    let t = tree::to_tree(&imported.shape);
    let root = t
        .nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{body:?} produced no root op"));
    let ids = match &root {
        Op::Union { left, right }
        | Op::Difference { left, right }
        | Op::Intersection { left, right } => vec![*left, *right],
        Op::Translate { child, .. }
        | Op::Rotate { child, .. }
        | Op::Scale { child, .. }
        | Op::Mirror { child, .. } => vec![*child],
        _ => vec![],
    };
    let children = ids.iter().filter_map(|i| t.nodes.get(i).cloned()).collect();
    (root, children)
}

#[test]
fn a_vnf_of_a_sphere_lowers_to_the_sphere_it_is() {
    match spine("vnf_polyhedron(sphere(10));").as_slice() {
        [Op::Sphere { radius, .. }] => assert_eq!(*radius, 10.0),
        other => panic!("expected a sphere, got {other:?}"),
    }
}

#[test]
fn a_vnf_of_a_cylinder_lowers_to_a_centred_cylinder() {
    match spine("vnf_polyhedron(cyl(r=3, h=4));").as_slice() {
        [Op::Translate { offset, .. }, Op::Cylinder { radius, height, .. }] => {
            assert_eq!(*offset, [0.0, 0.0, -2.0]);
            assert_eq!(*radius, 3.0);
            assert_eq!(*height, 4.0);
        }
        other => panic!("expected a centred cylinder, got {other:?}"),
    }
}

#[test]
fn a_vnf_of_a_cone_lowers_to_the_cone_it_is() {
    match spine("vnf_polyhedron(cyl(d1=8, d2=4, h=3));").as_slice() {
        [Op::Translate { offset, .. }, Op::Cone {
            radius_bottom,
            radius_top,
            height,
            ..
        }] => {
            assert_eq!(*offset, [0.0, 0.0, -1.5]);
            assert_eq!(*radius_bottom, 4.0);
            assert_eq!(*radius_top, 2.0);
            assert_eq!(*height, 3.0);
        }
        other => panic!("expected a cone, got {other:?}"),
    }
}

#[test]
fn an_uncentred_cylinder_vnf_lowers_to_one_sitting_on_the_origin() {
    match spine("vnf_polyhedron(cyl(r=3, h=4, center=false));").as_slice() {
        [Op::Cylinder { radius, height, .. }] => {
            assert_eq!(*radius, 3.0);
            assert_eq!(*height, 4.0);
        }
        other => panic!("expected a cylinder on the origin, got {other:?}"),
    }
}

fn half_space_mask(body: &str) -> ([f64; 3], [f64; 3]) {
    let src = format!("{BOSL2}{body}");
    let imported = import(&src, ".").unwrap_or_else(|e| panic!("import {src:?} failed: {e}"));
    let t = tree::to_tree(&imported.shape);
    let root = t
        .nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{body:?} produced no root op"));
    let Op::Intersection { right, .. } = root else {
        panic!("expected a half-space intersection, got {root:?}")
    };
    let mut offset = [0.0; 3];
    let mut id = right;
    loop {
        match t.nodes.get(&id).cloned() {
            Some(Op::Translate { child, offset: by }) => {
                for i in 0..3 {
                    offset[i] += by[i];
                }
                id = child;
            }
            Some(Op::Cube { size }) => return (offset, size),
            other => panic!("expected a half-space cube, got {other:?}"),
        }
    }
}

#[test]
fn a_half_cut_vnf_lowers_to_an_intersection_with_a_half_space() {
    let (root, children) = root_and_children("vnf_polyhedron(top_half(p=sphere(10)));");
    assert!(matches!(root, Op::Intersection { .. }), "{root:?}");
    assert!(
        children
            .iter()
            .any(|c| matches!(c, Op::Sphere { radius, .. } if *radius == 10.0)),
        "{children:?}"
    );
    let (offset, size) = half_space_mask("vnf_polyhedron(top_half(p=sphere(10)));");
    assert_eq!(size, [20.0, 20.0, 20.0]);
    assert_eq!(offset, [-10.0, -10.0, 0.0]);
}

#[test]
fn a_half_space_mask_reaches_the_cut_and_covers_what_a_rotation_stretched() {
    let (offset, size) = half_space_mask("vnf_polyhedron(top_half(p=xrot(90, p=cyl(r=2, h=20))));");
    assert!(size[0] >= 20.0 && size[1] >= 20.0, "{size:?}");
    assert_eq!(offset[2], 0.0, "a top half keeps z >= 0");

    let (offset, size) = half_space_mask("vnf_polyhedron(bottom_half(z=2, sphere(10)));");
    assert_eq!(size, [20.0, 20.0, 20.0]);
    assert_eq!(offset[2] + size[2], 2.0, "a bottom half keeps z <= 2");
}

#[test]
fn a_moved_vnf_lowers_to_a_translate() {
    match spine("vnf_polyhedron(up(10, p=cyl(r=2, h=1)));").as_slice() {
        [Op::Translate { offset, .. }, Op::Cylinder { radius, .. }] => {
            assert_eq!(*offset, [0.0, 0.0, 9.5], "the move and the centring fold");
            assert_eq!(*radius, 2.0);
        }
        other => panic!("expected a translated cylinder, got {other:?}"),
    }
}

#[test]
fn a_zscaled_vnf_keeps_its_mesh() {
    assert!(matches!(
        spine("vnf_polyhedron(zscale(2, cp=1, p=cyl(r=1, h=1)));").first(),
        Some(Op::Polyhedron { .. })
    ));
    assert!(spine("vnf_polyhedron(zscale(1, p=cyl(r=1, h=1)));")
        .iter()
        .any(|op| matches!(op, Op::Cylinder { .. })));
}

#[test]
fn a_rotated_vnf_lowers_to_a_rotate() {
    match spine("vnf_polyhedron(xrot(90, p=cyl(r=3, h=10)));").as_slice() {
        [Op::Rotate { angles, .. }, ..] => assert_eq!(*angles, [90.0, 0.0, 0.0]),
        other => panic!("expected a rotation, got {other:?}"),
    }
}

#[test]
fn a_vnf_with_no_op_equivalent_keeps_its_mesh() {
    for body in [
        "vnf_polyhedron(cyl(r=13.5, h=1.5, chamfer=0.75));",
        "vnf_polyhedron(vnf_bend(up(10, p=cyl(r=2, h=1)), axis=\"Y\"));",
        "vnf_polyhedron(vnf_bend(up(1, p=top_half(p=sphere(10))), axis=\"Y\"));",
        "vnf_polyhedron([[[0,0,0],[1,0,0],[0,1,0]], [[0,1,2]]]);",
        "vnf_polyhedron(top_half(p=[[[0,0,1],[1,0,1],[0,1,1],[0,0,2]], [[0,1,2],[0,2,3],[0,3,1]]]));",
    ] {
        assert!(
            matches!(spine(body).first(), Some(Op::Polyhedron { .. })),
            "{body} should keep its mesh, got {:?}",
            spine(body).first()
        );
    }
}

#[test]
fn a_vnf_still_reads_as_the_list_it_is() {
    let ok = format!(
        "{BOSL2}p = sphere(10, $fn=8);\nassert(is_list(p));\nassert(len(p) == 2);\nassert(len(p[0]) == 32);\nassert(p[0][0][2] > 0);\ncube(1);"
    );
    assert!(
        import(&ok, ".").is_ok(),
        "a VNF should read as [points, faces]"
    );
    let bad = format!("{BOSL2}p = sphere(10, $fn=8);\nassert(len(p) == 3);\ncube(1);");
    assert!(import(&bad, ".").is_err(), "a VNF is a two-element list");
}
