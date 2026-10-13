use anyhow::{bail, Result};

use super::Shape;

pub(crate) fn sweep(
    profile: &[[f64; 2]],
    spine: &[[f64; 3]],
    closed: bool,
    caps: bool,
) -> Result<Shape> {
    let _ = (profile, spine, closed, caps);
    bail!("the OCCT backend does not implement the Sweep op yet")
}
