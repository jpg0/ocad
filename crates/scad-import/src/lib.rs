pub mod ast;
mod builtins;
pub mod diag;
pub mod dsl;
pub mod eval;
pub mod lexer;
pub mod parser;
pub mod shape;
pub mod tree;
pub mod value;

use std::path::Path;

pub use diag::{Diag, Phase};
pub use eval::Imported;
pub use shape::Shape;

pub fn import(source: &str, base_dir: impl AsRef<Path>) -> Result<Imported, Diag> {
    let program = parser::parse(source)?;
    eval::Evaluator::new(base_dir.as_ref().to_path_buf()).run(&program)
}

pub fn import_file(path: impl AsRef<Path>) -> Result<Imported, Diag> {
    let path = path.as_ref();
    let text = std::fs::read_to_string(path).map_err(|e| {
        Diag::eval(
            ast::Pos::default(),
            format!("cannot read {}: {e}", path.display()),
        )
    })?;
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    import(&text, base)
}

pub fn import_to_json(source: &str, base_dir: impl AsRef<Path>, deg: f64) -> Result<String, Diag> {
    Ok(tree::to_json(&import(source, base_dir)?.shape, deg))
}

pub fn import_to_dsl(source: &str, base_dir: impl AsRef<Path>) -> Result<String, Diag> {
    Ok(dsl::to_dsl(&import(source, base_dir)?.shape))
}

pub fn to_stl(shape: &Shape, deg: f64) -> anyhow::Result<Vec<u8>> {
    use anyhow::bail;
    let request = tree::to_request(shape, deg);
    let evaluation = kernel_host::realize::realize(&request.tree)?;
    let mesh = kernel_host::realize::to_mesh(
        &evaluation
            .solid
            .to_mesh(kernel_host::realize::segments_for(deg)),
    );
    if mesh.triangles.is_empty() {
        bail!("the Kernel produced an empty mesh");
    }
    Ok(kernel_host::stl::binary_stl(&mesh))
}
