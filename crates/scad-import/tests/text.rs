use kernel_host::geometry::{Op, TextAlignment, VerticalAlignment};
use scad_import::{dsl, import, tree, Diag, Phase};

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

fn json(src: &str) -> String {
    tree::to_json(&shape(src), 15.0)
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

fn printed(src: &str) -> String {
    dsl::to_dsl(&shape(src))
}

const OPENSCAD_SIZE_TO_EM: f64 = 100.0 / 72.0;

#[test]
fn text_is_a_text2d_at_the_frame_it_was_asked_for() {
    match root_op("text(\"hi\", size=10);") {
        Op::Text2D {
            origin,
            x_dir,
            y_dir,
            text,
            font,
            height,
            letter_spacing,
            line_spacing,
            alignment,
            vertical_alignment,
        } => {
            assert_eq!(origin, [0.0, 0.0, 0.0]);
            assert_eq!(x_dir, [1.0, 0.0, 0.0]);
            assert_eq!(y_dir, [0.0, 1.0, 0.0]);
            assert_eq!(text, "hi");
            assert_eq!(font, "Noto Sans");
            assert_eq!(height, 10.0 * OPENSCAD_SIZE_TO_EM);
            assert_eq!(letter_spacing, None);
            assert_eq!(line_spacing, None);
            assert_eq!(alignment, TextAlignment::Left);
            assert_eq!(vertical_alignment, VerticalAlignment::Bottom);
        }
        other => panic!("expected a Text2D, got {other:?}"),
    }
}

#[test]
fn size_defaults_to_ten_and_must_be_positive() {
    for src in ["text(\"hi\");", "text(text=\"hi\", size=10);"] {
        match root_op(src) {
            Op::Text2D { height, .. } => assert_eq!(height, 10.0 * OPENSCAD_SIZE_TO_EM),
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
    }
    for src in ["text(\"hi\", size=0);", "text(\"hi\", size=-3);"] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval);
        assert!(d.message.contains("`size`"), "{src}: {}", d.message);
    }
}

#[test]
fn text_under_a_transform_is_that_transform_over_the_text() {
    match root_op("translate([1, 2]) text(\"hi\");") {
        Op::Translate { child, offset } => {
            assert_eq!(offset, [1.0, 2.0, 0.0]);
            let t = tree::to_tree(&shape("translate([1, 2]) text(\"hi\");"));
            assert!(matches!(t.nodes.get(&child), Some(Op::Text2D { .. })));
        }
        other => panic!("expected a Translate, got {other:?}"),
    }
}

#[test]
fn linear_extrude_over_text_is_a_linear_extrude_over_its_child() {
    match root_op("linear_extrude(2) text(\"hi\");") {
        Op::LinearExtrude { child, height, .. } => {
            assert_eq!(height, 2.0);
            let t = tree::to_tree(&shape("linear_extrude(2) text(\"hi\");"));
            assert!(matches!(t.nodes.get(&child), Some(Op::Text2D { .. })));
        }
        other => panic!("expected a LinearExtrude, got {other:?}"),
    }
}

