use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{clone_shape, translated, Shape};

pub(crate) fn linear_extrude(
    shape: &ffi::topo_ds::TopoDS_Shape,
    height: f64,
    center: bool,
    twist: f64,
    scale: f64,
    _slices: u32,
) -> Result<Shape> {
    if !height.is_finite() || height == 0.0 {
        bail!("linear_extrude() needs a non-zero height");
    }
    if twist != 0.0 {
        bail!("the OCCT backend does not implement linear_extrude() twist yet");
    }
    if scale != 1.0 {
        bail!("the OCCT backend does not implement linear_extrude() scale yet");
    }
    let vector = ffi::gp::new_vec(0.0, 0.0, height);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakePrism_new(shape, &vector, true, true);
    if !maker.IsDone() {
        bail!("OCCT could not extrude the 2D shape");
    }
    let prism = clone_shape(maker.pin_mut().Shape());
    if center {
        Ok(translated(&prism, [0.0, 0.0, -height / 2.0]))
    } else {
        Ok(prism)
    }
}
