//! Minimal binary-STL writer. The spike writes STL directly rather than pulling
//! in `vcad-kernel-export`, both to keep the dependency surface small and to
//! prove the mesh we get back is well-formed enough to serialize unaided.

use crate::geometry::Mesh;
use std::io::Write;

/// Encode a mesh as binary STL: 80-byte header, `u32` triangle count, then 50
/// bytes per triangle (facet normal + three vertices + attribute byte count).
pub fn binary_stl(mesh: &Mesh) -> Vec<u8> {
    let mut buf = Vec::with_capacity(84 + mesh.triangles.len() * 50);
    let mut header = [b' '; 80];
    let tag = b"OpenVCAD kernel-host spike";
    header[..tag.len()].copy_from_slice(tag);
    buf.write_all(&header).unwrap();
    buf.write_all(&(mesh.triangles.len() as u32).to_le_bytes())
        .unwrap();

    for tri in &mesh.triangles {
        let a = mesh.vertices[tri[0] as usize];
        let b = mesh.vertices[tri[1] as usize];
        let c = mesh.vertices[tri[2] as usize];
        let n = normal(a, b, c);
        for v in [n, a, b, c] {
            for component in v {
                buf.write_all(&(component as f32).to_le_bytes()).unwrap();
            }
        }
        buf.write_all(&0u16.to_le_bytes()).unwrap();
    }
    buf
}

/// Facet normal from vertex winding (right-hand rule).
fn normal(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
    let u = sub(b, a);
    let v = sub(c, a);
    let n = cross(u, v);
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 0.0 {
        [n[0] / len, n[1] / len, n[2] / len]
    } else {
        [0.0, 0.0, 0.0]
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
