use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{json, Map, Value};

use crate::image;
use crate::model::Renderer;
use crate::silhouette::{self, View};
use crate::tools::{common, number, RenderedImage, ToolResult};

const MAX_CELLS: usize = 16_000_000;

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<ToolResult> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let views = views(args)?;
    let pitch = pitch(args)?;
    let out_dir = out_dir(args)?;
    let stem = stem(&spec.label);

    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir)?;
    }

    let mut entries = Vec::with_capacity(views.len());
    let mut images = Vec::with_capacity(views.len());

    for view in views {
        let (width, height) = silhouette::dimensions(&rendered.evaluation.mesh, view, pitch);
        if width.saturating_mul(height) > MAX_CELLS {
            bail!(
                "a {pitch} mm grid is {width} x {height} cells, more than {MAX_CELLS}; use a larger pitch"
            );
        }
        let grid = silhouette::silhouette(&rendered.evaluation.mesh, view, pitch);
        let bytes = image::png(grid.width, grid.height, &grid.cells);
        let mut entry = json!({
            "view": view.name(),
            "horizontal": view.horizontal(),
            "vertical": view.vertical(),
            "pitch": grid.pitch,
            "grid": { "width": grid.width, "height": grid.height },
            "filled": grid.filled,
            "area_mm2": grid.area_mm2(),
            "bounds": { "min": grid.bounds.0, "max": grid.bounds.1 },
            "png": { "width": grid.width, "height": grid.height }
        });

        if let Some(dir) = &out_dir {
            let path = dir.join(format!("{stem}_{}.png", view.name()));
            std::fs::write(&path, &bytes)?;
            entry["png_file"] = json!(path.display().to_string());
        }

        images.push(RenderedImage {
            mime: "image/png",
            data: bytes,
        });
        entries.push(entry);
    }

    let value = json!({
        "model": spec.label,
        "backend": backend.name(),
        "views": entries
    });

    Ok(ToolResult { value, images })
}

fn views(args: &Map<String, Value>) -> Result<Vec<View>> {
    let default = || vec![View::Top, View::Front, View::End];
    let items = match args.get("views") {
        None | Some(Value::Null) => return Ok(default()),
        Some(value) => value
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("views must be an array of strings"))?,
    };
    if items.is_empty() {
        return Ok(default());
    }
    let mut views = Vec::with_capacity(items.len());
    for item in items {
        let name = item
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("views must be an array of strings"))?;
        let view = View::parse(name)
            .ok_or_else(|| anyhow::anyhow!("unknown view {name:?}; use top, front or end"))?;
        if !views.contains(&view) {
            views.push(view);
        }
    }
    Ok(views)
}

fn pitch(args: &Map<String, Value>) -> Result<f64> {
    let value = number(args, "pitch", 1.0)?;
    if !value.is_finite() || value <= 0.0 || value > 100.0 {
        bail!("pitch must be greater than 0 and at most 100 mm");
    }
    Ok(value)
}

fn out_dir(args: &Map<String, Value>) -> Result<Option<PathBuf>> {
    match args.get("out_dir") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let path = value
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("out_dir must be a string"))?;
            Ok(Some(PathBuf::from(path)))
        }
    }
}

fn stem(label: &str) -> String {
    let base = match label.rsplit_once('.') {
        Some((head, _)) if !head.is_empty() => head,
        _ => label,
    };
    let mut sanitized = String::with_capacity(base.len());
    for character in base.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            sanitized.push(character);
        } else {
            sanitized.push('_');
        }
    }
    if sanitized.is_empty() {
        "model".to_string()
    } else {
        sanitized
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    #[test]
    fn views_default_when_absent_or_empty() {
        assert_eq!(views(&Map::new()).unwrap(), vec![View::Top, View::Front, View::End]);
        let empty = object(&[("views", json!([]))]);
        assert_eq!(views(&empty).unwrap(), vec![View::Top, View::Front, View::End]);
    }

    #[test]
    fn views_drop_duplicates_preserving_order() {
        let args = object(&[("views", json!(["end", "top", "end"]))]);
        assert_eq!(views(&args).unwrap(), vec![View::End, View::Top]);
    }

    #[test]
    fn views_reject_unknown_names() {
        let args = object(&[("views", json!(["right"]))]);
        assert!(views(&args).unwrap_err().to_string().contains("unknown view"));
    }

    #[test]
    fn views_reject_non_strings() {
        let args = object(&[("views", json!([1]))]);
        assert!(views(&args).unwrap_err().to_string().contains("array of strings"));
    }

    #[test]
    fn pitch_defaults_to_one_millimetre() {
        assert_eq!(pitch(&Map::new()).unwrap(), 1.0);
    }

    #[test]
    fn pitch_must_be_positive_and_bounded() {
        for value in [0.0, -1.0, 101.0] {
            let args = object(&[("pitch", json!(value))]);
            assert!(pitch(&args).is_err(), "{value} should be rejected");
        }
        let args = object(&[("pitch", json!(2.5))]);
        assert_eq!(pitch(&args).unwrap(), 2.5);
    }

    #[test]
    fn stem_drops_the_last_extension() {
        assert_eq!(stem("snap-clip.ml"), "snap-clip");
        assert_eq!(stem("plate.v2.scad"), "plate.v2");
        assert_eq!(stem("model"), "model");
    }

    #[test]
    fn stem_keeps_safe_characters() {
        assert_eq!(stem("snap clip.ml"), "snap_clip");
        assert_eq!(stem(".ocad"), ".ocad");
    }
}
