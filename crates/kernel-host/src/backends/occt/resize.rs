use anyhow::{anyhow, bail, Result};
use opencascade_sys as ffi;

use super::{apply_general_transform, bounding_box, Shape};

const DEGENERATE_EXTENT: f64 = 1e-12;

pub(crate) fn resize(
    shape: &ffi::topo_ds::TopoDS_Shape,
    size: [f64; 3],
    auto: [bool; 3],
) -> Result<Shape> {
    for target in size {
        if !target.is_finite() {
            bail!("resize() needs finite target sizes");
        }
    }
    let (min, max) =
        bounding_box(shape).ok_or_else(|| anyhow!("resize() needs a shape with a bounding box"))?;
    let extent: [f64; 3] = std::array::from_fn(|axis| max[axis] - min[axis]);
    let centre: [f64; 3] = std::array::from_fn(|axis| 0.5 * (min[axis] + max[axis]));

    let mut factors = [1.0_f64; 3];
    let mut product = 1.0_f64;
    let mut count = 0_u32;
    for (((target, is_auto), axis_extent), factor) in size
        .iter()
        .zip(auto.iter())
        .zip(extent.iter())
        .zip(factors.iter_mut())
    {
        if *is_auto {
            continue;
        }
        *factor = if *axis_extent <= DEGENERATE_EXTENT {
            1.0
        } else {
            target / axis_extent
        };
        product *= *factor;
        count += 1;
    }
    if count == 0 {
        bail!("resize() needs at least one non-auto axis to derive a scale factor");
    }
    let shared = product.powf(1.0 / f64::from(count));
    for (is_auto, factor) in auto.iter().zip(factors.iter_mut()) {
        if *is_auto {
            *factor = shared;
        }
    }

    let mut transform = ffi::gp::new_gp_GTrsf();
    for (axis, (factor, centre)) in factors.iter().zip(centre.iter()).enumerate() {
        let row = axis as i32 + 1;
        transform.pin_mut().SetValue(row, row, *factor);
        transform
            .pin_mut()
            .SetValue(row, 4, centre * (1.0 - factor));
    }
    Ok(apply_general_transform(shape, &transform))
}
