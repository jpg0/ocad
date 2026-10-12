use anyhow::{bail, Context, Result};
use kernel_host::geometry::Request;
use kernel_host::{realize, stl};
use std::io::Read;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let out_path = args.get(1).map(String::as_str).unwrap_or("out.stl");

    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("reading request JSON from stdin")?;
    let request: Request = serde_json::from_str(&input).context("parsing request JSON")?;

    let evaluation = realize::realize(&request.tree)?;
    let mesh = realize::to_mesh(
        &evaluation
            .solid
            .to_mesh(realize::segments_for(request.tessellation.deg)),
    );

    if mesh.triangles.is_empty() {
        bail!("kernel produced an empty mesh");
    }

    std::fs::write(out_path, stl::binary_stl(&mesh))
        .with_context(|| format!("writing STL to {out_path}"))?;

    println!(
        "{}",
        serde_json::json!({
            "ok": true,
            "vertices": mesh.vertices.len(),
            "triangles": mesh.triangles.len(),
            "stl": out_path,
            "fidelity": evaluation.fidelity(),
            "why_not_brep": evaluation.why_not_brep(),
            "degradations": evaluation.degradations,
        })
    );
    Ok(())
}
