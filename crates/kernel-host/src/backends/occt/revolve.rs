use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{apply_transform, axis1, bounding_box, clone_shape, Shape};

const FULL_REVOLUTION_DEGREES: f64 = 360.0;

pub(crate) fn rotate_extrude(
    shape: &ffi::topo_ds::TopoDS_Shape,
    angle: f64,
    _segments: u32,
) -> Result<Shape> {
    if !angle.is_finite() {
        bail!("rotate_extrude() needs a finite angle");
    }

    let Some((min, max)) = bounding_box(shape) else {
        bail!("rotate_extrude() needs a non-empty 2D profile");
    };

    let scale = (max[0] - min[0])
        .abs()
        .max((max[1] - min[1]).abs())
        .max((max[2] - min[2]).abs())
        .max(1.0);
    let tolerance = 1e-6 * scale;

    if min[2].abs() > tolerance || max[2].abs() > tolerance {
        bail!("rotate_extrude() needs a planar 2D profile in the XY plane");
    }
    if min[0] < -tolerance {
        bail!("rotate_extrude() needs a 2D profile whose x is the non-negative radius from the Z axis");
    }

    let sweep = if angle <= 0.0 || angle >= FULL_REVOLUTION_DEGREES {
        std::f64::consts::TAU
    } else {
        angle.to_radians()
    };

    let profile = upright(shape);
    let axis = axis1([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeRevol_new(&profile, &axis, sweep, true);
    if !maker.IsDone() {
        bail!("OCCT could not revolve the 2D profile");
    }
    Ok(clone_shape(maker.pin_mut().Shape()))
}

fn upright(shape: &ffi::topo_ds::TopoDS_Shape) -> Shape {
    let mut transform = ffi::gp::new_transform();
    let axis = axis1([0.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    transform
        .pin_mut()
        .SetRotation(&axis, std::f64::consts::FRAC_PI_2);
    apply_transform(shape, &transform)
}
