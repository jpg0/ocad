use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn projection(_shape: &ffi::topo_ds::TopoDS_Shape, _cut: bool) -> Result<Shape> {
    bail!("the OCCT backend does not implement projection() yet")
}
