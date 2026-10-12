//! Realizing a Geometry tree against the vcad kernel (ADR-0001).

use anyhow::{Context, Result};
use vcad_kernel::vcad_kernel_tessellate::TriangleMesh;
use vcad_kernel::Solid;

use crate::geometry::{Mesh, Node};

/// Realize a Geometry tree into a vcad `Solid`.
///
/// Uses vcad's *infallible* boolean methods, which silently degrade on a kernel
/// error (mesh-CSG for union; "return the target unchanged" for difference and
/// intersection). Surfacing that degradation is a known gap — see
/// `docs/research/spike-1-kernel-boundary.md`.
pub fn realize(node: &Node) -> Result<Solid> {
    Ok(match node {
        Node::Cube { size } => Solid::cube(size[0], size[1], size[2]),
        // vcad's own default segment count; quality is reapplied at tessellation.
        Node::Cylinder { radius, height } => Solid::cylinder(*radius, *height, 64),
        Node::Sphere { radius } => Solid::sphere(*radius, 64),
        Node::Union { of } => {
            let (first, rest) = of.split_first().context("union needs at least one child")?;
            let mut acc = realize(first)?;
            for n in rest {
                acc = acc.union(&realize(n)?);
            }
            acc
        }
        Node::Intersection { of } => {
            let (first, rest) = of
                .split_first()
                .context("intersection needs at least one child")?;
            let mut acc = realize(first)?;
            for n in rest {
                acc = acc.intersection(&realize(n)?);
            }
            acc
        }
        Node::Difference { base, subtract } => {
            let mut acc = realize(base)?;
            for n in subtract {
                acc = acc.difference(&realize(n)?);
            }
            acc
        }
        Node::Translate { by, child } => realize(child)?.translate(by[0], by[1], by[2]),
        Node::Rotate { deg, child } => realize(child)?.rotate(deg[0], deg[1], deg[2]),
        Node::Scale { by, child } => realize(child)?.scale(by[0], by[1], by[2]),
    })
}

/// Unflatten vcad's `TriangleMesh` (flat `f32` positions, flat `u32` indices)
/// into the protocol's `Mesh` (`[f64; 3]` vertices, `[u32; 3]` triangles).
pub fn to_mesh(tm: &TriangleMesh) -> Mesh {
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

/// Map a per-request angular tolerance to vcad's `segments` parameter. vcad's
/// facade tessellates by segment count, not angle; ADR-0002's *Tessellation
/// quality* requires the choice to stay per-request, which it does.
pub fn segments_for(deg: f64) -> u32 {
    if deg <= 0.0 {
        64
    } else {
        (360.0 / deg).ceil().clamp(6.0, 512.0) as u32
    }
}
