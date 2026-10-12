use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type NodeId = u64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tree {
    pub nodes: BTreeMap<NodeId, Op>,
    pub root: NodeId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Op {
    Cube {
        size: [f64; 3],
    },
    Cylinder {
        radius: f64,
        height: f64,
        #[serde(default)]
        segments: u32,
    },
    Sphere {
        radius: f64,
        #[serde(default)]
        segments: u32,
    },
    Cone {
        radius_bottom: f64,
        radius_top: f64,
        height: f64,
        #[serde(default)]
        segments: u32,
    },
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
    Rotate {
        child: NodeId,
        angles: [f64; 3],
    },
    Scale {
        child: NodeId,
        factor: [f64; 3],
    },
    Mirror {
        child: NodeId,
        plane_origin: [f64; 3],
        plane_normal: [f64; 3],
    },
}

impl Op {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub tree: Tree,
    #[serde(default)]
    pub tessellation: Tessellation,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Tessellation {
    pub deg: f64,
}

impl Default for Tessellation {
    fn default() -> Self {
        Self { deg: 15.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}
