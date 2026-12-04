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
    Square {
        size: [f64; 2],
        center: bool,
    },
    Circle {
        radius: f64,
        segments: u32,
    },
    Polygon {
        points: Vec<[f64; 2]>,
    },
    Text2D {
        origin: [f64; 3],
        x_dir: [f64; 3],
        y_dir: [f64; 3],
        text: String,
        font: String,
        height: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        letter_spacing: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_spacing: Option<f64>,
        #[serde(default)]
        alignment: TextAlignment,
        #[serde(default)]
        vertical_alignment: VerticalAlignment,
    },
    LinearExtrude {
        child: NodeId,
        height: f64,
        center: bool,
        twist: f64,
        scale: [f64; 2],
        slices: u32,
    },
    RotateExtrude {
        child: NodeId,
        angle: f64,
        segments: u32,
    },
    Offset {
        child: NodeId,
        delta: f64,
        segments: u32,
        #[serde(default)]
        join: OffsetJoin,
    },
    Resize {
        child: NodeId,
        size: [f64; 3],
        auto: [bool; 3],
    },
    Projection {
        child: NodeId,
        cut: bool,
    },
    Hull {
        child: NodeId,
    },
    EdgeBlend {
        child: NodeId,
        treatments: Vec<EdgeTreatment>,
        trimcorners: bool,
    },
    Affine {
        child: NodeId,
        matrix: [f64; 12],
    },
    Sweep {
        profile: Profile2D,
        spine: SweepSpine,
        closed: bool,
        caps: SweepCap,
    },
    Polyhedron {
        points: Vec<[f64; 3]>,
        faces: Vec<Vec<u32>>,
    },
    Loft {
        profile: Profile2D,
        layers: Vec<LoftLayer>,
        #[serde(default)]
        join: OffsetJoin,
        caps: bool,
        #[serde(default)]
        smooth: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bottom: Option<LoftRim>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top: Option<LoftRim>,
    },
    StepImport {
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Profile2D {
    Points(Vec<[f64; 2]>),
    Node(NodeId),
}

impl From<Vec<[f64; 2]>> for Profile2D {
    fn from(points: Vec<[f64; 2]>) -> Self {
        Self::Points(points)
    }
}

impl From<NodeId> for Profile2D {
    fn from(node: NodeId) -> Self {
        Self::Node(node)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SweepSpine {
    Points(Vec<[f64; 3]>),
    Curve(SpineCurve),
}

impl From<Vec<[f64; 3]>> for SweepSpine {
    fn from(points: Vec<[f64; 3]>) -> Self {
        Self::Points(points)
    }
}

impl From<SpineCurve> for SweepSpine {
    fn from(curve: SpineCurve) -> Self {
        Self::Curve(curve)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SpineCurve {
    Polyline {
        points: Vec<[f64; 3]>,
    },
    BSpline {
        points: Vec<[f64; 3]>,
    },
    Arc {
        start: [f64; 3],
        mid: [f64; 3],
        end: [f64; 3],
    },
    Circle {
        center: [f64; 3],
        normal: [f64; 3],
        radius: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoftRim {
    Fillet { radius: f64 },
    Chamfer { width: f64, height: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LoftLayer {
    pub delta: f64,
    pub z: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OffsetJoin {
    Round,
    #[default]
    Sharp,
    Chamfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlignment {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VerticalAlignment {
    #[default]
    Bottom,
    Center,
    Top,
    TopFirstLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EdgeKind {
    Fillet,
    Chamfer,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EdgeTreatment {
    pub edges: EdgeSet,
    pub kind: EdgeKind,
    pub size: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EdgeSet(pub [[bool; 4]; 3]);

impl EdgeSet {
    pub const ALL: EdgeSet = EdgeSet([[true; 4]; 3]);
    pub const NONE: EdgeSet = EdgeSet([[false; 4]; 3]);

    pub fn rows(self) -> [[bool; 4]; 3] {
        self.0
    }

    pub fn is_all(self) -> bool {
        self.0.iter().all(|row| row.iter().all(|edge| *edge))
    }

    pub fn is_none(self) -> bool {
        self.0.iter().all(|row| row.iter().all(|edge| !*edge))
    }

    pub fn get(self, axis: usize, index: usize) -> bool {
        self.0[axis][index]
    }

    pub fn with(self, axis: usize, index: usize) -> EdgeSet {
        let mut rows = self.0;
        rows[axis][index] = true;
        EdgeSet(rows)
    }

    pub fn union(self, other: EdgeSet) -> EdgeSet {
        let mut rows = self.0;
        for (axis, row) in rows.iter_mut().enumerate() {
            for (index, edge) in row.iter_mut().enumerate() {
                *edge |= other.0[axis][index];
            }
        }
        EdgeSet(rows)
    }

    pub fn difference(self, other: EdgeSet) -> EdgeSet {
        let mut rows = self.0;
        for (axis, row) in rows.iter_mut().enumerate() {
            for (index, edge) in row.iter_mut().enumerate() {
                *edge &= !other.0[axis][index];
            }
        }
        EdgeSet(rows)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SweepCap {
    None,
    Flat,
    Rounded(f64),
}

#[cfg(feature = "vcad")]
impl Op {
    pub fn to_csg_op(&self) -> Option<vcad_ir::CsgOp> {
        use vcad_ir::{CsgOp, Vec3};
        let op = match self {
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
            Op::Square { .. }
            | Op::Circle { .. }
            | Op::Polygon { .. }
            | Op::Text2D { .. }
            | Op::LinearExtrude { .. }
            | Op::RotateExtrude { .. }
            | Op::Offset { .. }
            | Op::Resize { .. }
            | Op::Projection { .. }
            | Op::Hull { .. }
            | Op::EdgeBlend { .. }
            | Op::Affine { .. }
            | Op::Sweep { .. }
            | Op::Loft { .. }
            | Op::Polyhedron { .. }
            | Op::StepImport { .. } => return None,
        };
        Some(op)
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
