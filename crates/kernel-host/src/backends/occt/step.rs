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

pub(crate) fn write_step(path: &str, shape: &ffi::topo_ds::TopoDS_Shape) -> Result<()> {
    if path.trim().is_empty() {
        bail!("STEP output path must not be empty");
    }
    if shape.IsNull() {
        bail!("cannot export an empty shape to STEP");
    }

    let mut writer = ffi::step_control::STEPControl_Writer_new();
    let status = ffi::step_control::transfer_shape(writer.pin_mut(), shape);
    if status != ffi::if_select::IFSelect_ReturnStatus::IFSelect_RetDone {
        bail!("failed to transfer shape for STEP export: {path}");
    }

    let write_status = ffi::step_control::write_step(writer.pin_mut(), path.to_string());
    if write_status != ffi::if_select::IFSelect_ReturnStatus::IFSelect_RetDone {
        bail!("failed to write STEP file: {path}");
    }
    Ok(())
}
