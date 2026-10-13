use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, Shape};

pub(crate) fn projection(shape: &ffi::topo_ds::TopoDS_Shape, cut: bool) -> Result<Shape> {
    if !cut {
        bail!("the OCCT backend does not implement projection(cut = false) yet");
    }
    let plane = super::sketch::square([1000.0, 1000.0], true)?;
    let mut common = ffi::b_rep_algo_api::BRepAlgoAPI_Common_new(shape, &plane);
    if !common.IsDone() {
        bail!("OCCT could not project the shape onto the z = 0 plane");
    }
    let section = clone_shape(common.pin_mut().Shape());
    if super::bounding_box(&section).is_none() {
        bail!("OCCT produced an empty projection onto the z = 0 plane");
    }
    Ok(section)
}