#[test]
fn halign_picks_the_alignment_the_kernel_applies() {
    for (value, want) in [
        ("\"left\"", TextAlignment::Left),
        ("\"center\"", TextAlignment::Center),
        ("\"centre\"", TextAlignment::Center),
        ("\"right\"", TextAlignment::Right),
    ] {
        let src = format!("text(\"hi\", halign={value});");
        match root_op(&src) {
            Op::Text2D { alignment, .. } => assert_eq!(alignment, want, "{src}"),
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
        assert!(
            json(&src).contains(&format!(
                "\"alignment\":\"{}\"",
                match want {
                    TextAlignment::Left => "left",
                    TextAlignment::Center => "center",
                    TextAlignment::Right => "right",
                }
            )),
            "{src}: {}",
            json(&src)
        );
    }
    let d = diag("text(\"hi\", halign=\"middle\");");
    assert!(d.message.contains("`halign`"), "{}", d.message);
    assert!(d.message.contains("middle"), "{}", d.message);
}

#[test]
fn valign_picks_the_occt_frame_the_name_names() {
    for (value, want, serialized) in [
        ("\"bottom\"", VerticalAlignment::Bottom, "bottom"),
        ("\"center\"", VerticalAlignment::Center, "center"),
        ("\"centre\"", VerticalAlignment::Center, "center"),
        ("\"top\"", VerticalAlignment::Top, "top"),
        (
            "\"baseline\"",
            VerticalAlignment::TopFirstLine,
            "topfirstline",
        ),
    ] {
        let src = format!("text(\"hi\", valign={value});");
        match root_op(&src) {
            Op::Text2D {
                vertical_alignment, ..
            } => assert_eq!(vertical_alignment, want, "{src}"),
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
        assert!(
            json(&src).contains(&format!("\"vertical_alignment\":\"{serialized}\"")),
            "{src}: {}",
            json(&src)
        );
    }
    for src in ["text(\"hi\");", "text(\"hi\", valign=undef);"] {
        match root_op(src) {
            Op::Text2D {
                vertical_alignment, ..
            } => assert_eq!(vertical_alignment, VerticalAlignment::Bottom, "{src}"),
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
    }
    let d = diag("text(\"hi\", valign=\"middle\");");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`valign`"), "{}", d.message);
    assert!(d.message.contains("middle"), "{}", d.message);
}

#[test]
fn direction_language_and_script_are_refused_by_name() {
    for arg in ["direction", "language", "script"] {
        let src = format!("text(\"hi\", {arg}=\"rtl\");");
        let d = diag(&src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(
            d.message.contains(&format!("`{arg}`")),
            "{src}: {}",
            d.message
        );
        assert!(d.message.contains("shaping") || d.message.contains("writing direction"));
    }
}

#[test]
fn spacing_is_accepted_at_one_and_refused_otherwise() {
    match root_op("text(\"hi\", spacing=1);") {
        Op::Text2D { .. } => {}
        other => panic!("expected a Text2D, got {other:?}"),
    }
    for src in [
        "text(\"hi\", spacing=2);",
        "text(\"hi\", 10, \"\", \"left\", \"baseline\", 1.5);",
    ] {
        let d = diag(src);
        assert!(d.message.contains("`spacing`"), "{src}: {}", d.message);
    }
    match root_op("text(\"hi\", 10, \"\", \"left\", \"baseline\", 1);") {
        Op::Text2D { .. } => {}
        other => panic!("expected a Text2D, got {other:?}"),
    }
}

#[test]
fn a_font_we_do_not_carry_is_refused_naming_both() {
    let d = diag("text(\"hi\", font=\"Liberation Sans\");");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("Liberation Sans"), "{}", d.message);
    assert!(d.message.contains("Noto Sans"), "{}", d.message);
    for src in [
        "text(\"hi\");",
        "text(\"hi\", font=\"\");",
        "text(\"hi\", font=\"Noto Sans\");",
    ] {
        match root_op(src) {
            Op::Text2D { font, .. } => assert_eq!(font, "Noto Sans", "{src}"),
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
    }
    let d = diag("text(\"hi\", font=7);");
    assert!(d.message.contains("`font`"), "{}", d.message);
}

#[test]
fn an_empty_string_is_still_nothing() {
    match import("cube(1); text(\"\");", ".") {
        Ok(imported) => assert!(matches!(imported.shape, scad_import::Shape::Cube(_))),
        Err(e) => panic!("an empty text should import as nothing: {e}"),
    }
    let d = diag("text(\"\");");
    assert!(
        !d.message.contains("text()"),
        "an empty text is not an error about text(): {}",
        d.message
    );
}

#[test]
fn an_argument_outside_the_signature_is_refused_by_name() {
    let d = diag("text(\"hi\", kerning=true);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`kerning`"), "{}", d.message);
}

#[test]
fn a_scad_size_becomes_the_em_openscads_hundred_dpi_bug_produces() {
    for size in [1.0, 8.0, 10.0, 72.0] {
        let src = format!("text(\"hi\", size={size});");
        match root_op(&src) {
            Op::Text2D { height, .. } => {
                assert_eq!(height, size * OPENSCAD_SIZE_TO_EM, "{src}");
            }
            other => panic!("{src}: expected a Text2D, got {other:?}"),
        }
    }
    assert_eq!(
        72.0 * OPENSCAD_SIZE_TO_EM,
        100.0,
        "OpenSCAD's own words: a specified size of 72 yields an em size of 100"
    );
}

#[test]
fn the_dsl_prints_text_and_text3d() {
    assert_eq!(
        printed("text(\"hi\", size=10);"),
        format!(
            "(text ~font:\"Noto Sans\" ~text:\"hi\" ~anchor:(dir [left; front]) ~size:{} ())",
            10.0 * OPENSCAD_SIZE_TO_EM
        )
    );
    assert_eq!(
        printed("linear_extrude(2) text(\"hi\");"),
        format!(
            "(text3d ~font:\"Noto Sans\" ~text:\"hi\" ~center:false \
             ~anchor:(dir [left; front; bottom]) ~size:{} ~height:2.0 ())",
            10.0 * OPENSCAD_SIZE_TO_EM
        )
    );
    assert_eq!(
        printed("linear_extrude(2, center=true) text(\"hi\");"),
        format!(
            "(text3d ~font:\"Noto Sans\" ~text:\"hi\" ~center:true \
             ~anchor:(dir [left; front]) ~size:{} ~height:2.0 ())",
            10.0 * OPENSCAD_SIZE_TO_EM
        )
    );
    for src in ["text(\"hi\");", "linear_extrude(2) text(\"hi\");"] {
        assert!(!printed(src).contains("failwith"), "{}", printed(src));
    }
}

#[test]
fn an_extrusion_that_is_not_a_plain_slab_keeps_the_plain_form() {
    let src = "linear_extrude(2, scale=[2, 2]) text(\"hi\");";
    let printed = printed(src);
    assert!(printed.contains("(linear_extrude "), "{printed}");
    assert!(!printed.contains("text3d"), "{printed}");
    assert!(printed.contains("(text "), "{printed}");
}

#[test]
fn the_dsl_says_so_when_a_text_is_not_left_aligned() {
    for (value, named) in [("center", "center"), ("right", "right")] {
        let src = format!("text(\"hi\", halign=\"{value}\");");
        let printed = printed(&src);
        assert!(printed.contains("failwith"), "{src} -> {printed}");
        assert!(printed.contains(named), "{src} -> {printed}");
        assert!(!printed.contains("(text "), "{src} -> {printed}");
    }
}

#[test]
fn the_dsl_says_so_when_a_text_is_not_on_the_default_vertical_frame() {
    for (value, named) in [
        ("top", "top"),
        ("center", "center"),
        ("baseline", "baseline"),
    ] {
        let src = format!("text(\"hi\", valign=\"{value}\");");
        let printed = printed(&src);
        assert!(printed.contains("failwith"), "{src} -> {printed}");
        assert!(printed.contains(named), "{src} -> {printed}");
        assert!(!printed.contains("(text "), "{src} -> {printed}");
    }
    for src in [
        "text(\"hi\");",
        "text(\"hi\", valign=\"bottom\");",
        "linear_extrude(2) text(\"hi\", valign=\"bottom\");",
    ] {
        assert!(
            !printed(src).contains("failwith"),
            "{src} -> {}",
            printed(src)
        );
    }
    let src = "linear_extrude(2) text(\"hi\", valign=\"top\");";
    let printed = printed(src);
    assert!(printed.contains("failwith"), "{src} -> {printed}");
    assert!(printed.contains("(linear_extrude "), "{src} -> {printed}");
    assert!(printed.contains("top"), "{src} -> {printed}");
}

#[test]
fn a_string_is_printed_as_ocaml_escaping_it() {
    let printed = printed("text(\"a\\\"b\\\\c\\nd\");");
    assert!(
        printed.contains("~text:\"a\\\"b\\\\c\\nd\""),
        "the printed Model is not OCaml-escaped: {printed}"
    );
    assert_eq!(
        root_op("text(\"a\\\"b\\\\c\\nd\");"),
        Op::Text2D {
            origin: [0.0; 3],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            text: "a\"b\\c\nd".to_string(),
            font: "Noto Sans".to_string(),
            height: 10.0 * OPENSCAD_SIZE_TO_EM,
            letter_spacing: None,
            line_spacing: None,
            alignment: TextAlignment::Left,
            vertical_alignment: VerticalAlignment::Bottom,
        }
    );
}

fn warnings(src: &str) -> Vec<scad_import::Warning> {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .warnings
}

#[test]
fn bosl2s_text3d_lowers_to_a_centred_extrusion_over_the_text() {
    for src in [
        "include <BOSL2/std.scad>\ntext3d(\"hi\", h=10, size=8);",
        "include <BOSL2/std.scad>\ntext3d(\"hi\", height=10, size=8);",
        "include <BOSL2/std.scad>\ntext3d(\"hi\", thickness=10, size=8);",
        "include <BOSL2/std.scad>\ntext3d(\"hi\", 10, 8);",
    ] {
        match root_op(src) {
            Op::LinearExtrude {
                child,
                height,
                center,
                twist,
                scale,
                slices,
            } => {
                assert_eq!(height, 10.0, "{src}");
                assert!(center, "{src}: BOSL2 extrudes the text centred");
                assert_eq!(twist, 0.0, "{src}");
                assert_eq!(scale, [1.0, 1.0], "{src}");
                assert_eq!(slices, 0, "{src}");
                let t = tree::to_tree(&shape(src));
                match t.nodes.get(&child) {
                    Some(Op::Text2D {
                        text,
                        font,
                        height,
                        alignment,
                        vertical_alignment,
                        ..
                    }) => {
                        assert_eq!(text, "hi", "{src}");
                        assert_eq!(font, "Noto Sans", "{src}");
                        assert_eq!(*height, 8.0 * OPENSCAD_SIZE_TO_EM, "{src}");
                        assert_eq!(*alignment, TextAlignment::Left, "{src}");
                        assert_eq!(
                            *vertical_alignment,
                            VerticalAlignment::TopFirstLine,
                            "{src}"
                        );
                    }
                    other => panic!("{src}: expected a Text2D child, got {other:?}"),
                }
            }
            other => panic!("{src}: expected a LinearExtrude, got {other:?}"),
        }
    }
    for src in [
        "include <BOSL2/std.scad>\ntext3d(\"hi\");",
        "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1);",
        "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, anchor=LEFT, atype=\"baseline\", spin=0, orient=UP);",
    ] {
        match root_op(src) {
            Op::LinearExtrude { height, .. } => assert_eq!(height, 1.0, "{src}"),
            other => panic!("{src}: expected a LinearExtrude, got {other:?}"),
        }
    }
    let d = diag("include <BOSL2/std.scad>\ntext3d(\"hi\", h=10, height=10);");
    assert!(d.message.contains("`height`"), "{}", d.message);
    let d = diag("include <BOSL2/std.scad>\ntext3d(\"hi\", h=0);");
    assert!(d.message.contains("positive"), "{}", d.message);
}

#[test]
fn a_text3d_placement_the_importer_cannot_do_is_refused_by_name() {
    for (src, named) in [
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, anchor=RIGHT);",
            "`anchor`",
        ),
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, anchor=TOP);",
            "`anchor`",
        ),
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, spin=30);",
            "`spin`",
        ),
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, orient=[0, 1, 0]);",
            "`orient`",
        ),
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, atype=\"ycenter\");",
            "`atype`",
        ),
        (
            "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, center=true);",
            "`center`",
        ),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains("text3d()"), "{src}: {}", d.message);
        assert!(d.message.contains(named), "{src}: {}", d.message);
    }
    let d = diag("include <BOSL2/std.scad>\ntext3d(\"hi\", h=1) cube(1);");
    assert!(d.message.contains("children"), "{}", d.message);
    let d = diag("include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, rotate=30);");
    assert!(d.message.contains("`rotate`"), "{}", d.message);
}

