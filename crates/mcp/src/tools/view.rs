use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{bail, Result};
use kernel_host::geometry::Mesh;
use serde_json::{json, Map, Value};

use crate::image::{self, PixelCanvas};
use crate::mesh::{cross, dot, length, normalize, sub};
use crate::model::Renderer;
use crate::silhouette::Camera;
use crate::tools::{common, integer, optional_number, RenderedImage, ToolResult};

pub struct ViewOptions {
    pub size: usize,
    pub fov: Option<f64>,
}

pub struct DrawnView {
    pub canvas: PixelCanvas,
    pub width: usize,
    pub height: usize,
    pub min_u: f64,
    pub min_v: f64,
    pub max_u: f64,
    pub max_v: f64,
    pub px_per_mm: f64,
    pub scale_bar_mm: f64,
    pub scale_bar_px: f64,
}

impl DrawnView {
    pub fn to_png(&self) -> Vec<u8> {
        self.canvas.to_png()
    }

    #[cfg(test)]
    pub fn get_pixel(&self, x: usize, y: usize) -> [u8; 3] {
        self.canvas.get_pixel(x, y)
    }
}

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<ToolResult> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let camera = camera_from_args(args)?;
    let size = integer(args, "size", 800)?.max(40);
    let fov = optional_number(args, "fov")?;
    if let Some(angle) = fov {
        if !angle.is_finite() || angle <= 0.0 || angle >= 180.0 {
            bail!("`fov` must be between 0 and 180 degrees");
        }
    }
    let options = ViewOptions { size, fov };
    let drawn = render_view(&rendered.evaluation.mesh, &camera, &options)?;

    let out_dir = out_dir(args)?;
    let out_file = out_file(args)?;
    let stem_name = stem(&spec.label);

    let mut entry = json!({
        "model": spec.label,
        "backend": backend.name(),
        "camera": {
            "name": camera.name,
            "eye": camera.eye,
            "right": camera.right,
            "up": camera.up,
            "projection": if fov.is_some() { "perspective" } else { "orthographic" },
            "fov": fov
        },
        "bounds": {
            "min": [drawn.min_u, drawn.min_v],
            "max": [drawn.max_u, drawn.max_v]
        },
        "image": {
            "width": drawn.width,
            "height": drawn.height,
            "px_per_mm": drawn.px_per_mm
        },
        "scale_bar": {
            "mm": drawn.scale_bar_mm,
            "pixels": drawn.scale_bar_px
        }
    });

    let png_bytes = drawn.to_png();

    if let Some(target_path) = out_file {
        if let Some(parent) = target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&target_path, &png_bytes)?;
        entry["png_file"] = json!(target_path.display().to_string());
    } else if let Some(dir) = out_dir {
        std::fs::create_dir_all(&dir)?;
        let target_path = dir.join(format!("{stem_name}_{}.png", camera.name));
        std::fs::write(&target_path, &png_bytes)?;
        entry["png_file"] = json!(target_path.display().to_string());
    }

    let images = vec![RenderedImage {
        mime: "image/png",
        data: png_bytes,
    }];

    Ok(ToolResult {
        value: entry,
        images,
    })
}

pub fn camera_from_args(args: &Map<String, Value>) -> Result<Camera> {
    let eye_val = args.get("eye");
    let up_val = args.get("up");

    let up = match up_val {
        None | Some(Value::Null) => None,
        Some(_) => Some(
            parse_vector(up_val).ok_or_else(|| anyhow::anyhow!("`up` must be three numbers"))?,
        ),
    };

    match eye_val {
        None | Some(Value::Null) => {
            Camera::named("iso").ok_or_else(|| anyhow::anyhow!("failed to create default iso camera"))
        }
        Some(Value::String(name)) => {
            let named = Camera::named(name).ok_or_else(|| {
                anyhow::anyhow!("unknown view {name:?}; use top, front, end, iso or a vector [x, y, z]")
            })?;
            match up {
                None => Ok(named),
                Some(_) => Camera::arbitrary(name.clone(), named.eye, up)
                    .ok_or_else(|| anyhow::anyhow!("`up` must not be parallel to the {name} view")),
            }
        }
        Some(Value::Array(_)) => {
            let eye = parse_vector(eye_val).ok_or_else(|| anyhow::anyhow!("`eye` must be three numbers"))?;
            Camera::arbitrary("custom".to_string(), eye, up)
                .ok_or_else(|| anyhow::anyhow!("`eye` must be non-zero and not parallel to `up`"))
        }
        Some(Value::Object(obj)) => {
            let eye = parse_vector(obj.get("eye"))
                .ok_or_else(|| anyhow::anyhow!("`eye` must be three numbers"))?;
            let obj_up = match obj.get("up") {
                None | Some(Value::Null) => up,
                Some(_) => Some(
                    parse_vector(obj.get("up"))
                        .ok_or_else(|| anyhow::anyhow!("`up` must be three numbers"))?,
                ),
            };
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("custom")
                .to_string();
            Camera::arbitrary(name, eye, obj_up)
                .ok_or_else(|| anyhow::anyhow!("`eye` must be non-zero and not parallel to `up`"))
        }
        Some(_) => bail!("`eye` must be a named view string, a vector [x, y, z], or an object"),
    }
}

