use anyhow::{bail, Context, Result};
use kernel_host::backends::{self, Backend};
use kernel_host::geometry::Request;
use kernel_host::kernel::Evaluation;
use kernel_host::stl;
use std::io::Read;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.iter().any(|arg| arg == "--backends") {
        println!(
            "{}",
            serde_json::json!({
                "backends": backends::available().iter().map(|b| b.name()).collect::<Vec<_>>(),
                "default": backends::default_backend().name(),
            })
        );
        return Ok(());
    }

    let mut out_path: Option<String> = None;
    let mut backend = backends::default_backend();
    let mut step = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--backend" => {
                let value = args.next().context("--backend needs a value")?;
                backend = Backend::parse(&value)
                    .with_context(|| format!("unknown backend {value:?}; try --backends"))?;
            }
            "--step" => {
                step = true;
            }
            path => out_path = Some(path.to_string()),
        }
    }

    let out_path = out_path.unwrap_or_else(|| {
        if step {
            "out.step".to_string()
        } else {
            "out.stl".to_string()
        }
    });

    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .context("reading request JSON from stdin")?;
    let request: Request = serde_json::from_str(&input).context("parsing request JSON")?;

    if step {
        let degradations = kernel_host::export_step(backend, &request.tree, &out_path)?;
        println!(
            "{}",
            serde_json::json!({
                "ok": true,
                "backend": backend.name(),
                "triangles": 0,
                "step": out_path,
                "fidelity": "analytic",
                "why_not_brep": serde_json::Value::Null,
                "degradations": degradations,
            })
        );
        return Ok(());
    }

    let Evaluation {
        mesh,
        fidelity,
        why_not_brep,
        degradations,
    } = kernel_host::realize_with(backend, &request.tree, request.tessellation)?;

    if mesh.triangles.is_empty() {
        bail!("kernel produced an empty mesh");
    }

    std::fs::write(&out_path, stl::binary_stl(&mesh))
        .with_context(|| format!("writing STL to {out_path}"))?;

    println!(
        "{}",
        serde_json::json!({
            "ok": true,
            "backend": backend.name(),
            "vertices": mesh.vertices.len(),
            "triangles": mesh.triangles.len(),
            "stl": out_path,
            "fidelity": fidelity.as_str(),
            "why_not_brep": why_not_brep,
            "degradations": degradations,
        })
    );
    Ok(())
}