#[test]
fn a_text3d_the_dsl_cannot_express_is_refused_by_name() {
    let src = "include <BOSL2/std.scad>\ntext3d(\"hi\", h=10, size=8);";
    let printed = printed(src);
    assert!(printed.contains("failwith"), "{printed}");
    assert!(printed.contains("baseline"), "{printed}");
    assert!(!printed.contains("(text3d "), "{printed}");
}

#[test]
fn a_style_only_font_draws_the_bundled_face_and_says_so() {
    let src = "text(\"hi\", font=\":style=bold\");";
    match root_op(src) {
        Op::Text2D { font, .. } => assert_eq!(font, "Noto Sans", "{src}"),
        other => panic!("{src}: expected a Text2D, got {other:?}"),
    }
    let emitted = warnings(src);
    assert_eq!(emitted.len(), 1, "{emitted:?}");
    let warning = &emitted[0];
    assert_eq!(warning.pos.line, 1, "{warning}");
    for part in [":style=bold", "bold", "not applied", "weight", "Noto Sans"] {
        assert!(
            warning.message.contains(part),
            "the warning does not mention {part:?}: {}",
            warning.message
        );
    }
    let src = "include <BOSL2/std.scad>\ntext3d(\"hi\", h=1, font=\":style=bold\");";
    match root_op(src) {
        Op::LinearExtrude { .. } => {}
        other => panic!("{src}: expected a LinearExtrude, got {other:?}"),
    }
    assert_eq!(warnings(src).len(), 1, "{:?}", warnings(src));
    assert_eq!(warnings("text(\"hi\", font=\":bold\");").len(), 1);
    assert!(warnings("text(\"hi\");").is_empty());
    assert!(warnings("text(\"hi\", font=\"\");").is_empty());
    assert!(warnings("text(\"hi\", font=\"Noto Sans\");").is_empty());
}

