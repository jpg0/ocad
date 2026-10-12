use crate::geometry::Mesh;
use std::io::Write;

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
