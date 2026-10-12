//! The Geometry tree — a **declared subset** of vcad-ir's `CsgOp` vocabulary in
//! the same flat, `NodeId`-keyed DAG shape (ADR-0005).
//!
//! We do not re-export `vcad_ir::Document`: it also carries materials,
//! assemblies, ECAD and timelines, which are not "a shape", and adopting it
//! whole would make every upstream variant our protocol change. Instead the
//! node vocabulary and semantics are the *same* as `CsgOp`, with the mapping in
//! [`Op::to_csg_op`] kept mechanical and test-covered.
//!
//! Differences from `vcad-ir` are serialization details only: we spell a vector
//! as `[x, y, z]` rather than `{x, y, z}`.
//!
//! Ops that read external data (`StepImport`, `MeshImport`, `PartInstance`) are
//! excluded by construction: their result is not a pure function of the
//! serialized tree, so it could not be content-addressed (ADR-0005).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A node identifier. Same type as `vcad_ir::NodeId`.
pub type NodeId = u64;

/// A Geometry tree: a flat map of nodes plus the id of the root.
///
/// A `BTreeMap` (not `HashMap`) so node order is deterministic — the same tree
/// always serializes the same way, which is what content-addressing needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub nodes: BTreeMap<NodeId, Op>,
    pub root: NodeId,
}

/// One operation. `#[serde(tag = "type")]` and PascalCase names mirror
/// `vcad_ir::CsgOp` exactly, so a tree reads as `{"type": "Cube", ...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Op {
    /// Axis-aligned box with its corner at the origin, extending to `size`.
    /// (vcad semantics; the Engine lowers a centred `cube` to this plus a
    /// `Translate`, per ADR-0006.)
    Cube {
        size: [f64; 3],
    },
    /// Cylinder along +Z, base on the XY plane at `z = 0`, to `z = height`.
    Cylinder {
        radius: f64,
        height: f64,
        /// Circular segments; 0 means auto (the Kernel picks).
        #[serde(default)]
        segments: u32,
    },
    /// Sphere centred at the origin.
    Sphere {
        radius: f64,
        #[serde(default)]
        segments: u32,
    },
    /// Frustum along +Z, base at `z = 0`. `radius_top = 0` is a point.
    Cone {
        radius_bottom: f64,
        radius_top: f64,
        height: f64,
        #[serde(default)]
        segments: u32,
    },
    /// Torus centred at the origin, axis along +Z.
    Torus {
        major_radius: f64,
        minor_radius: f64,
        #[serde(default)]
        segments: u32,
    },
    Union {
        left: NodeId,
        right: NodeId,
    },
    Difference {
        left: NodeId,
        right: NodeId,
    },
    Intersection {
        left: NodeId,
        right: NodeId,
    },
    Translate {
        child: NodeId,
        offset: [f64; 3],
    },
    /// Euler angles in degrees, applied X then Y then Z.
    Rotate {
        child: NodeId,
        angles: [f64; 3],
    },
    Scale {
        child: NodeId,
        factor: [f64; 3],
    },
    /// Reflection across a plane through `plane_origin` with normal
    /// `plane_normal` (need not be unit).
    Mirror {
        child: NodeId,
        plane_origin: [f64; 3],
        plane_normal: [f64; 3],
    },
}

impl Op {
    /// Map this op onto the real `vcad_ir::CsgOp`. This is the declared subset
    /// made concrete: the mapping exists so the vocabulary can't drift, and is
    /// covered by a test.
    ///
    /// `to_csg_op` panics only on a size that the DSL cannot produce; a
    /// malformed tree is rejected earlier, at the boundary.
    pub fn to_csg_op(&self) -> vcad_ir::CsgOp {
        use vcad_ir::{CsgOp, Vec3};
        match self {
            Op::Cube { size } => CsgOp::Cube {
                size: Vec3::new(size[0], size[1], size[2]),
            },
            Op::Cylinder {
                radius,
                height,
                segments,
            } => CsgOp::Cylinder {
                radius: *radius,
                height: *height,
                segments: *segments,
            },
            Op::Sphere { radius, segments } => CsgOp::Sphere {
                radius: *radius,
                segments: *segments,
            },
            Op::Cone {
                radius_bottom,
                radius_top,
                height,
                segments,
            } => CsgOp::Cone {
                radius_bottom: *radius_bottom,
                radius_top: *radius_top,
                height: *height,
                segments: *segments,
            },
            Op::Torus {
                major_radius,
                minor_radius,
                segments,
            } => CsgOp::Torus {
                major_radius: *major_radius,
                minor_radius: *minor_radius,
                segments: *segments,
            },
            Op::Union { left, right } => CsgOp::Union {
                left: *left,
                right: *right,
            },
            Op::Difference { left, right } => CsgOp::Difference {
                left: *left,
                right: *right,
            },
            Op::Intersection { left, right } => CsgOp::Intersection {
                left: *left,
                right: *right,
            },
            Op::Translate { child, offset } => CsgOp::Translate {
                child: *child,
                offset: Vec3::new(offset[0], offset[1], offset[2]),
            },
            Op::Rotate { child, angles } => CsgOp::Rotate {
                child: *child,
                angles: Vec3::new(angles[0], angles[1], angles[2]),
            },
            Op::Scale { child, factor } => CsgOp::Scale {
                child: *child,
                factor: Vec3::new(factor[0], factor[1], factor[2]),
            },
            Op::Mirror {
                child,
                plane_origin,
                plane_normal,
            } => CsgOp::Mirror {
                child: *child,
                plane_origin: Vec3::new(plane_origin[0], plane_origin[1], plane_origin[2]),
                plane_normal: Vec3::new(plane_normal[0], plane_normal[1], plane_normal[2]),
            },
        }
    }
}

/// A Kernel request: a whole tree plus per-request tessellation quality, which
/// is never part of the tree (`CONTEXT.md`, *Tessellation quality*).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub tree: Tree,
    #[serde(default)]
    pub tessellation: Tessellation,
}

/// How finely the Kernel approximates curved surfaces.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Tessellation {
    /// Angular tolerance in degrees.
    pub deg: f64,
}

impl Default for Tessellation {
    fn default() -> Self {
        Self { deg: 15.0 }
    }
}

/// A triangle mesh: the geometry half of the Kernel's answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}
