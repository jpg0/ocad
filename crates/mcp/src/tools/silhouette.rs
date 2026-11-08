use std::path::PathBuf;

use anyhow::{bail, Result};
use serde_json::{json, Map, Value};

use crate::image;
use crate::model::Renderer;
use crate::silhouette::{self, Camera};
use crate::tools::{common, RenderedImage, ToolResult};

const MAX_CELLS: usize = 16_000_000;

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<ToolResult> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let cameras = cameras(args)?;
    let pitch = pitch(args)?;
    let out_dir = out_dir(args)?;
    let stem = stem(&spec.label);

    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir)?;
    }

    let mut entries = Vec::with_capacity(cameras.len());
    let mut images = Vec::with_capacity(cameras.len());
    let mut used = Vec::new();

    for camera in cameras {
        let (width, height) =
            silhouette::dimensions(&rendered.evaluation.mesh, &camera, pitch);
        if width.saturating_mul(height) > MAX_CELLS {
            bail!(
                "a {pitch} mm grid is {width} x {height} cells, more than {MAX_CELLS}; use a larger pitch"
            );
        }
        let grid = silhouette::silhouette(&rendered.evaluation.mesh, &camera, pitch);
        let bytes = image::png(grid.width, grid.height, &grid.cells);
        let mut entry = json!({
            "view": camera.name,
            "eye": camera.eye,
            "right": camera.right,
            "up": camera.up,
            "pitch": grid.pitch,
            "grid": { "width": grid.width, "height": grid.height },
            "filled": grid.filled,
            "area_mm2": grid.area_mm2(),
            "bounds": { "min": grid.bounds.0, "max": grid.bounds.1 },
            "png": { "width": grid.width, "height": grid.height }
        });
        if let Some(horizontal) = camera.horizontal {
            entry["horizontal"] = json!(horizontal);
        }
        if let Some(vertical) = camera.vertical {
            entry["vertical"] = json!(vertical);
        }

        if let Some(dir) = &out_dir {
            let tag = unique_tag(&camera.name, &mut used);
            let path = dir.join(format!("{stem}_{tag}.png"));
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

fn cameras(args: &Map<String, Value>) -> Result<Vec<Camera>> {
    let items = match args.get("views") {
        None | Some(Value::Null) => return Ok(defaults()),
        Some(value) => value
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("views must be an array of strings or objects"))?,
    };
    if items.is_empty() {
        return Ok(defaults());
    }
    let mut cameras = Vec::with_capacity(items.len());
    for item in items {
        let camera = camera(item)?;
        if !cameras.contains(&camera) {
            cameras.push(camera);
        }
    }
    Ok(cameras)
}

fn defaults() -> Vec<Camera> {
    ["top", "front", "end"]
        .iter()
        .filter_map(|name| Camera::named(name))
        .collect()
}

fn camera(value: &Value) -> Result<Camera> {
    if let Some(name) = value.as_str() {
        return Camera::named(name)
            .ok_or_else(|| anyhow::anyhow!("unknown view {name:?}; use top, front, end or an object with `eye`"));
    }
    let object = value
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("each view must be a string or an object with `eye`"))?;
    let eye = vector(object.get("eye"))
        .ok_or_else(|| anyhow::anyhow!("a view object needs `eye` as three numbers"))?;
    let up = match object.get("up") {
        None | Some(Value::Null) => None,
        Some(_) => Some(
            vector(object.get("up"))
                .ok_or_else(|| anyhow::anyhow!("`up` must be three numbers"))?,
        ),
    };
    let name = match object.get("name") {
        None | Some(Value::Null) => "custom".to_string(),
        Some(value) => value
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("`name` must be a string"))?
            .to_string(),
    };
    Camera::arbitrary(name, eye, up)
        .ok_or_else(|| anyhow::anyhow!("`eye` must be non-zero and not parallel to `up`"))
}

