//! The Geometry tree — the value a Model evaluates to, and the only thing that
//! crosses the Engine→Kernel boundary (ADR-0002, `docs/geometry-tree.md`).
//!
//! Spike shape. Serialized as JSON so the boundary is data-only and the Kernel
//! stays stateless: no handles, no lifetimes, nothing to leak.

use serde::{Deserialize, Serialize};

/// A Geometry tree node. Internally tagged so every payload is a JSON object and
/// the tagged union round-trips cleanly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Node {
    Cube {
        /// x, y, z extents.
        size: [f64; 3],
    },
    Cylinder {
        radius: f64,
        /// Axis is +Z; the solid is centred on the origin.
        height: f64,
    },
    Sphere {
        radius: f64,
    },
    Union {
        of: Vec<Node>,
    },
    Intersection {
        of: Vec<Node>,
    },
    Difference {
        base: Box<Node>,
        subtract: Vec<Node>,
    },
    Translate {
        by: [f64; 3],
        child: Box<Node>,
    },
    Rotate {
        /// Euler angles in degrees.
        deg: [f64; 3],
        child: Box<Node>,
    },
    Scale {
        by: [f64; 3],
        child: Box<Node>,
    },
}

/// A Kernel request: a whole tree plus per-request tessellation quality, which
/// is never part of the tree (`CONTEXT.md`, *Tessellation quality*).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub tree: Node,
    #[serde(default)]
    pub tessellation: Tessellation,
}

/// How finely the Kernel approximates curved surfaces. Preview and export ask
/// for different values.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Tessellation {
    /// Angular tolerance in degrees.
    pub deg: f64,
}

impl Default for Tessellation {
    fn default() -> Self {
        // 15° is a sane preview default; export will ask for finer.
        Self { deg: 15.0 }
    }
}

/// A triangle mesh: the Kernel's answer, ready for preview or export.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}
