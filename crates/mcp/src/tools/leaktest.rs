use anyhow::Result;
use kernel_host::geometry::Mesh;
use serde_json::{json, Map, Value};

use crate::mesh::{bounds, voxel};
use crate::model::Renderer;
use crate::tools::{common, integer, number};

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, _) = common(renderer, args)?;
    let pitch = number(args, "pitch", 0.5)?;
    let max_cells = integer(args, "max_cells", 64_000_000)?;
    let limit = integer(args, "limit", 12)?;
    let seed = seed_from_args(args)?;
    let mut value = analysis(&rendered.evaluation.mesh, pitch, max_cells, seed, limit)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("model".into(), json!(spec.label));
        object.insert("warnings".into(), json!(rendered.warnings));
    }
    Ok(value)
}

pub fn seed_from_args(args: &Map<String, Value>) -> Result<Option<[f64; 3]>> {
    match args.get("seed") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let values = value
                .as_array()
                .filter(|values| values.len() == 3)
                .ok_or_else(|| anyhow::anyhow!("seed must be [x, y, z]"))?;
            let mut seed = [0.0; 3];
            for axis in 0..3 {
                seed[axis] = values[axis]
                    .as_f64()
                    .ok_or_else(|| anyhow::anyhow!("seed must be three numbers"))?;
            }
            Ok(Some(seed))
        }
    }
}

pub fn analysis(
    mesh: &Mesh,
    pitch: f64,
    max_cells: usize,
    seed: Option<[f64; 3]>,
    limit: usize,
) -> Result<Value> {
    let grid = voxel::rasterize(mesh, pitch, max_cells)?;
    let outside = voxel::outside_air(&grid);
    let voids = voxel::voids(&grid, &outside);
    let void_volume: f64 = voids.iter().map(|v| v.volume).sum();
    let spill = match seed {
        Some(seed) => Some(voxel::spill(&grid, seed)?),
        None => None,
    };

    Ok(json!({
        "pitch": pitch,
        "grid": {
            "dims": grid.dims,
            "cells": grid.cells(),
            "origin": grid.origin,
            "bounds": bounds(mesh).map(|(lo, hi)| json!({ "min": lo, "max": hi }))
        },
        "voids": {
            "count": voids.len(),
            "volume": void_volume,
            "items": voids.iter().take(limit).collect::<Vec<_>>()
        },
        "spill": spill,
        "note": "a gap narrower than one voxel can read as closed; the answer is only as fine as `pitch`"
    }))
}
