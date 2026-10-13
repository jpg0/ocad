use anyhow::{bail, Result};
use opencascade_sys as ffi;

use super::{apply_general_transform, Shape};

pub(crate) fn affine(shape: &ffi::topo_ds::TopoDS_Shape, matrix: [f64; 12]) -> Result<Shape> {
    if let Some(value) = matrix.iter().find(|value| !value.is_finite()) {
        bail!("affine() needs a finite matrix; the value {value} is not finite");
    }
    let determinant = determinant3(&matrix);
    if determinant == 0.0 {
        bail!(
            "affine() needs an invertible matrix; its 3x3 linear part is singular (determinant 0)"
        );
    }
    let mut transform = ffi::gp::new_gp_GTrsf();
    for row in 0..3usize {
        for column in 0..4usize {
            transform.pin_mut().SetValue(
                row as i32 + 1,
                column as i32 + 1,
                matrix[row * 4 + column],
            );
        }
    }
    Ok(apply_general_transform(shape, &transform))
}

fn determinant3(matrix: &[f64; 12]) -> f64 {
    let m = |row: usize, column: usize| matrix[row * 4 + column];
    m(0, 0) * (m(1, 1) * m(2, 2) - m(1, 2) * m(2, 1))
        - m(0, 1) * (m(1, 0) * m(2, 2) - m(1, 2) * m(2, 0))
        + m(0, 2) * (m(1, 0) * m(2, 1) - m(1, 1) * m(2, 0))
}
