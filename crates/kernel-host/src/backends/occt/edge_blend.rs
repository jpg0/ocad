use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn edge_blend(
    _shape: &ffi::topo_ds::TopoDS_Shape,
    _radius: f64,
    _chamfer: bool,
) -> Result<Shape> {
    bail!("the OCCT backend does not implement edge_blend() yet")
}
