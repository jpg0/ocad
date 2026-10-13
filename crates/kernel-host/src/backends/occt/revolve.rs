use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn rotate_extrude(
    _shape: &ffi::topo_ds::TopoDS_Shape,
    _angle: f64,
    _segments: u32,
) -> Result<Shape> {
    bail!("the OCCT backend does not implement rotate_extrude() yet")
}
