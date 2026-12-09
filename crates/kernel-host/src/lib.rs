pub mod backends;
pub mod fonts;
pub mod geometry;
pub mod kernel;
pub mod stl;

use anyhow::Result;

pub use backends::{available as available_backends, default_backend, Backend};

pub fn realize(
    tree: &geometry::Tree,
    tessellation: geometry::Tessellation,
) -> Result<kernel::Evaluation> {
    backends::realize(backends::default_backend(), tree, tessellation)
}

pub fn realize_with(
    backend: Backend,
    tree: &geometry::Tree,
    tessellation: geometry::Tessellation,
) -> Result<kernel::Evaluation> {
    backends::realize(backend, tree, tessellation)
}

pub fn export_step(
    backend: Backend,
    tree: &geometry::Tree,
    path: &str,
) -> Result<Vec<kernel::Degradation>> {
    backends::export_step(backend, tree, path)
}
