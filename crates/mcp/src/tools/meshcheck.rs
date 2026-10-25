use anyhow::Result;
use serde_json::{json, Map, Value};

use crate::mesh::manifold;
use crate::model::Renderer;
use crate::tools::{common, integer};

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<Value> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let list = integer(args, "list", 10)?;
    let report = manifold::check(&rendered.evaluation.mesh, list);
    let clean = report.watertight
        && report.winding_consistent
        && report.open_edges == 0
        && report.non_manifold_edges == 0
        && report.bodies == 1;

    let mut value = serde_json::to_value(&report)?;
    if let Some(object) = value.as_object_mut() {
        object.insert("model".into(), json!(spec.label));
        object.insert("backend".into(), json!(backend.name()));
        object.insert("clean".into(), json!(clean));
        object.insert("warnings".into(), json!(rendered.warnings));
    }
    Ok(value)
}
