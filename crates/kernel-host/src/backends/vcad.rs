use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use vcad_kernel::vcad_kernel_tessellate::TriangleMesh;
use vcad_kernel::{BooleanOp, Solid};

use crate::geometry::{Mesh, NodeId, Op, Tessellation, Tree};
use crate::kernel::{Degradation, Evaluation, Fidelity, Kernel};

pub struct Vcad;

impl Kernel for Vcad {
    fn realize(&self, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
        let mut memo: HashMap<NodeId, Solid> = HashMap::new();
        let solid = eval(tree, tree.root, &mut memo)?;

        let degradations = solid
            .degradations()
            .iter()
            .map(|e| Degradation {
                op: e.op.clone(),
                node: e.node.clone(),
                kind: e.kind.as_str().to_string(),
                wrong_geometry: e.kind.is_wrong_geometry(),
                message: e.kind.to_string(),
            })
            .collect();

        let mesh = to_mesh(&solid.to_mesh(segments_for(tessellation.deg)));

        Ok(Evaluation {
            mesh,
            fidelity: Fidelity::from_protocol_str(solid.fidelity().as_str()),
            why_not_brep: solid.why_not_brep(),
            degradations,
        })
    }
}

fn eval(tree: &Tree, id: NodeId, memo: &mut HashMap<NodeId, Solid>) -> Result<Solid> {
    if let Some(solid) = memo.get(&id) {
        return Ok(solid.clone());
    }
    let op = tree
        .nodes
        .get(&id)
        .with_context(|| format!("node {id} is referenced but not defined"))?;

    let mut solid = match op {
        Op::Cube { size } => Solid::cube(size[0], size[1], size[2]),
        Op::Cylinder {
            radius,
            height,
            segments,
        } => Solid::cylinder(*radius, *height, segments_or_default(*segments)),
        Op::Sphere { radius, segments } => Solid::sphere(*radius, segments_or_default(*segments)),
        Op::Cone {
            radius_bottom,
            radius_top,
            height,
            segments,
        } => {
            let segments = segments_or_default(*segments);
            if radius_top > radius_bottom {
                Solid::cone(*radius_top, *radius_bottom, *height, segments)
                    .rotate(180.0, 0.0, 0.0)
                    .translate(0.0, 0.0, *height)
            } else {
                Solid::cone(*radius_bottom, *radius_top, *height, segments)
            }
        }
        Op::Torus {
            major_radius,
            minor_radius,
            segments,
        } => Solid::torus(*major_radius, *minor_radius, segments_or_default(*segments)),
        Op::Union { left, right } => boolean(tree, *left, *right, BooleanOp::Union, memo)?,
        Op::Difference { left, right } => {
            boolean(tree, *left, *right, BooleanOp::Difference, memo)?
        }
        Op::Intersection { left, right } => {
            boolean(tree, *left, *right, BooleanOp::Intersection, memo)?
        }
        Op::Translate { child, offset } => {
            eval(tree, *child, memo)?.translate(offset[0], offset[1], offset[2])
        }
        Op::Rotate { child, angles } => {
            eval(tree, *child, memo)?.rotate(angles[0], angles[1], angles[2])
        }
        Op::Scale { child, factor } => {
            eval(tree, *child, memo)?.scale(factor[0], factor[1], factor[2])
        }
        Op::Mirror {
            child,
            plane_origin,
            plane_normal,
        } => eval(tree, *child, memo)?.mirror(*plane_origin, *plane_normal),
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
        | Op::StepImport { .. } => {
            return Err(anyhow!(
                "the vcad backend has no implementation for 2D geometry, text, extrusion, offset, resize, projection, hull, sweep, loft, polyhedron or step import; this op needs the OpenCascade backend: run kernel-host with --backend occt, and see --backends for whether this build has it"
            ));
        }
    };
    solid.attribute_to(format!("node {id}"));
    memo.insert(id, solid.clone());
    Ok(solid)
}

fn boolean(
    tree: &Tree,
    left: NodeId,
    right: NodeId,
    op: BooleanOp,
    memo: &mut HashMap<NodeId, Solid>,
) -> Result<Solid> {
    let a = eval(tree, left, memo)?;
    let b = eval(tree, right, memo)?;
    let (solid, _event) = a
        .try_boolean_reported(&b, op)
        .map_err(|e| anyhow!("{} failed: {e}", op_name(op)))?;
    Ok(solid)
}

fn op_name(op: BooleanOp) -> &'static str {
    match op {
        BooleanOp::Union => "union",
        BooleanOp::Difference => "difference",
        BooleanOp::Intersection => "intersection",
    }
}

fn segments_or_default(segments: u32) -> u32 {
    if segments == 0 {
        32
    } else {
        segments.max(3)
    }
}

fn to_mesh(tm: &TriangleMesh) -> Mesh {
    let vertices = tm
        .vertices
        .chunks_exact(3)
        .map(|c| [c[0] as f64, c[1] as f64, c[2] as f64])
        .collect();
    let triangles = tm
        .indices
        .chunks_exact(3)
        .map(|c| [c[0], c[1], c[2]])
        .collect();
    Mesh {
        vertices,
        triangles,
    }
}

fn segments_for(deg: f64) -> u32 {
    if deg <= 0.0 {
        64
    } else {
        (360.0 / deg).ceil().clamp(6.0, 512.0) as u32
    }
}
