use anyhow::{bail, Result};

use super::Shape;

pub(crate) fn polyhedron(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Result<Shape> {
    let _ = (points, faces);
    bail!("the OCCT backend does not implement the Polyhedron op yet")
}
