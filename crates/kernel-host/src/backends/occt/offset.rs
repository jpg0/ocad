use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn offset_2d(
    _shape: &ffi::topo_ds::TopoDS_Shape,
    _delta: f64,
    _segments: u32,
) -> Result<Shape> {
    bail!("the OCCT backend does not implement offset() yet")
}