fn parse_vector(value: Option<&Value>) -> Option<[f64; 3]> {
    let values = value?.as_array()?;
    if values.len() != 3 {
        return None;
    }
    Some([
        values[0].as_f64()?,
        values[1].as_f64()?,
        values[2].as_f64()?,
    ])
}

fn out_dir(args: &Map<String, Value>) -> Result<Option<PathBuf>> {
    match args.get("out_dir") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(PathBuf::from(s))),
        Some(_) => bail!("`out_dir` must be a string path"),
    }
}

fn out_file(args: &Map<String, Value>) -> Result<Option<PathBuf>> {
    match args.get("out") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(PathBuf::from(s))),
        Some(_) => bail!("`out` must be a string path"),
    }
}

fn stem(label: &str) -> String {
    let base = match label.rsplit_once('.') {
        Some((head, _)) if !head.is_empty() => head,
        _ => label,
    };
    let mut sanitized = String::with_capacity(base.len());
    for character in base.chars() {
        if character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-') {
            sanitized.push(character);
        } else {
            sanitized.push('_');
        }
    }
    if sanitized.is_empty() {
        "model".to_string()
    } else {
        sanitized
    }
}

pub fn render_view(mesh: &Mesh, camera: &Camera, options: &ViewOptions) -> Result<DrawnView> {
    if mesh.vertices.is_empty() || mesh.triangles.is_empty() {
        let size = options.size.max(40);
        let canvas = PixelCanvas::new(size, size);
        return Ok(DrawnView {
            canvas,
            width: size,
            height: size,
            min_u: 0.0,
            min_v: 0.0,
            max_u: 0.0,
            max_v: 0.0,
            px_per_mm: 1.0,
            scale_bar_mm: 0.0,
            scale_bar_px: 0.0,
        });
    }

    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for i in 0..3 {
            if v[i] < lo[i] { lo[i] = v[i]; }
            if v[i] > hi[i] { hi[i] = v[i]; }
        }
    }
    let center = [
        (lo[0] + hi[0]) * 0.5,
        (lo[1] + hi[1]) * 0.5,
        (lo[2] + hi[2]) * 0.5,
    ];

    let mut max_radius_sq: f64 = 0.0;
    for v in &mesh.vertices {
        let d = sub(*v, center);
        let r_sq = dot(d, d);
        if r_sq > max_radius_sq {
            max_radius_sq = r_sq;
        }
    }
    let radius = max_radius_sq.sqrt().max(1e-4);

    let is_perspective = options.fov.is_some();
    let fov_deg = options.fov.unwrap_or(45.0);
    let half_fov_rad = (fov_deg * 0.5).to_radians();
    let cam_dist = radius / half_fov_rad.sin();
    let eye_pos = [
        center[0] + camera.eye[0] * cam_dist,
        center[1] + camera.eye[1] * cam_dist,
        center[2] + camera.eye[2] * cam_dist,
    ];
    let f = 1.0 / half_fov_rad.tan();

    let mut proj_verts: Vec<[f64; 3]> = Vec::with_capacity(mesh.vertices.len());
    let mut min_u = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;

    for v in &mesh.vertices {
        if is_perspective {
            let rel = sub(*v, eye_pos);
            let xc = dot(rel, camera.right);
            let yc = dot(rel, camera.up);
            let z_dist = -dot(rel, camera.eye);
            let z_clamped = z_dist.max(1e-3);
            let u = f * xc / z_clamped;
            let v_coord = f * yc / z_clamped;
            let depth = 1.0 / z_clamped;
            if u < min_u { min_u = u; }
            if u > max_u { max_u = u; }
            if v_coord < min_v { min_v = v_coord; }
            if v_coord > max_v { max_v = v_coord; }
            proj_verts.push([u, v_coord, depth]);
        } else {
            let rel = sub(*v, center);
            let u = dot(rel, camera.right);
            let v_coord = dot(rel, camera.up);
            let depth = dot(rel, camera.eye);
            if u < min_u { min_u = u; }
            if u > max_u { max_u = u; }
            if v_coord < min_v { min_v = v_coord; }
            if v_coord > max_v { max_v = v_coord; }
            proj_verts.push([u, v_coord, depth]);
        }
    }

    let span_u = (max_u - min_u).max(1e-6);
    let span_v = (max_v - min_v).max(1e-6);

    let pad_x = 24.0;
    let pad_top = 20.0;
    let pad_bottom = 34.0;

    let target_size = options.size.max(40) as f64;
    let avail_w = (target_size - 2.0 * pad_x).max(10.0);
    let avail_h = (target_size - pad_top - pad_bottom).max(10.0);

    let scale = (avail_w / span_u).min(avail_h / span_v);

    let png_w = (span_u * scale + 2.0 * pad_x).round().max(40.0) as usize;
    let png_h = (span_v * scale + pad_top + pad_bottom).round().max(40.0) as usize;

    let to_screen_x = |u: f64| pad_x + (u - min_u) * scale;
    let to_screen_y = |v: f64| pad_top + (max_v - v) * scale;

    let mut canvas = PixelCanvas::new(png_w, png_h);
    let mut z_buffer = vec![f64::NEG_INFINITY; png_w * png_h];

    let l_cam = normalize([-0.35, 0.35, 0.87]);
    let key_light = normalize([
        l_cam[0] * camera.right[0] + l_cam[1] * camera.up[0] + l_cam[2] * camera.eye[0],
        l_cam[0] * camera.right[1] + l_cam[1] * camera.up[1] + l_cam[2] * camera.eye[1],
        l_cam[0] * camera.right[2] + l_cam[1] * camera.up[2] + l_cam[2] * camera.eye[2],
    ]);

    let base_rgb = [140.0, 175.0, 215.0];
    let stroke_color = [18, 41, 74];

    let mut tri_normals = Vec::with_capacity(mesh.triangles.len());
    let mut tri_front = Vec::with_capacity(mesh.triangles.len());

    for triangle in &mesh.triangles {
        let p0 = mesh.vertices[triangle[0] as usize];
        let p1 = mesh.vertices[triangle[1] as usize];
        let p2 = mesh.vertices[triangle[2] as usize];
        let e1 = sub(p1, p0);
        let e2 = sub(p2, p0);
        let n = cross(e1, e2);
        let len = length(n);
        let unit_n = if len > 1e-9 { normalize(n) } else { [0.0, 0.0, 1.0] };
        tri_normals.push(unit_n);

        let is_front = if is_perspective {
            dot(unit_n, sub(eye_pos, p0)) > 1e-6
        } else {
            dot(unit_n, camera.eye) > 1e-6
        };
        tri_front.push(is_front);
    }

    for (t_idx, triangle) in mesh.triangles.iter().enumerate() {
        if !tri_front[t_idx] {
            continue;
        }

        let n = tri_normals[t_idx];
        let diff = dot(n, key_light).max(0.0);
        let intensity = 0.25 + 0.75 * diff;
        let r = (base_rgb[0] * intensity).round().clamp(0.0, 255.0) as u8;
        let g = (base_rgb[1] * intensity).round().clamp(0.0, 255.0) as u8;
        let b = (base_rgb[2] * intensity).round().clamp(0.0, 255.0) as u8;
        let color = [r, g, b];

        let pv0 = proj_verts[triangle[0] as usize];
        let pv1 = proj_verts[triangle[1] as usize];
        let pv2 = proj_verts[triangle[2] as usize];

        let s0 = [to_screen_x(pv0[0]), to_screen_y(pv0[1]), pv0[2]];
        let s1 = [to_screen_x(pv1[0]), to_screen_y(pv1[1]), pv1[2]];
        let s2 = [to_screen_x(pv2[0]), to_screen_y(pv2[1]), pv2[2]];

        let min_px = (s0[0].min(s1[0]).min(s2[0]).floor() as isize).clamp(0, png_w as isize - 1) as usize;
        let max_px = (s0[0].max(s1[0]).max(s2[0]).ceil() as isize).clamp(0, png_w as isize - 1) as usize;
        let min_py = (s0[1].min(s1[1]).min(s2[1]).floor() as isize).clamp(0, png_h as isize - 1) as usize;
        let max_py = (s0[1].max(s1[1]).max(s2[1]).ceil() as isize).clamp(0, png_h as isize - 1) as usize;

        let denom = (s1[0] - s0[0]) * (s2[1] - s0[1]) - (s2[0] - s0[0]) * (s1[1] - s0[1]);
        if denom.abs() < 1e-9 {
            continue;
        }
        let inv_denom = 1.0 / denom;

        for py in min_py..=max_py {
            let fy = py as f64 + 0.5;
            for px in min_px..=max_px {
                let fx = px as f64 + 0.5;
                let w0 = ((s1[0] - fx) * (s2[1] - fy) - (s2[0] - fx) * (s1[1] - fy)) * inv_denom;
                let w1 = ((s2[0] - fx) * (s0[1] - fy) - (s0[0] - fx) * (s2[1] - fy)) * inv_denom;
                let w2 = 1.0 - w0 - w1;

                if w0 >= -1e-5 && w1 >= -1e-5 && w2 >= -1e-5 {
                    let z_pixel = w0 * s0[2] + w1 * s1[2] + w2 * s2[2];
                    let idx = py * png_w + px;
                    if z_pixel > z_buffer[idx] {
                        z_buffer[idx] = z_pixel;
                        canvas.set_pixel(px, py, color);
                    }
                }
            }
        }
    }

    let mut edge_map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (t_idx, triangle) in mesh.triangles.iter().enumerate() {
        for i in 0..3 {
            let a = triangle[i];
            let b = triangle[(i + 1) % 3];
            let edge = if a < b { (a, b) } else { (b, a) };
            edge_map.entry(edge).or_default().push(t_idx);
        }
    }

    let cos30 = (30.0f64).to_radians().cos();

    for (edge, tris) in edge_map {
        let should_draw = if tris.len() == 1 {
            tri_front[tris[0]]
        } else if tris.len() == 2 {
            let t0 = tris[0];
            let t1 = tris[1];
            let f0 = tri_front[t0];
            let f1 = tri_front[t1];
            if f0 != f1 {
                true
            } else if f0 && f1 {
                let n0 = tri_normals[t0];
                let n1 = tri_normals[t1];
                dot(n0, n1) < cos30
            } else {
                false
            }
        } else {
            tris.iter().any(|&t| tri_front[t])
        };

        if !should_draw {
            continue;
        }

        let pv0 = proj_verts[edge.0 as usize];
        let pv1 = proj_verts[edge.1 as usize];

        let s0 = [to_screen_x(pv0[0]), to_screen_y(pv0[1]), pv0[2]];
        let s1 = [to_screen_x(pv1[0]), to_screen_y(pv1[1]), pv1[2]];

        let dx = s1[0] - s0[0];
        let dy = s1[1] - s0[1];
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = (dist.ceil() as usize * 2).max(1);

        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let px = (s0[0] + t * dx).round() as isize;
            let py = (s0[1] + t * dy).round() as isize;
            let pz = s0[2] + t * (s1[2] - s0[2]);

            if px >= 0 && py >= 0 && (px as usize) < png_w && (py as usize) < png_h {
                let idx = (py as usize) * png_w + (px as usize);
                let epsilon = if is_perspective { 1e-4 * pz.abs() } else { 1e-3 };
                if pz >= z_buffer[idx] - epsilon {
                    canvas.set_pixel(px as usize, py as usize, stroke_color);
                }
            }
        }
    }

    let px_per_mm = if is_perspective {
        (f / cam_dist) * scale
    } else {
        scale
    };

    let bar_len = image::scale_bar_size(span_u);
    let bar_px = (bar_len * px_per_mm).round();
    let bar_x1 = (png_w as f64) - 16.0;
    let bar_x0 = bar_x1 - bar_px;
    let bar_y = (png_h as f64) - 12.0;

    canvas.draw_line(bar_x0, bar_y, bar_x1, bar_y, stroke_color);
    canvas.draw_line(bar_x0, bar_y - 3.0, bar_x0, bar_y + 3.0, stroke_color);
    canvas.draw_line(bar_x1, bar_y - 3.0, bar_x1, bar_y + 3.0, stroke_color);

    let bar_label = format!("{bar_len:.0} mm");
    let label_offset = (bar_px - bar_label.len() as f64 * 6.0) * 0.5;
    let label_x = (bar_x0 + label_offset).max(bar_x0) as usize;
    let label_y = (bar_y - 12.0).max(0.0) as usize;
    canvas.draw_string(&bar_label, label_x, label_y, 1, stroke_color);

    let view_label = &camera.name;
    canvas.draw_string(
        view_label,
        14,
        png_h.saturating_sub(18),
        1,
        stroke_color,
    );

    Ok(DrawnView {
        canvas,
        width: png_w,
        height: png_h,
        min_u,
        min_v,
        max_u,
        max_v,
        px_per_mm,
        scale_bar_mm: bar_len,
        scale_bar_px: bar_px,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stepped_plate(width: f64, length: f64, base_h: f64, step_h: f64) -> Mesh {
        let half_w = width * 0.5;
        let top_h = base_h + step_h;
        let vertices = vec![
            [0.0, 0.0, 0.0],
            [half_w, 0.0, 0.0],
            [width, 0.0, 0.0],
            [width, length, 0.0],
            [half_w, length, 0.0],
            [0.0, length, 0.0],
            [0.0, 0.0, base_h],
            [half_w, 0.0, base_h],
            [half_w, length, base_h],
            [0.0, length, base_h],
            [half_w, 0.0, top_h],
            [width, 0.0, top_h],
            [width, length, top_h],
            [half_w, length, top_h],
        ];

        let triangles = vec![
            [0, 2, 3], [0, 3, 5],
            [0, 5, 9], [0, 9, 6],
            [2, 11, 12], [2, 12, 3],
            [0, 1, 7], [0, 7, 6],
            [1, 2, 11], [1, 11, 10],
            [5, 9, 8], [5, 8, 4],
            [4, 13, 12], [4, 12, 3],
            [6, 7, 8], [6, 8, 9],
            [7, 10, 13], [7, 13, 8],
            [10, 11, 12], [10, 12, 13],
        ];

        Mesh { vertices, triangles }
    }

    #[test]
    fn cube_from_iso_gives_three_clearly_different_face_shades() {
        let mesh = crate::mesh::fixtures::cube(10.0);
        let camera = Camera::named("iso").unwrap();
        let options = ViewOptions { size: 800, fov: None };
        let drawn = render_view(&mesh, &camera, &options).unwrap();

        let mut colors: Vec<[u8; 3]> = Vec::new();
        let bg = [255, 255, 255];
        let stroke = [18, 41, 74];

        for y in 0..drawn.height {
            for x in 0..drawn.width {
                let rgb = drawn.get_pixel(x, y);
                let is_bg = rgb == bg;
                let is_stroke = rgb == stroke;
                if !is_bg && !is_stroke && !colors.contains(&rgb) {
                    colors.push(rgb);
                }
            }
        }

        assert!(colors.len() >= 3);
        colors.sort_by_key(|c| c[0]);
        let c0 = colors[0];
        let c1 = colors[colors.len() / 2];
        let c2 = colors[colors.len() - 1];

        assert!((c1[0] as i32 - c0[0] as i32).abs() >= 15);
        assert!((c2[0] as i32 - c1[0] as i32).abs() >= 15);
    }

    #[test]
    fn small_cube_behind_big_cube_is_fully_hidden() {
        let big = crate::mesh::fixtures::cube(20.0);
        let mut two = big.clone();
        let offset = two.vertices.len() as u32;

        let small_shift = [7.5, 7.5, -15.0];
        let small_size = 5.0;
        let v_base = [
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0],
        ];
        for v in v_base {
            two.vertices.push([
                v[0] * small_size + small_shift[0],
                v[1] * small_size + small_shift[1],
                v[2] * small_size + small_shift[2],
            ]);
        }
        let t_base = [
            [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4], [1, 2, 6], [1, 6, 5],
            [2, 3, 7], [2, 7, 6], [3, 0, 4], [3, 4, 7],
        ];
        for t in t_base {
            two.triangles.push([t[0] + offset, t[1] + offset, t[2] + offset]);
        }

        let camera = Camera::named("top").unwrap();
        let options = ViewOptions { size: 600, fov: None };

        let drawn_big = render_view(&big, &camera, &options).unwrap();
        let drawn_two = render_view(&two, &camera, &options).unwrap();

        assert_eq!(drawn_big.to_png(), drawn_two.to_png());
    }

    #[test]
    fn stepped_plate_shows_crease_line_at_step() {
        let mesh = stepped_plate(10.0, 10.0, 3.0, 2.0);
        let camera = Camera::named("top").unwrap();
        let options = ViewOptions { size: 800, fov: None };
        let drawn = render_view(&mesh, &camera, &options).unwrap();

        let stroke = [18, 41, 74];
        let bg = [255, 255, 255];

        let mid_y = drawn.height / 2;
        let mut shades_left = Vec::new();
        let mut shades_right = Vec::new();
        let mut found_stroke = false;

        let step_x = drawn.width / 2;

        for x in 0..drawn.width {
            let rgb = drawn.get_pixel(x, mid_y);
            if rgb == stroke {
                if (x as isize - step_x as isize).abs() < (drawn.width as isize / 6) {
                    found_stroke = true;
                }
            } else if rgb != bg {
                if (x as isize) < step_x as isize - 30 {
                    shades_left.push(rgb);
                } else if (x as isize) > step_x as isize + 30 {
                    shades_right.push(rgb);
                }
            }
        }

        assert!(found_stroke);
        assert!(!shades_left.is_empty());
        assert!(!shades_right.is_empty());
        assert_eq!(shades_left[0], shades_right[0]);
    }

    fn shaded_extent(drawn: &DrawnView) -> (usize, usize) {
        let stroke = [18, 41, 74];
        let bg = [255, 255, 255];
        let (mut columns, mut rows) = (0, 0);
        for x in 0..drawn.width {
            if (0..drawn.height).any(|y| ![bg, stroke].contains(&drawn.get_pixel(x, y))) {
                columns += 1;
            }
        }
        for y in 0..drawn.height {
            if (0..drawn.width).any(|x| ![bg, stroke].contains(&drawn.get_pixel(x, y))) {
                rows += 1;
            }
        }
        (columns, rows)
    }

    #[test]
    fn named_views_honour_up() {
        let args = serde_json::json!({ "eye": "top", "up": [-1.0, 0.0, 0.0] });
        let camera = camera_from_args(args.as_object().unwrap()).unwrap();
        assert!((camera.up[0] + 1.0).abs() < 1e-9 && camera.up[1].abs() < 1e-9, "{:?}", camera.up);
        let args = serde_json::json!({ "eye": "top", "up": [0.0, 0.0, 1.0] });
        assert!(camera_from_args(args.as_object().unwrap()).is_err());
    }

    #[test]
    fn plates_that_are_not_square_stay_inside_the_image() {
        let camera = Camera::named("top").unwrap();
        let options = ViewOptions { size: 800, fov: None };
        for (width, length) in [(40.0, 5.0), (5.0, 40.0)] {
            let drawn = render_view(&stepped_plate(width, length, 1.0, 1.0), &camera, &options).unwrap();
            let px_per_mm = drawn.scale_bar_px / drawn.scale_bar_mm;
            let (columns, rows) = shaded_extent(&drawn);
            assert!((columns as f64 - width * px_per_mm).abs() <= 0.06 * width * px_per_mm, "{width}x{length}: {columns} columns, {px_per_mm} px/mm");
            assert!((rows as f64 - length * px_per_mm).abs() <= 0.06 * length * px_per_mm, "{width}x{length}: {rows} rows, {px_per_mm} px/mm");
        }
    }

    #[test]
    fn orthographic_cube_matches_scale_bar() {
        let mesh = crate::mesh::fixtures::cube(10.0);
        let camera = Camera::named("top").unwrap();
        let options = ViewOptions { size: 800, fov: None };
        let drawn = render_view(&mesh, &camera, &options).unwrap();

        let stroke = [18, 41, 74];
        let bg = [255, 255, 255];

        let mut min_cube_x = drawn.width;
        let mut max_cube_x = 0;

        let check_y_end = drawn.height.saturating_sub(40);
        for y in 0..check_y_end {
            for x in 0..drawn.width {
                let rgb = drawn.get_pixel(x, y);
                if rgb != bg && rgb != stroke {
                    if x < min_cube_x { min_cube_x = x; }
                    if x > max_cube_x { max_cube_x = x; }
                }
            }
        }

        let cube_px = (max_cube_x - min_cube_x + 1) as f64;
        let expected_cube_px = 10.0 * (drawn.scale_bar_px / drawn.scale_bar_mm);

        assert!((cube_px - expected_cube_px).abs() <= 1.0);
        assert_eq!(drawn.width.max(drawn.height), 800);
    }
}
