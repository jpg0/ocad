use anyhow::{bail, Result};
use cxx::UniquePtr;
use opencascade_sys as ffi;

use super::text::BUNDLED_FONT;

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
        self.builder
            .pin_mut()
            .advance_x(character as u32, next as u32)
    }

    fn build(&mut self, text: &str) -> Result<()> {
        if !self.builder.pin_mut().perform(text) {
            bail!("the bundled font produced no geometry for {text:?}");
        }
        Ok(())
    }

    fn build_aligned(&mut self, text: &str, horizontal: u8, vertical: u8) -> bool {
        self.builder
            .pin_mut()
            .perform_aligned(text, horizontal, vertical)
    }
}

#[test]
fn the_bundled_font_loads_and_reports_latin_metrics() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.ascender() > 0.0, "ascender {}", font.ascender());
    assert!(font.descender() < 0.0, "descender {}", font.descender());
    assert!(
        font.line_spacing() > 0.0,
        "line spacing {}",
        font.line_spacing()
    );
    assert!(
        font.advance_x('W', 'o') > font.advance_x('i', 'o'),
        "W {} should be wider than i {}",
        font.advance_x('W', 'o'),
        font.advance_x('i', 'o')
    );
}

#[test]
fn the_metrics_scale_linearly_with_the_height() {
    let mut ten = TextFont::bundled(10.0).expect("the bundled font loads");
    let mut twenty = TextFont::bundled(20.0).expect("the bundled font loads");
    for (name, one, two) in [
        ("ascender", ten.ascender(), twenty.ascender()),
        ("descender", ten.descender(), twenty.descender()),
        ("line spacing", ten.line_spacing(), twenty.line_spacing()),
        (
            "advance",
            ten.advance_x('W', 'o'),
            twenty.advance_x('W', 'o'),
        ),
    ] {
        assert!(
            (two - 2.0 * one).abs() < 1e-9 * one.abs().max(1.0),
            "{name} at 10 mm is {one} and at 20 mm is {two}, not twice"
        );
    }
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
fn a_missing_font_and_empty_bytes_are_refused() {
    let mut empty = ffi::text::OcvTextBuilder_new();
    assert!(!empty.pin_mut().perform("A"));

    let mut builder = ffi::text::OcvTextBuilder_new();
    assert!(!builder.pin_mut().init_font(&[], 10.0));
}

#[test]
fn a_string_with_an_interior_null_is_refused() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.build("A\0B").is_err());
}

#[test]
fn an_alignment_code_outside_the_occt_enums_is_refused() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    for (horizontal, vertical) in [(3, 0), (4, 0), (0, 4), (0, 255), (255, 255)] {
        assert!(
            !font.build_aligned("A", horizontal, vertical),
            "horizontal {horizontal} and vertical {vertical} were accepted"
        );
    }
    for (horizontal, vertical) in [(0, 0), (1, 0), (2, 0), (0, 1), (0, 2), (0, 3)] {
        assert!(
            font.build_aligned("A", horizontal, vertical),
            "horizontal {horizontal} and vertical {vertical} were refused"
        );
    }
}

#[test]
fn a_string_with_no_ink_is_refused_rather_than_returned_empty() {
    let mut font = TextFont::bundled(10.0).expect("the bundled font loads");
    assert!(font.build("   ").is_err());
}

#[test]
fn the_bridge_never_consults_a_system_fallback_font() {
    let mut builder = ffi::text::OcvTextBuilder_new();
    assert!(builder.pin_mut().init_font(BUNDLED_FONT, 10.0));
    assert!(
        !builder.uses_unicode_subset_fallback(),
        "the installed font would look for a missing glyph in a system font"
    );
}
