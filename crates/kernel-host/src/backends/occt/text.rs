use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, translated, Shape};
use crate::geometry::TextAlignment;

pub const BUNDLED_FONT_NAME: &str = "Noto Sans";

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

pub(crate) fn text_2d(
    frame: Frame,
    label: &str,
    font: &str,
    height: f64,
    letter_spacing: Option<f64>,
    line_spacing: Option<f64>,
    alignment: TextAlignment,
) -> Result<Shape> {
    if !height.is_finite() || height <= 0.0 {
        bail!("Text2D needs a positive height, got {height}");
    }
    if letter_spacing.is_some() {
        bail!("the OCCT backend does not implement Text2D letter_spacing yet");
    }
    if line_spacing.is_some() {
        bail!("the OCCT backend does not implement Text2D line_spacing yet");
    }
    let bytes = font_bytes(font)?;
    let mut builder = ffi::text::OcvTextBuilder_new();
    if !builder.pin_mut().init_font(bytes, height) || !builder.is_ready() {
        bail!("the {font:?} font did not load at {height} mm");
    }
    let built = match alignment {
        TextAlignment::Left => builder.pin_mut().perform(label),
        TextAlignment::Center => builder.pin_mut().perform_centered(label),
        TextAlignment::Right => builder.pin_mut().perform_right(label),
    };
    if !built {
        bail!("the {font:?} font produced no geometry for {label:?}");
    }
    place(builder.shape(), frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::occt::{bounding_box, face_count};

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
            None,
            None,
            TextAlignment::Left,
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
}
