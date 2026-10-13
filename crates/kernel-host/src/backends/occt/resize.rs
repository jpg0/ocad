use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn resize(
    _shape: &ffi::topo_ds::TopoDS_Shape,
    _size: [f64; 3],
    _auto: [bool; 3],
) -> Result<Shape> {
    bail!("the OCCT backend does not implement resize() yet")
}
