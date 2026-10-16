use anyhow::{bail, Result};
use cxx::UniquePtr;
use opencascade_sys as ffi;

use super::{bounding_box, clone_shape, face_count, Shape};

const BUNDLED_FONT: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/NotoSans-Regular.ttf"));

struct TextFont {
    builder: UniquePtr<ffi::text::OcvTextBuilder>,
}

impl TextFont {
    fn bundled(height: f64) -> Result<TextFont> {
        let mut builder = ffi::text::OcvTextBuilder_new();
        if !builder.pin_mut().init_font(BUNDLED_FONT, height) || !builder.is_ready() {
            bail!("the bundled font did not load at {height} mm");
        }
        Ok(TextFont { builder })
    }

    fn ascender(&self) -> f64 {
        self.builder.ascender()
    }

    fn descender(&self) -> f64 {
        self.builder.descender()
    }

    fn line_spacing(&self) -> f64 {
        self.builder.line_spacing()
    }

    fn advance_x(&mut self, character: char, next: char) -> f64 {
        self.builder.pin_mut().advance_x(character as u32, next as u32)
    }

    fn build(&mut self, text: &str) -> Result<Shape> {
        if !self.builder.pin_mut().perform(text) {
            bail!("the bundled font produced no geometry for {text:?}");
        }
        Ok(clone_shape(self.builder.shape()))
    }
}

fn height_of(shape: &Shape) -> f64 {
    let (lo, hi) = bounding_box(shape).expect("a built glyph has a bounding box");
    hi[1] - lo[1]
}

fn wire_count(shape: &Shape) -> usize {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_WIRE);
    let mut wires = 0;
    while explorer.More() {
        wires += 1;
        explorer.pin_mut().Next();
    }
    wires
}

#[test]
fn the_bundled_font_loads_and_reports_latin_metrics() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.ascender() > 0.0, "ascender {}", font.ascender());
    assert!(font.descender() < 0.0, "descender {}", font.descender());
    assert!(font.line_spacing() > 0.0, "line spacing {}", font.line_spacing());
    assert!(
        font.advance_x('W', 'o') > font.advance_x('i', 'o'),
        "W {} should be wider than i {}",
        font.advance_x('W', 'o'),
        font.advance_x('i', 'o')
    );
}

#[test]
fn a_glyph_becomes_one_face_of_about_the_requested_size() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    let shape = font.build("H").expect("H builds");
    assert_eq!(face_count(&shape), 1);
    assert_eq!(wire_count(&shape), 1);
    let height = height_of(&shape);
    assert!(
        (6.0..8.0).contains(&height),
        "H is {height} mm tall in a 10 mm font; a cap height outside that would mean the \
         font units are being scaled wrongly"
    );
}

#[test]
fn a_glyph_with_a_counter_keeps_its_hole() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    let shape = font.build("o").expect("o builds");
    assert_eq!(face_count(&shape), 1);
    assert_eq!(wire_count(&shape), 2);
}

#[test]
fn a_string_becomes_a_compound_and_scales_with_the_size() {
    let mut five = TextFont::bundled(5.0).expect("the bundled font loads");
    let mut ten = TextFont::bundled(10.0).expect("the bundled font loads");
    let small = height_of(&five.build("Hi").expect("Hi builds"));
    let large = height_of(&ten.build("Hi").expect("Hi builds"));
    assert!((large - 2.0 * small).abs() < small * 0.01, "{small} then {large}");
    assert!(
        large < 5.0 * height_of(&ten.build("W").expect("W builds")),
        "a two-glyph string should not be several times the height of one glyph"
    );
}

#[test]
fn a_missing_font_and_empty_bytes_are_refused() {
    let mut empty = ffi::text::OcvTextBuilder_new();
    assert!(!empty.pin_mut().perform("A"));

    let mut builder = ffi::text::OcvTextBuilder_new();
    assert!(!builder.pin_mut().init_font(&[], 10.0));
}

#[test]
fn a_builder_without_a_font_is_unready_and_reports_no_metrics() {
    let builder = ffi::text::OcvTextBuilder_new();
    assert!(!builder.is_ready());
    assert_eq!(builder.ascender(), 0.0);
    assert_eq!(builder.descender(), 0.0);
    assert_eq!(builder.line_spacing(), 0.0);
    assert_eq!(builder.scale(), 0.0);
}

#[test]
fn a_string_with_an_interior_null_is_refused() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.build("A\0B").is_err());
}

#[test]
fn a_string_with_no_ink_is_refused_rather_than_returned_empty() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.build("   ").is_err());
}
