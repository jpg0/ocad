use kernel_host::geometry::Mesh;
use kernel_host::kernel::Degradation;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcePosition {
    pub line: u32,
    pub col: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScadDiagnostic {
    pub kind: String,
    pub phase: Option<String>,
    pub message: String,
    pub position: Option<SourcePosition>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderMeta {
    pub backend: String,
    pub fidelity: String,
    pub why_not_brep: Option<String>,
    pub degradations: Vec<Degradation>,
    pub diagnostics: Vec<ScadDiagnostic>,
    pub vertices: usize,
    pub triangles: usize,
    pub elapsed_ms: f64,
}

pub fn encode_mesh_frame(meta: &RenderMeta, mesh: &Mesh) -> Vec<u8> {
    let meta_json = serde_json::to_vec(meta).expect("RenderMeta serializes");
    let header_len = 16usize;
    let unaligned_end = header_len + meta_json.len();
    let pad = (4 - (unaligned_end % 4)) % 4;
    let vertex_bytes = mesh.vertices.len() * 3 * 4;
    let index_bytes = mesh.triangles.len() * 3 * 4;
    let total = unaligned_end + pad + vertex_bytes + index_bytes;

    let mut buf = Vec::with_capacity(total);
    buf.extend_from_slice(b"OCAD");
    buf.extend_from_slice(&(meta_json.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(mesh.vertices.len() as u32).to_le_bytes());
    buf.extend_from_slice(&(mesh.triangles.len() as u32).to_le_bytes());
    buf.extend_from_slice(&meta_json);
    buf.resize(unaligned_end + pad, 0);

    for v in &mesh.vertices {
        buf.extend_from_slice(&(v[0] as f32).to_le_bytes());
        buf.extend_from_slice(&(v[1] as f32).to_le_bytes());
        buf.extend_from_slice(&(v[2] as f32).to_le_bytes());
    }
    for t in &mesh.triangles {
        buf.extend_from_slice(&t[0].to_le_bytes());
        buf.extend_from_slice(&t[1].to_le_bytes());
        buf.extend_from_slice(&t[2].to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_aligned_binary_frame() {
        let meta = RenderMeta {
            backend: "occt".to_string(),
            fidelity: "analytic".to_string(),
            why_not_brep: None,
            degradations: vec![],
            diagnostics: vec![],
            vertices: 3,
            triangles: 1,
            elapsed_ms: 1.5,
        };
        let mesh = Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
            triangles: vec![[0, 1, 2]],
        };
        let frame = encode_mesh_frame(&meta, &mesh);
        assert_eq!(&frame[0..4], b"OCAD");
        let meta_len = u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize;
        let v_count = u32::from_le_bytes(frame[8..12].try_into().unwrap()) as usize;
        let t_count = u32::from_le_bytes(frame[12..16].try_into().unwrap()) as usize;
        assert_eq!(v_count, 3);
        assert_eq!(t_count, 1);
        let meta_parsed: serde_json::Value =
            serde_json::from_slice(&frame[16..16 + meta_len]).unwrap();
        assert_eq!(meta_parsed["backend"], "occt");
        let pad = (4 - ((16 + meta_len) % 4)) % 4;
        let data_start = 16 + meta_len + pad;
        assert_eq!(data_start % 4, 0);
        assert_eq!(frame.len(), data_start + 3 * 3 * 4 + 1 * 3 * 4);
    }
}