fn vector(value: Option<&Value>) -> Option<[f64; 3]> {
    let values = value?.as_array()?;
    if values.len() != 3 {
        return None;
    }
    Some([
        values[0].as_f64()?,
        values[1].as_f64()?,
        values[2].as_f64()?,
    ])
}

fn pitch(args: &Map<String, Value>) -> Result<f64> {
    let value = match args.get("pitch") {
        None | Some(Value::Null) => bail!("pitch is required: the grid cell size in millimetres"),
        Some(value) => value
            .as_f64()
            .ok_or_else(|| anyhow::anyhow!("pitch must be a number"))?,
    };
    if !value.is_finite() || value <= 0.0 {
        bail!("pitch must be greater than 0");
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

fn sanitize(text: &str, fallback: &str) -> String {
    let mut sanitized = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            sanitized.push(character);
        } else {
            sanitized.push('_');
        }
    }
    if sanitized.is_empty() {
        fallback.to_string()
    } else {
        sanitized
    }
}

fn stem(label: &str) -> String {
    let base = match label.rsplit_once('.') {
        Some((head, _)) if !head.is_empty() => head,
        _ => label,
    };
    sanitize(base, "model")
}

fn unique_tag(name: &str, used: &mut Vec<String>) -> String {
    let base = sanitize(name, "view");
    let mut tag = base.clone();
    let mut suffix = 2;
    while used.contains(&tag) {
        tag = format!("{base}_{suffix}");
        suffix += 1;
    }
    used.push(tag.clone());
    tag
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::length;

    fn object(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect()
    }

    #[test]
    fn views_default_when_absent_or_empty() {
        let names = |cameras: Vec<Camera>| {
            cameras
                .iter()
                .map(|camera| camera.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(cameras(&Map::new()).unwrap()),
            vec!["top", "front", "end"]
        );
        let empty = object(&[("views", json!([]))]);
        assert_eq!(names(cameras(&empty).unwrap()), vec!["top", "front", "end"]);
    }

    #[test]
    fn views_drop_duplicates_preserving_order() {
        let args = object(&[("views", json!(["end", "top", "end"]))]);
        let names: Vec<String> = cameras(&args)
            .unwrap()
            .into_iter()
            .map(|camera| camera.name)
            .collect();
        assert_eq!(names, vec!["end", "top"]);
    }

    #[test]
    fn views_accept_arbitrary_eyes() {
        let args = object(&[(
            "views",
            json!([{ "eye": [1, 1, 0], "up": [0, 0, 1], "name": "diagonal" }]),
        )]);
        let cameras = cameras(&args).unwrap();
        assert_eq!(cameras.len(), 1);
        assert_eq!(cameras[0].name, "diagonal");
        assert!((length(cameras[0].eye) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn views_reject_unknown_names() {
        let args = object(&[("views", json!(["right"]))]);
        assert!(cameras(&args).unwrap_err().to_string().contains("unknown view"));
    }

    #[test]
    fn views_reject_bad_objects() {
        for value in [
            json!([{}]),
            json!([{ "eye": [1, 0] }]),
            json!([{ "eye": [0, 0, 0] }]),
            json!([{ "eye": [0, 0, 1], "up": [0, 0, 1] }]),
            json!([{ "eye": [1, 0, 0], "name": 3 }]),
            json!([1]),
        ] {
            let args = object(&[("views", value.clone())]);
            assert!(cameras(&args).is_err(), "{value} should be rejected");
        }
    }

    #[test]
    fn pitch_is_required() {
        assert!(pitch(&Map::new()).unwrap_err().to_string().contains("required"));
    }

    #[test]
    fn pitch_accepts_sub_millimetre_and_rejects_non_positive() {
        let args = object(&[("pitch", json!(0.05))]);
        assert_eq!(pitch(&args).unwrap(), 0.05);
        for value in [0.0, -1.0] {
            let args = object(&[("pitch", json!(value))]);
            assert!(pitch(&args).is_err(), "{value} should be rejected");
        }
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
