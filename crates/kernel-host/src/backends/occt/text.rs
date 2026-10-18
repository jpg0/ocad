use anyhow::{bail, Result};
use cxx::UniquePtr;
use opencascade_sys as ffi;

use super::{clone_shape, translated, Shape};
use crate::geometry::{TextAlignment, VerticalAlignment};

pub use crate::fonts::BUNDLED_FONT_NAME;

pub const BUNDLED_FONT: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/NotoSans-Regular.ttf"
));

const FRAME_TOLERANCE: f64 = 1e-9;

fn font_bytes(font: &str) -> Result<&'static [u8]> {
    if font == BUNDLED_FONT_NAME {
        Ok(BUNDLED_FONT)
    } else {
        bail!("unknown font {font:?}: this Kernel has {BUNDLED_FONT_NAME:?}")
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub origin: [f64; 3],
    pub x_dir: [f64; 3],
    pub y_dir: [f64; 3],
}

pub(crate) struct Layout {
    pub letter_spacing: Option<f64>,
    pub line_spacing: Option<f64>,
    pub horizontal: TextAlignment,
    pub vertical: VerticalAlignment,
}

fn place(shape: &ffi::topo_ds::TopoDS_Shape, frame: Frame) -> Result<Shape> {
    let along_x = [1.0, 0.0, 0.0];
    let along_y = [0.0, 1.0, 0.0];
    let matches = |dir: [f64; 3], expected: [f64; 3]| {
        dir.iter()
            .zip(expected.iter())
            .all(|(a, b)| (a - b).abs() <= FRAME_TOLERANCE)
    };
    if !matches(frame.x_dir, along_x) || !matches(frame.y_dir, along_y) {
        bail!(
            "Text2D needs an x_dir of {along_x:?} and a y_dir of {along_y:?}; this Kernel does \
             not place text on another plane yet, and got x_dir {:?} and y_dir {:?}",
            frame.x_dir,
            frame.y_dir
        );
    }
    if frame.origin == [0.0, 0.0, 0.0] {
        return Ok(clone_shape(shape));
    }
    Ok(translated(shape, frame.origin))
}

fn horizontal_code(alignment: TextAlignment) -> u8 {
    match alignment {
        TextAlignment::Left => 0,
        TextAlignment::Center => 1,
        TextAlignment::Right => 2,
    }
}

fn vertical_code(alignment: VerticalAlignment) -> u8 {
    match alignment {
        VerticalAlignment::Bottom => 0,
        VerticalAlignment::Center => 1,
        VerticalAlignment::Top => 2,
        VerticalAlignment::TopFirstLine => 3,
    }
}

pub(crate) fn text_2d(
    frame: Frame,
    label: &str,
    font: &str,
    height: f64,
    layout: Layout,
) -> Result<Shape> {
    if !height.is_finite() || height <= 0.0 {
        bail!("Text2D needs a positive height, got {height}");
    }
    if layout.letter_spacing.is_some() {
        bail!("the OCCT backend does not implement Text2D letter_spacing yet");
    }
    if layout.line_spacing.is_some() {
        bail!("the OCCT backend does not implement Text2D line_spacing yet");
    }
    let bytes = font_bytes(font)?;
    let mut builder = ffi::text::OcvTextBuilder_new();
    if !builder.pin_mut().init_font(bytes, height) || !builder.is_ready() {
        bail!("the {font:?} font did not load at {height} mm");
    }
    let built = builder.pin_mut().perform_aligned(
        label,
        horizontal_code(layout.horizontal),
        vertical_code(layout.vertical),
    );
    if !built {
        bail!("the {font:?} font produced no geometry for {label:?}");
    }
    place(builder.shape(), frame)
}

pub(crate) const METRICS_FIRST_CODEPOINT: u32 = 0x20;
pub(crate) const METRICS_LAST_CODEPOINT: u32 = 0xFF;
const METRICS_HEIGHT: f64 = 4800.0;
const METRICS_QUANTISATION: f64 = 64.0;

struct Glyph {
    advance: i64,
    x_min: i64,
    y_min: i64,
    x_max: i64,
    y_max: i64,
}

fn quantised(value: f64) -> i64 {
    (value * METRICS_QUANTISATION).round() as i64
}

fn ink_min(value: f64) -> i64 {
    (value * METRICS_QUANTISATION).floor() as i64
}

fn ink_max(value: f64) -> i64 {
    (value * METRICS_QUANTISATION).ceil() as i64
}

