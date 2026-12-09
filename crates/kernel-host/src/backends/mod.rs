#[cfg(feature = "occt")]
pub mod occt;

use anyhow::Result;

use crate::geometry::{Tessellation, Tree};
use crate::kernel::{Degradation, Evaluation, Kernel};

#[cfg(not(feature = "occt"))]
compile_error!("kernel-host needs a kernel backend: enable the `occt` feature");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Occt,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Occt => "occt",
        }
    }

    pub fn parse(value: &str) -> Option<Backend> {
        match value {
            "occt" | "opencascade" => Some(Backend::Occt),
            _ => None,
        }
    }
}

pub fn available() -> Vec<Backend> {
    [
        #[cfg(feature = "occt")]
        Backend::Occt,
    ]
    .to_vec()
}

pub fn default_backend() -> Backend {
    Backend::Occt
}

#[cfg(feature = "occt")]
pub fn text_metrics_module() -> Result<String> {
    occt::text::metrics_module()
}

pub fn realize(backend: Backend, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
    match backend {
        Backend::Occt => realize_occt(tree, tessellation),
    }
}

#[cfg(feature = "occt")]
fn realize_occt(tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
    occt::Occt.realize(tree, tessellation)
}

#[cfg(not(feature = "occt"))]
fn realize_occt(_tree: &Tree, _tessellation: Tessellation) -> Result<Evaluation> {
    Err(anyhow::anyhow!(
        "this kernel-host was built without the occt backend"
    ))
}

pub fn export_step(backend: Backend, tree: &Tree, path: &str) -> Result<Vec<Degradation>> {
    match backend {
        Backend::Occt => export_step_occt(tree, path),
    }
}

#[cfg(feature = "occt")]
fn export_step_occt(tree: &Tree, path: &str) -> Result<Vec<Degradation>> {
    occt::Occt.export_step(tree, path)
}

#[cfg(not(feature = "occt"))]
fn export_step_occt(_tree: &Tree, _path: &str) -> Result<Vec<Degradation>> {
    Err(anyhow::anyhow!(
        "this kernel-host was built without the occt backend"
    ))
}
