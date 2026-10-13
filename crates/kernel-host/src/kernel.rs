use anyhow::Result;
use serde::Serialize;

use crate::geometry::{Mesh, Tessellation, Tree};

pub trait Kernel {
    fn realize(&self, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation>;
}

#[derive(Debug, Clone)]
pub struct Evaluation {
    pub mesh: Mesh,
    pub fidelity: Fidelity,
    pub why_not_brep: Option<String>,
    pub degradations: Vec<Degradation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    Analytic,
    TriangleSoup,
    MeshOnly,
    Empty,
}

impl Fidelity {
    pub fn as_str(self) -> &'static str {
        match self {
            Fidelity::Analytic => "analytic",
            Fidelity::TriangleSoup => "triangle-soup",
            Fidelity::MeshOnly => "mesh-only",
            Fidelity::Empty => "empty",
        }
    }

    pub fn from_protocol_str(value: &str) -> Fidelity {
        match value {
            "analytic" => Fidelity::Analytic,
            "triangle-soup" => Fidelity::TriangleSoup,
            "mesh-only" => Fidelity::MeshOnly,
            _ => Fidelity::Empty,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Degradation {
    pub op: String,
    pub node: Option<String>,
    pub kind: String,
    pub wrong_geometry: bool,
    pub message: String,
}
