use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::Shape;

pub(crate) fn hull(_shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Shape> {
    bail!("the OCCT backend does not implement hull() yet")
}
