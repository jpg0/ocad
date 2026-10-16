#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, TextAlignment, Tree};
use std::collections::BTreeMap;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn signed_volume(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0
        })
        .sum()
}

fn area(mesh: &Mesh) -> f64 {
    mesh.triangles
        .iter()
        .map(|t| {
            let a = mesh.vertices[t[0] as usize];
            let b = mesh.vertices[t[1] as usize];
            let c = mesh.vertices[t[2] as usize];
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / 2.0
        })
        .sum()
}

fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    edges.values().all(|c| c % 2 == 0)
}

fn bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    (min, max)
}

fn box_area(mesh: &Mesh) -> f64 {
    let (min, max) = bounds(mesh);
    (max[0] - min[0]) * (max[1] - min[1])
}

fn text(label: &str, height: f64, alignment: TextAlignment) -> Op {
    Op::Text2D {
        origin: [0.0; 3],
        x_dir: [1.0, 0.0, 0.0],
        y_dir: [0.0, 1.0, 0.0],
        text: label.to_string(),
        font: "Noto Sans".to_string(),
        height,
        letter_spacing: None,
        line_spacing: None,
        alignment,
    }
}

fn one(op: Op) -> Tree {
    Tree {
        nodes: [(1, op)].into_iter().collect(),
        root: 1,
    }
}

fn extruded_scaled(label: &str, height: f64, extrusion: f64, scale: [f64; 2]) -> Tree {
    let mut tree = extruded(label, height, extrusion);
    if let Some(Op::LinearExtrude { scale: s, .. }) = tree.nodes.get_mut(&2) {
        *s = scale;
    }
    tree
}

fn extruded(label: &str, height: f64, extrusion: f64) -> Tree {
    Tree {
        nodes: [
            (1, text(label, height, TextAlignment::Left)),
            (
                2,
                Op::LinearExtrude {
                    child: 1,
                    height: extrusion,
                    center: false,
                    twist: 0.0,
                    scale: [1.0, 1.0],
                    slices: 0,
                },
            ),
        ]
        .into_iter()
        .collect(),
        root: 2,
    }
}

#[test]
fn text_is_a_flat_shape_the_size_it_was_asked_for() {
    let evaluation = realize(&one(text("Hi", 10.0, TextAlignment::Left)));
    assert!(!evaluation.mesh.triangles.is_empty());
    assert_eq!(evaluation.fidelity.as_str(), "analytic");
    assert!(evaluation.degradations.is_empty());
    let (min, max) = bounds(&evaluation.mesh);
    assert!(
        min[2].abs() < 1e-6 && max[2].abs() < 1e-6,
        "text is not flat: {min:?} {max:?}"
    );
    assert!(
        (6.0..8.0).contains(&(max[1] - min[1])),
        "a 10 mm font gave {} mm of cap height",
        max[1] - min[1]
    );
}

#[test]
fn extruded_text_is_closed_and_its_volume_is_its_ink_area_times_the_height() {
    let flat = realize(&one(text("Hi", 10.0, TextAlignment::Left))).mesh;
    let inches = area(&flat);
    for extrusion in [2.0, 4.0] {
        let solid = realize(&extruded("Hi", 10.0, extrusion)).mesh;
        assert!(is_closed(&solid), "extruded text is not closed");
        let volume = signed_volume(&solid);
        assert!(
            (volume - inches * extrusion).abs() < inches * extrusion * 0.01,
            "volume {volume} against ink area {inches} times {extrusion}"
        );
    }
}

#[test]
fn a_counter_leaves_a_hole_in_the_face() {
    let ring = realize(&one(text("o", 10.0, TextAlignment::Left))).mesh;
    let stem = realize(&one(text("l", 10.0, TextAlignment::Left))).mesh;
    let filled = area(&ring) / box_area(&ring);
    let solid = area(&stem) / box_area(&stem);
    assert!(solid > 0.8, "l should fill its box, it fills {solid}");
    assert!(
        filled < 0.8,
        "o should lose its counter, it keeps {filled} of its box"
    );
}

#[test]
fn alignment_moves_text_along_x_without_resizing_it() {
    let left = realize(&one(text("Hi", 10.0, TextAlignment::Left))).mesh;
    let centered = realize(&one(text("Hi", 10.0, TextAlignment::Center))).mesh;
    let right = realize(&one(text("Hi", 10.0, TextAlignment::Right))).mesh;
    let (min, max) = bounds(&left);
    let width = max[0] - min[0];
    let height = max[1] - min[1];
    let shift = |mesh: &Mesh| bounds(mesh).0[0] - min[0];
    assert!(
        shift(&centered) < -width * 0.25,
        "centred shifted {}",
        shift(&centered)
    );
    assert!(
        shift(&right) < -width * 0.6,
        "right shifted {}",
        shift(&right)
    );
    for (name, mesh) in [("centered", &centered), ("right", &right)] {
        let (aligned_min, aligned_max) = bounds(mesh);
        assert!(
            (aligned_max[0] - aligned_min[0] - width).abs() < 1e-6,
            "{name} changed the width"
        );
        assert!(
            (aligned_max[1] - aligned_min[1] - height).abs() < 1e-6,
            "{name} changed the height"
        );
    }
}

