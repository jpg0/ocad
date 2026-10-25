use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::mesh::{bounds, signed_volume};
use crate::model::Renderer;
use crate::tools::{bounds_json, common};

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let evaluation = &rendered.evaluation;
    let mesh = &evaluation.mesh;
    let stl = match args.get("out").and_then(Value::as_str) {
        Some(path) => {
            let bytes = kernel_host::stl::binary_stl(mesh);
            std::fs::write(path, bytes)
                .map_err(|error| anyhow::anyhow!("writing {path}: {error}"))?;
            Some(path.to_string())
        }
        None => None,
    };

    Ok(json!({
        "ok": !mesh.triangles.is_empty(),
        "model": spec.label,
        "language": spec.language.name(),
        "backend": backend.name(),
        "triangles": mesh.triangles.len(),
        "vertices": mesh.vertices.len(),
        "bounds": bounds_json(bounds(mesh)),
        "volume": signed_volume(mesh).abs(),
        "fidelity": evaluation.fidelity.as_str(),
        "why_not_brep": &evaluation.why_not_brep,
        "degradations": &evaluation.degradations,
        "warnings": rendered.warnings,
        "cached": rendered.cache_hit,
        "elapsed_ms": (rendered.elapsed_ms * 10.0).round() / 10.0,
        "stl": stl
    }))
}
