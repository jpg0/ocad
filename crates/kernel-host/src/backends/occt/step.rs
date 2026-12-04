use anyhow::{bail, Result};
use opencascade_sys as ffi;
use std::path::Path;

use super::Shape;

pub(crate) fn read_step(path: &str) -> Result<Shape> {
    if path.trim().is_empty() {
        bail!("import_step() path must not be empty");
    }
    if !Path::new(path).exists() {
        bail!("STEP file does not exist: {path}");
    }

    let mut reader = ffi::step_control::STEPControl_Reader_new();
    let status = ffi::step_control::read_step(reader.pin_mut(), path.to_string());
    if status != ffi::if_select::IFSelect_ReturnStatus::IFSelect_RetDone {
        bail!("failed to read STEP file: {path}");
    }

    let transferred = reader
        .pin_mut()
        .TransferRoots(&ffi::message::Message_ProgressRange_new());
    if transferred <= 0 {
        bail!("STEP file contains no transferable shapes: {path}");
    }

    let shape = ffi::step_control::one_shape_step(&reader);
    if shape.IsNull() {
        bail!("STEP file produced an empty shape: {path}");
    }
    Ok(shape)
}