#[test]
fn an_unknown_font_and_an_unimplemented_parameter_are_refused_by_name() {
    let mut wrong_font = text("Hi", 10.0, TextAlignment::Left);
    if let Op::Text2D { font, .. } = &mut wrong_font {
        *font = "Liberation Sans".to_string();
    }
    let error =
        kernel_host::realize_with(Backend::Occt, &one(wrong_font), Tessellation { deg: 5.0 })
            .expect_err("an unknown font is refused");
    let message = error.to_string();
    assert!(
        message.contains("Liberation Sans") && message.contains("Noto Sans"),
        "{message}"
    );

    let mut spaced = text("Hi", 10.0, TextAlignment::Left);
    if let Op::Text2D { letter_spacing, .. } = &mut spaced {
        *letter_spacing = Some(1.5);
    }
    let error = kernel_host::realize_with(Backend::Occt, &one(spaced), Tessellation { deg: 5.0 })
        .expect_err("letter spacing is refused");
    assert!(error.to_string().contains("letter_spacing"), "{error}");
}

#[test]
fn a_rotated_frame_is_refused_naming_both_directions() {
    let mut rotated = text("Hi", 10.0, TextAlignment::Left);
    if let Op::Text2D { x_dir, y_dir, .. } = &mut rotated {
        *x_dir = [0.0, 1.0, 0.0];
        *y_dir = [-1.0, 0.0, 0.0];
    }
    let error = kernel_host::realize_with(Backend::Occt, &one(rotated), Tessellation { deg: 5.0 })
        .expect_err("a rotated frame is refused");
    let message = error.to_string();
    assert!(
        message.contains("x_dir") && message.contains("y_dir"),
        "{message}"
    );
}

#[test]
fn line_spacing_is_refused_by_name() {
    let mut spaced = text("Hi", 10.0, TextAlignment::Left);
    if let Op::Text2D { line_spacing, .. } = &mut spaced {
        *line_spacing = Some(2.0);
    }
    let error = kernel_host::realize_with(Backend::Occt, &one(spaced), Tessellation { deg: 5.0 })
        .expect_err("line spacing is refused");
    assert!(error.to_string().contains("line_spacing"), "{error}");
}

#[test]
fn a_non_positive_height_is_refused_by_name() {
    for height in [0.0, -3.0] {
        let error = kernel_host::realize_with(
            Backend::Occt,
            &one(text("Hi", height, TextAlignment::Left)),
            Tessellation { deg: 5.0 },
        )
        .expect_err("a non-positive height is refused");
        assert!(error.to_string().contains("height"), "{error}");
    }
}

#[test]
fn a_string_with_no_ink_is_an_error_rather_than_an_empty_mesh() {
    let error = kernel_host::realize_with(
        Backend::Occt,
        &one(text("   ", 10.0, TextAlignment::Left)),
        Tessellation { deg: 5.0 },
    )
    .expect_err("whitespace is refused");
    let message = error.to_string();
    assert!(message.contains("no geometry"), "{message}");
    assert!(
        message.contains("\"   \""),
        "the message names the string: {message}"
    );
}

#[cfg(feature = "vcad")]
#[test]
fn the_vcad_backend_refuses_text_by_name() {
    let error = kernel_host::realize_with(
        Backend::Vcad,
        &one(text("Hi", 10.0, TextAlignment::Left)),
        Tessellation { deg: 5.0 },
    )
    .expect_err("vcad has no text");
    let message = error.to_string();
    assert!(message.contains("text"), "{message}");
    assert!(message.contains("--backend occt"), "{message}");
}

#[test]
fn a_scaled_extrusion_lofts_the_glyph_compound_to_a_frustum() {
    let plain = realize(&extruded("o", 10.0, 4.0));
    let scaled = realize(&extruded_scaled("o", 10.0, 4.0, [2.0, 2.0]));
    assert!(
        is_closed(&scaled.mesh),
        "the loft over a glyph compound left the solid open"
    );
    let ratio = signed_volume(&scaled.mesh) / signed_volume(&plain.mesh);
    assert!(
        (ratio - 7.0 / 3.0).abs() < 0.02,
        "scaling the top by 2 gave {ratio} times the volume of {}, not the 7/3 a frustum owes",
        signed_volume(&plain.mesh)
    );
    let (plain_min, plain_max) = bounds(&plain.mesh);
    let (scaled_min, scaled_max) = bounds(&scaled.mesh);
    assert!(
        (scaled_max[0] / plain_max[0] - 2.0).abs() < 0.01,
        "scaling the top by 2 put the far edge at {} instead of twice {}",
        scaled_max[0],
        plain_max[0]
    );
    assert!(
        (scaled_min[0] - plain_min[0]).abs() < 1e-6,
        "scaling the top by 2 moved the bottom edge from {} to {}",
        plain_min[0],
        scaled_min[0]
    );
    assert!(
        (scaled_max[2] - scaled_min[2] - (plain_max[2] - plain_min[2])).abs() < 1e-6,
        "scaling the section changed the extrusion height"
    );
}
