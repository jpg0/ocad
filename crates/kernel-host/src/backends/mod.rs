#[cfg(feature = "occt")]
pub mod occt;
#[cfg(feature = "vcad")]
pub mod vcad;

use anyhow::Result;

use crate::geometry::{Tessellation, Tree};
use crate::kernel::{Evaluation, Kernel};

#[cfg(not(any(feature = "occt", feature = "vcad")))]
compile_error!("kernel-host needs a kernel backend: enable the `vcad` or `occt` feature");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Vcad,
    Occt,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Vcad => "vcad",
            Backend::Occt => "occt",
        }
    }

    pub fn parse(value: &str) -> Option<Backend> {
        match value {
            "vcad" => Some(Backend::Vcad),
            "occt" | "opencascade" => Some(Backend::Occt),
            _ => None,
        }
    }
}

pub fn available() -> Vec<Backend> {
    [
        #[cfg(feature = "vcad")]
        Backend::Vcad,
        #[cfg(feature = "occt")]
        Backend::Occt,
    ]
    .to_vec()
}

pub fn default_backend() -> Backend {
    #[cfg(feature = "occt")]
    let backend = Backend::Occt;
    #[cfg(all(feature = "vcad", not(feature = "occt")))]
    let backend = Backend::Vcad;
    backend
}

#[cfg(feature = "occt")]
pub fn text_metrics_module() -> Result<String> {
    occt::text::metrics_module()
}

pub fn realize(backend: Backend, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
    match backend {
        Backend::Vcad => realize_vcad(tree, tessellation),
        Backend::Occt => realize_occt(tree, tessellation),
    }
}

#[cfg(feature = "vcad")]
fn realize_vcad(tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
    vcad::Vcad.realize(tree, tessellation)
}

#[cfg(not(feature = "vcad"))]
fn realize_vcad(_tree: &Tree, _tessellation: Tessellation) -> Result<Evaluation> {
    Err(anyhow::anyhow!(
        "this kernel-host was built without the vcad backend"
    ))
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
