//! `kernel-host` — the Kernel side of the Engine↔Kernel boundary (ADR-0001/0002).
//!
//! It realizes a [Geometry tree](crate::geometry::Node) against the vcad B-rep
//! kernel and returns a [Mesh](crate::geometry::Mesh). The boundary is
//! data-only (ADR-0002): nothing but serializable values crosses it, so the
//! same functions serve both the one-shot spike binary and, later, a long-lived
//! framed protocol.
//!
//! [`crate::realize`] is the whole spike; [`crate::stl`] is a small writer that
//! proves the mesh is well-formed enough to serialize without vcad's export
//! crate.

pub mod geometry;
pub mod realize;
pub mod stl;