#[test]
fn a_font_that_names_a_family_is_still_refused_whatever_style_it_asks_for() {
    for (src, named) in [
        ("text(\"hi\", font=\"Liberation Sans\");", "Liberation Sans"),
        (
            "text(\"hi\", font=\"Liberation Sans:style=bold\");",
            "Liberation Sans:style=bold",
        ),
    ] {
        let d = diag(src);
        assert_eq!(d.phase, Phase::Eval, "{src}");
        assert!(d.message.contains(named), "{src}: {}", d.message);
        assert!(d.message.contains("Noto Sans"), "{src}: {}", d.message);
    }
}

#[test]
fn text_is_a_2d_shape_for_offset_and_rotate_extrude() {
    for src in [
        "offset(r = 1) text(\"x\", size = 10);",
        "offset(delta = 1) text(\"x\", size = 10);",
        "rotate_extrude() text(\"x\", size = 10);",
    ] {
        let op = root_op(src);
        assert!(
            matches!(op, Op::Offset { .. } | Op::RotateExtrude { .. }),
            "{src}: expected a 2D op, got {op:?}"
        );
    }
    let d = diag("offset(r = 1) cube(1);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("3D child"), "{}", d.message);
}

#[test]
fn a_projection_is_a_2d_shape_whatever_the_kernel_does_with_it() {
    let op = root_op("offset(delta = 1) projection() cube(1);");
    assert!(matches!(op, Op::Offset { .. }), "{op:?}");
    let op = root_op("rotate_extrude() projection(cut = true) cube(1);");
    assert!(matches!(op, Op::RotateExtrude { .. }), "{op:?}");
}