fn builder(height: f64) -> Result<UniquePtr<ffi::text::OcvTextBuilder>> {
    let mut builder = ffi::text::OcvTextBuilder_new();
    if !builder.pin_mut().init_font(BUNDLED_FONT, height) || !builder.is_ready() {
        bail!("the bundled font did not load at {height} mm");
    }
    Ok(builder)
}

fn glyph(builder: &mut UniquePtr<ffi::text::OcvTextBuilder>, codepoint: u32) -> Result<Glyph> {
    let advance = quantised(builder.pin_mut().advance_x(codepoint, 0));
    let ink = char::from_u32(codepoint).and_then(|character| {
        let label = character.to_string();
        if !builder.pin_mut().perform(&label) {
            return None;
        }
        super::bounding_box(builder.shape())
    });
    let (x_min, y_min, x_max, y_max) = match ink {
        Some((lo, hi)) => (
            ink_min(lo[0]),
            ink_min(lo[1]),
            ink_max(hi[0]),
            ink_max(hi[1]),
        ),
        None => (0, 0, 0, 0),
    };
    Ok(Glyph {
        advance,
        x_min,
        y_min,
        x_max,
        y_max,
    })
}

pub(crate) fn metrics_module() -> Result<String> {
    let mut builder = builder(METRICS_HEIGHT)?;
    let ascender = quantised(builder.ascender());
    let descender = quantised(builder.descender());
    let line_spacing = quantised(builder.line_spacing());
    let mut glyphs = String::new();
    for codepoint in METRICS_FIRST_CODEPOINT..=METRICS_LAST_CODEPOINT {
        let glyph = glyph(&mut builder, codepoint)?;
        glyphs.push_str(&format!(
            "  ({}, {}, {}, {}, {});\n",
            glyph.advance, glyph.x_min, glyph.y_min, glyph.x_max, glyph.y_max
        ));
    }
    let quantisation = METRICS_QUANTISATION as u32;
    let resolution = METRICS_HEIGHT as u32;
    Ok(format!(
        "let font = {BUNDLED_FONT_NAME:?}\n\n\
         let first_codepoint = {METRICS_FIRST_CODEPOINT}\n\n\
         let last_codepoint = {METRICS_LAST_CODEPOINT}\n\n\
         let quantisation = {quantisation}\n\n\
         let resolution = {resolution}\n\n\
         let ascender = {ascender}\n\n\
         let descender = {descender}\n\n\
         let line_spacing = {line_spacing}\n\n\
         let glyphs = [|\n{glyphs}|]\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::occt::{bounding_box, face_count};
    use crate::geometry::VerticalAlignment;

    fn built(label: &str) -> Shape {
        text_2d(
            Frame {
                origin: [0.0; 3],
                x_dir: [1.0, 0.0, 0.0],
                y_dir: [0.0, 1.0, 0.0],
            },
            label,
            BUNDLED_FONT_NAME,
            10.0,
            Layout {
                letter_spacing: None,
                line_spacing: None,
                horizontal: TextAlignment::Left,
                vertical: VerticalAlignment::Bottom,
            },
        )
        .expect("the bundled font builds")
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
    fn text_is_a_face_per_filled_region_at_the_requested_size() {
        assert_eq!(face_count(&built("Ho")), 2);
        assert_eq!(face_count(&built("i")), 2, "a dot is a region of its own");
        let (lo, hi) = bounding_box(&built("Ho")).expect("text has a bounding box");
        assert!(
            (6.0..8.0).contains(&(hi[1] - lo[1])),
            "height {}",
            hi[1] - lo[1]
        );
    }

    #[test]
    fn a_counter_keeps_its_second_wire() {
        assert_eq!(wire_count(&built("o")), 2);
        assert_eq!(wire_count(&built("l")), 1);
    }

    #[test]
    fn a_codepoint_the_font_lacks_renders_its_notdef_glyph() {
        let absent = built("\u{4E2D}");
        let also_absent = built("\u{4E2E}");
        let present = built("A");
        assert_eq!(
            crate::backends::occt::bounding_box(&absent),
            crate::backends::occt::bounding_box(&also_absent),
            "two codepoints the font lacks should draw the same .notdef glyph"
        );
        assert_ne!(
            crate::backends::occt::bounding_box(&absent),
            crate::backends::occt::bounding_box(&present)
        );
    }

    #[test]
    fn the_generated_metrics_match_the_checked_in_module() {
        let generated = metrics_module().expect("the metrics generate");
        let checked_in = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../engine/lib/text_metrics.ml"
        ));
        assert_eq!(
            generated, checked_in,
            "engine/lib/text_metrics.ml is stale: regenerate it with cargo run -p kernel-host \
             --features occt-builtin --bin gen-text-metrics > engine/lib/text_metrics.ml"
        );
    }
}
