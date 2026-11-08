use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use serde_json::{json, Map, Value};

use crate::mesh::slice::{self, Cut, Plane};
use crate::mesh::{cross, dot, normalize, V3};
use crate::model::Renderer;
use crate::tools::{common, number, RenderedImage, ToolResult};

pub fn run(renderer: &mut Renderer, args: &Map<String, Value>) -> Result<ToolResult> {
    let (spec, rendered, backend) = common(renderer, args)?;
    let planes = planes_from_args(args)?;
    let px_per_mm = px_per_mm(args)?;
    let out_dir = out_dir(args)?;
    let out_file = out_file(args)?;
    let stem_name = stem(&spec.label);

    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir)?;
    }

    let mesh = &rendered.evaluation.mesh;
    let mut sections = Vec::with_capacity(planes.len());
    let mut images = Vec::with_capacity(planes.len());

    for (index, plane) in planes.iter().enumerate() {
        let cut = slice::cut(mesh, plane);
        let drawn = render_cut(&cut, plane, px_per_mm)?;
        let tag = plane_tag(plane);

        let mut entry = json!({
            "plane": plane.label(),
            "normal": plane.normal,
            "offset": plane.offset,
            "axes": {
                "horizontal": drawn.horizontal_axis,
                "vertical": drawn.vertical_axis
            },
            "loops": cut.loops.len(),
            "area_mm2": cut.area(),
            "perimeter_mm": cut.perimeter,
            "open_chains": cut.open_chains,
            "bounds_mm": {
                "min": [drawn.min_u, drawn.min_v],
                "max": [drawn.max_u, drawn.max_v]
            },
            "width_mm": drawn.width_mm,
            "height_mm": drawn.height_mm,
            "image": {
                "width": drawn.png_width,
                "height": drawn.png_height,
                "px_per_mm": drawn.px_per_mm
            }
        });

        if let Some(dir) = &out_dir {
            let png_path = dir.join(format!("{stem_name}_{tag}.png"));
            let svg_path = dir.join(format!("{stem_name}_{tag}.svg"));
            std::fs::write(&png_path, &drawn.png_bytes)?;
            std::fs::write(&svg_path, drawn.svg_string.as_bytes())?;
            entry["png_file"] = json!(png_path.display().to_string());
            entry["svg_file"] = json!(svg_path.display().to_string());
        }

        if let Some(path) = &out_file {
            if planes.len() == 1 || index == 0 {
                let target_path = if planes.len() > 1 {
                    let parent = path.parent().unwrap_or_else(|| Path::new(""));
                    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("png");
                    let file_stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("section");
                    parent.join(format!("{file_stem}_{tag}.{ext}"))
                } else {
                    path.clone()
                };
                if let Some(parent) = target_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)?;
                    }
                }
                if target_path.extension().and_then(|s| s.to_str()) == Some("svg") {
                    std::fs::write(&target_path, drawn.svg_string.as_bytes())?;
                    entry["svg_file"] = json!(target_path.display().to_string());
                } else {
                    std::fs::write(&target_path, &drawn.png_bytes)?;
                    entry["png_file"] = json!(target_path.display().to_string());
                }
            }
        }

        images.push(RenderedImage {
            mime: "image/png",
            data: drawn.png_bytes,
        });
        sections.push(entry);
    }

    let value = if sections.len() == 1 {
        let mut obj = sections.remove(0);
        if let Some(map) = obj.as_object_mut() {
            map.insert("model".into(), json!(spec.label));
            map.insert("backend".into(), json!(backend.name()));
        }
        obj
    } else {
        json!({
            "model": spec.label,
            "backend": backend.name(),
            "sections": sections
        })
    };

    Ok(ToolResult { value, images })
}

pub fn planes_from_args(args: &Map<String, Value>) -> Result<Vec<Plane>> {
    let mut planes = Vec::new();

    if let Some(plane_val) = args.get("plane") {
        if let Some(obj) = plane_val.as_object() {
            planes.push(parse_plane_object(obj)?);
        } else if let Some(text) = plane_val.as_str() {
            planes.push(parse_plane_string(text)?);
        }
    }

    if let Some(list) = args.get("planes").and_then(Value::as_array) {
        for item in list {
            if let Some(obj) = item.as_object() {
                planes.push(parse_plane_object(obj)?);
            } else if let Some(text) = item.as_str() {
                planes.push(parse_plane_string(text)?);
            }
        }
    }

    if let Some(axis) = args.get("axis").and_then(Value::as_str) {
        let at = args
            .get("at")
            .or_else(|| args.get("offset"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        planes.push(Plane::axis(axis, at).ok_or_else(|| anyhow::anyhow!("unknown axis {axis:?}"))?);
    }

    if let Some(normal_val) = args.get("normal") {
        let normal = parse_vec3(normal_val)?;
        let at = args
            .get("at")
            .or_else(|| args.get("offset"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        planes.push(Plane::new(normal, at));
    }

    for axis in ["x", "y", "z"] {
        if let Some(val) = args.get(axis) {
            if let Some(list) = val.as_array() {
                for item in list {
                    let at = item
                        .as_f64()
                        .ok_or_else(|| anyhow::anyhow!("{axis} values must be numbers"))?;
                    planes.push(Plane::axis(axis, at).expect("axis is valid"));
                }
            } else if let Some(at) = val.as_f64() {
                planes.push(Plane::axis(axis, at).expect("axis is valid"));
            }
        }
    }

    if planes.is_empty() {
        bail!("a cutting plane must be provided: use 'plane', 'axis', 'normal', or 'x'/'y'/'z'");
    }
    Ok(planes)
}

fn parse_plane_object(obj: &Map<String, Value>) -> Result<Plane> {
    let at = obj
        .get("at")
        .or_else(|| obj.get("offset"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);

    if let Some(axis) = obj.get("axis").and_then(Value::as_str) {
        return Plane::axis(axis, at).ok_or_else(|| anyhow::anyhow!("unknown axis {axis:?}"));
    }

    if let Some(normal_val) = obj.get("normal") {
        let normal = parse_vec3(normal_val)?;
        return Ok(Plane::new(normal, at));
    }

    bail!("a plane object needs 'axis' or 'normal', and optionally 'at'")
}

fn parse_plane_string(text: &str) -> Result<Plane> {
    let trimmed = text.trim();
    if let Some((axis, rest)) = trimmed.split_once('=') {
        let axis = axis.trim();
        let at: f64 = rest.trim().parse().context("invalid offset in plane string")?;
        return Plane::axis(axis, at).ok_or_else(|| anyhow::anyhow!("unknown axis {axis:?}"));
    }
    bail!("unrecognized plane format {text:?}; expected e.g. 'z=5'")
}

fn parse_vec3(val: &Value) -> Result<V3> {
    let arr = val
        .as_array()
        .filter(|items| items.len() == 3)
        .ok_or_else(|| anyhow::anyhow!("normal must be an array of 3 numbers"))?;
    let x = arr[0].as_f64().ok_or_else(|| anyhow::anyhow!("normal[0] must be a number"))?;
    let y = arr[1].as_f64().ok_or_else(|| anyhow::anyhow!("normal[1] must be a number"))?;
    let z = arr[2].as_f64().ok_or_else(|| anyhow::anyhow!("normal[2] must be a number"))?;
    Ok([x, y, z])
}

fn px_per_mm(args: &Map<String, Value>) -> Result<f64> {
    let value = number(args, "px_per_mm", 8.0)?;
    if !value.is_finite() || value <= 0.0 || value > 64.0 {
        bail!("px_per_mm must be positive and at most 64");
    }
    Ok(value)
}

fn out_dir(args: &Map<String, Value>) -> Result<Option<PathBuf>> {
    match args.get("out_dir") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let path = value
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("out_dir must be a string"))?;
            Ok(Some(PathBuf::from(path)))
        }
    }
}

fn out_file(args: &Map<String, Value>) -> Result<Option<PathBuf>> {
    match args.get("out") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let path = value
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("out must be a string"))?;
            Ok(Some(PathBuf::from(path)))
        }
    }
}

struct DrawnSection {
    png_bytes: Vec<u8>,
    svg_string: String,
    horizontal_axis: &'static str,
    vertical_axis: &'static str,
    min_u: f64,
    min_v: f64,
    max_u: f64,
    max_v: f64,
    width_mm: f64,
    height_mm: f64,
    png_width: u32,
    png_height: u32,
    px_per_mm: f64,
}

fn plane_axes(plane: &Plane) -> (V3, V3, &'static str, &'static str) {
    let n = plane.normal;
    if n[0].abs() < 1e-6 && n[1].abs() < 1e-6 {
        if n[2] >= 0.0 {
            ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "x", "y")
        } else {
            ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], "-x", "y")
        }
    } else if n[0].abs() < 1e-6 && n[2].abs() < 1e-6 {
        if n[1] >= 0.0 {
            ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "x", "z")
        } else {
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], "-x", "z")
        }
    } else if n[1].abs() < 1e-6 && n[2].abs() < 1e-6 {
        if n[0] >= 0.0 {
            ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], "y", "z")
        } else {
            ([0.0, -1.0, 0.0], [0.0, 0.0, 1.0], "-y", "z")
        }
    } else {
        let z_axis = [0.0, 0.0, 1.0];
        let u_raw = cross(z_axis, n);
        let u_len = (u_raw[0] * u_raw[0] + u_raw[1] * u_raw[1] + u_raw[2] * u_raw[2]).sqrt();
        let u = if u_len < 1e-6 {
            [1.0, 0.0, 0.0]
        } else {
            normalize(u_raw)
        };
        let v = normalize(cross(n, u));
        (u, v, "u", "v")
    }
}

struct PixelCanvas {
    width: usize,
    height: usize,
    buffer: Vec<u8>,
}

impl PixelCanvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            buffer: vec![255; width * height * 3],
        }
    }

    fn set_pixel(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        if x < self.width && y < self.height {
            let offset = (y * self.width + x) * 3;
            self.buffer[offset] = rgb[0];
            self.buffer[offset + 1] = rgb[1];
            self.buffer[offset + 2] = rgb[2];
        }
    }

    fn fill_rect(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, rgb: [u8; 3]) {
        let start_x = x0.min(self.width);
        let end_x = x1.min(self.width);
        let start_y = y0.min(self.height);
        let end_y = y1.min(self.height);
        for y in start_y..end_y {
            for x in start_x..end_x {
                self.set_pixel(x, y, rgb);
            }
        }
    }

    fn draw_line(&mut self, x0: f64, y0: f64, x1: f64, y1: f64, rgb: [u8; 3]) {
        let dx = x1 - x0;
        let dy = y1 - y0;
        let dist = (dx * dx + dy * dy).sqrt();
        let steps = (dist.ceil() as usize * 2).max(1);
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let px = (x0 + t * dx).round() as isize;
            let py = (y0 + t * dy).round() as isize;
            if px >= 0 && py >= 0 && (px as usize) < self.width && (py as usize) < self.height {
                self.set_pixel(px as usize, py as usize, rgb);
            }
        }
    }

    fn draw_string(&mut self, text: &str, start_x: usize, start_y: usize, scale: usize, rgb: [u8; 3]) {
        let mut curr_x = start_x;
        for c in text.chars() {
            let pat = char_pattern(c);
            for (row_idx, row) in pat.iter().enumerate() {
                for col_idx in 0..5 {
                    if (row >> (4 - col_idx)) & 1 == 1 {
                        let rx = curr_x + col_idx * scale;
                        let ry = start_y + row_idx * scale;
                        self.fill_rect(rx, ry, rx + scale, ry + scale, rgb);
                    }
                }
            }
            curr_x += 6 * scale;
        }
    }
}

fn render_cut(cut: &Cut, plane: &Plane, requested_px_per_mm: f64) -> Result<DrawnSection> {
    let (u, v, h_name, v_name) = plane_axes(plane);
    let project = |p: V3| [dot(p, u), dot(p, v)];

    let loops_2d: Vec<Vec<[f64; 2]>> = cut
        .loops
        .iter()
        .map(|loop_pts| loop_pts.iter().copied().map(project).collect())
        .collect();

    let mut min_u = f64::INFINITY;
    let mut min_v = f64::INFINITY;
    let mut max_u = f64::NEG_INFINITY;
    let mut max_v = f64::NEG_INFINITY;

    for loop_pts in &loops_2d {
        for pt in loop_pts {
            if pt[0] < min_u { min_u = pt[0]; }
            if pt[1] < min_v { min_v = pt[1]; }
            if pt[0] > max_u { max_u = pt[0]; }
            if pt[1] > max_v { max_v = pt[1]; }
        }
    }

    if !min_u.is_finite() {
        min_u = -10.0;
        max_u = 10.0;
        min_v = -10.0;
        max_v = 10.0;
    }

    let span_u = (max_u - min_u).max(1.0);
    let span_v = (max_v - min_v).max(1.0);

    let margin_left = 16.0;
    let margin_bottom = 14.0;
    let margin_right = 10.0;
    let margin_top = 10.0;

    let width_mm = span_u + margin_left + margin_right;
    let height_mm = span_v + margin_bottom + margin_top;

    let longest = width_mm.max(height_mm);
    let mut px_per_mm = requested_px_per_mm.max(0.5);
    if longest * px_per_mm > 2400.0 {
        px_per_mm = 2400.0 / longest;
    }

    let png_width = (width_mm * px_per_mm).ceil().max(20.0) as usize;
    let png_height = (height_mm * px_per_mm).ceil().max(20.0) as usize;

    let to_px = |p: [f64; 2]| -> [f64; 2] {
        let x = (p[0] - min_u + margin_left) * px_per_mm;
        let y = (height_mm - (p[1] - min_v + margin_bottom)) * px_per_mm;
        [x, y]
    };

    let mut canvas = PixelCanvas::new(png_width, png_height);

    let fill_colour = [47, 92, 150];
    let stroke_colour = [18, 41, 74];

    if !loops_2d.is_empty() {
        let loops_px: Vec<Vec<[f64; 2]>> = loops_2d
            .iter()
            .map(|pts| pts.iter().copied().map(to_px).collect())
            .collect();

        for y in 0..png_height {
            let scan_y = y as f64 + 0.5;
            let mut intercepts = Vec::new();

            for loop_pts in &loops_px {
                let count = loop_pts.len();
                if count < 2 {
                    continue;
                }
                for i in 0..count {
                    let a = loop_pts[i];
                    let b = loop_pts[(i + 1) % count];
                    let y_min = a[1].min(b[1]);
                    let y_max = a[1].max(b[1]);
                    if scan_y >= y_min && scan_y < y_max {
                        let t = (scan_y - a[1]) / (b[1] - a[1]);
                        let x = a[0] + t * (b[0] - a[0]);
                        intercepts.push(x);
                    }
                }
            }

            intercepts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

            for pair in intercepts.chunks(2) {
                if pair.len() == 2 {
                    let start_x = (pair[0].ceil() as isize).clamp(0, png_width as isize) as usize;
                    let end_x = (pair[1].floor() as isize).clamp(0, png_width as isize - 1) as usize;
                    if start_x <= end_x {
                        for x in start_x..=end_x {
                            canvas.set_pixel(x, y, fill_colour);
                        }
                    }
                }
            }
        }

        for loop_pts in &loops_px {
            let count = loop_pts.len();
            if count < 2 {
                continue;
            }
            for i in 0..count {
                let a = loop_pts[i];
                let b = loop_pts[(i + 1) % count];
                canvas.draw_line(a[0], a[1], b[0], b[1], stroke_colour);
            }
        }
    }

    let plane_label = plane.label();
    canvas.draw_string(&plane_label, 10, 8, 2, stroke_colour);

    let axis_indicator = format!("{h_name} >  {v_name} ^");
    canvas.draw_string(
        &axis_indicator,
        10,
        png_height.saturating_sub(18),
        1,
        stroke_colour,
    );

    let bar_len = scale_bar_size(span_u);
    let bar_px = bar_len * px_per_mm;
    let bar_x1 = (png_width as f64) - 12.0;
    let bar_x0 = bar_x1 - bar_px;
    let bar_y = (png_height as f64) - 14.0;

    canvas.draw_line(bar_x0, bar_y, bar_x1, bar_y, stroke_colour);
    canvas.draw_line(bar_x0, bar_y - 3.0, bar_x0, bar_y + 3.0, stroke_colour);
    canvas.draw_line(bar_x1, bar_y - 3.0, bar_x1, bar_y + 3.0, stroke_colour);

    let bar_label = format!("{bar_len:.0} mm");
    let label_offset = (bar_px - bar_label.len() as f64 * 6.0) * 0.5;
    let label_x = (bar_x0 + label_offset).max(bar_x0) as usize;
    let label_y = (bar_y - 12.0).max(0.0) as usize;
    canvas.draw_string(&bar_label, label_x, label_y, 1, stroke_colour);

    let png_bytes = encode_png(canvas.width, canvas.height, &canvas.buffer);

    let mut svg_path_data = String::new();
    for loop_pts in &loops_2d {
        if loop_pts.len() < 2 {
            continue;
        }
        for (idx, pt) in loop_pts.iter().enumerate() {
            let x = pt[0] - min_u + margin_left;
            let y = height_mm - (pt[1] - min_v + margin_bottom);
            svg_path_data.push_str(if idx == 0 { "M " } else { "L " });
            svg_path_data.push_str(&format!("{x:.3} {y:.3} "));
        }
        svg_path_data.push_str("Z ");
    }

    let svg_string = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width_mm:.2}mm\" height=\"{height_mm:.2}mm\" viewBox=\"0 0 {width_mm:.2} {height_mm:.2}\">\n\
         <rect width=\"100%\" height=\"100%\" fill=\"white\"/>\n\
         <path fill=\"#2f5c96\" stroke=\"#12294a\" stroke-width=\"0.2\" fill-rule=\"evenodd\" d=\"{svg_path_data}\"/>\n\
         <text x=\"4\" y=\"6\" font-family=\"sans-serif\" font-size=\"3\" fill=\"#12294a\">{plane_label}</text>\n\
         <text x=\"4\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"2.5\" fill=\"#12294a\">{axis_indicator}</text>\n\
         <line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"#12294a\" stroke-width=\"0.3\"/>\n\
         <text x=\"{:.2}\" y=\"{:.2}\" font-family=\"sans-serif\" font-size=\"2.2\" fill=\"#12294a\">{bar_label}</text>\n\
         </svg>\n",
        height_mm - 2.0,
        width_mm - 10.0 - bar_len,
        height_mm - 4.0,
        width_mm - 10.0,
        height_mm - 4.0,
        width_mm - 10.0 - bar_len * 0.5 - 3.0,
        height_mm - 5.5
    );

    Ok(DrawnSection {
        png_bytes,
        svg_string,
        horizontal_axis: h_name,
        vertical_axis: v_name,
        min_u,
        min_v,
        max_u,
        max_v,
        width_mm,
        height_mm,
        png_width: png_width as u32,
        png_height: png_height as u32,
        px_per_mm,
    })
}

fn scale_bar_size(span: f64) -> f64 {
    let target = 0.3 * span;
    let mut best = 1.0;
    for exp in -1..=4 {
        let base = 10f64.powi(exp);
        for mult in [1.0, 2.0, 5.0] {
            let candidate = mult * base;
            if candidate <= target + 1e-9 && candidate > best {
                best = candidate;
            }
        }
    }
    best
}

fn encode_png(width: usize, height: usize, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * 3 + 1) * height);
    for y in 0..height {
        raw.push(0);
        let row_start = y * width * 3;
        raw.extend_from_slice(&rgb[row_start..row_start + width * 3]);
    }

    let mut out = Vec::with_capacity(raw.len() + 1024);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);

    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&(width as u32).to_be_bytes());
    header.extend_from_slice(&(height as u32).to_be_bytes());
    header.push(8);
    header.push(2);
    header.push(0);
    header.push(0);
    header.push(0);
    chunk(&mut out, b"IHDR", &header);

    let compressed = zlib_stored(&raw);
    chunk(&mut out, b"IDAT", &compressed);

    chunk(&mut out, b"IEND", &[]);
    out
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(&[0x78, 0x01]);
    let mut chunks = data.chunks(65_535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[0x01, 0x00, 0x00, 0xff, 0xff]);
    }
    while let Some(c) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(if last { 1 } else { 0 });
        let len = c.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(c);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for byte in data {
        s1 = (s1 + *byte as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc ^= *byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let checksum = crc32(&out[start..]);
    out.extend_from_slice(&checksum.to_be_bytes());
}

fn char_pattern(c: char) -> [u8; 7] {
    match c {
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111],
        '3' => [0b11111, 0b00010, 0b00100, 0b00010, 0b00001, 0b10001, 0b01110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '=' => [0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '[' => [0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110],
        ']' => [0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100, 0b01000],
        '>' => [0b10000, 0b01000, 0b00100, 0b00010, 0b00100, 0b01000, 0b10000],
        '^' => [0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000],
        'x' => [0b00000, 0b00000, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001],
        'y' => [0b00000, 0b00000, 0b10001, 0b10001, 0b01111, 0b00001, 0b01110],
        'z' => [0b00000, 0b00000, 0b11111, 0b00010, 0b00100, 0b01000, 0b11111],
        'm' => [0b00000, 0b00000, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
        'u' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b10011, 0b01101],
        'v' => [0b00000, 0b00000, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'n' => [0b00000, 0b00000, 0b10110, 0b11001, 0b10001, 0b10001, 0b10001],
        'a' => [0b00000, 0b00000, 0b01110, 0b00001, 0b01111, 0b10001, 0b01111],
        't' => [0b00100, 0b00100, 0b11110, 0b00100, 0b00100, 0b00101, 0b00010],
        _ => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000],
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

fn plane_tag(plane: &Plane) -> String {
    let raw = plane.label();
    let mut tag = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '-') {
            tag.push(c);
        } else {
            tag.push('_');
        }
    }
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_plane_object_with_axis() {
        let args = json!({
            "plane": { "axis": "z", "at": 10.5 }
        });
        let planes = planes_from_args(args.as_object().unwrap()).unwrap();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(planes[0].offset, 10.5);
    }

    #[test]
    fn parses_axis_and_at_top_level() {
        let args = json!({ "axis": "y", "at": -4.0 });
        let planes = planes_from_args(args.as_object().unwrap()).unwrap();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0].normal, [0.0, 1.0, 0.0]);
        assert_eq!(planes[0].offset, -4.0);
    }

    #[test]
    fn parses_normal_and_offset() {
        let args = json!({
            "normal": [0.0, 0.0, 2.0],
            "offset": 5.0
        });
        let planes = planes_from_args(args.as_object().unwrap()).unwrap();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(planes[0].offset, 5.0);
    }

    #[test]
    fn parses_plane_string() {
        let args = json!({ "plane": "x = 2.5" });
        let planes = planes_from_args(args.as_object().unwrap()).unwrap();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0].normal, [1.0, 0.0, 0.0]);
        assert_eq!(planes[0].offset, 2.5);
    }

    #[test]
    fn parses_shorthand_axis_value() {
        let args = json!({ "z": 12.0 });
        let planes = planes_from_args(args.as_object().unwrap()).unwrap();
        assert_eq!(planes.len(), 1);
        assert_eq!(planes[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(planes[0].offset, 12.0);
    }

    #[test]
    fn errors_when_no_plane_provided() {
        let args = json!({});
        assert!(planes_from_args(args.as_object().unwrap()).is_err());
    }

    #[test]
    fn renders_cut_of_cube() {
        let mesh = crate::mesh::fixtures::cube(10.0);
        let plane = Plane::axis("z", 5.0).unwrap();
        let cut = slice::cut(&mesh, &plane);
        let drawn = render_cut(&cut, &plane, 8.0).unwrap();
        assert_eq!(drawn.horizontal_axis, "x");
        assert_eq!(drawn.vertical_axis, "y");
        assert!((drawn.min_u - 0.0).abs() < 1e-4);
        assert!((drawn.max_u - 10.0).abs() < 1e-4);
        assert_eq!(&drawn.png_bytes[..8], &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]);
        assert!(drawn.svg_string.contains("<svg"));
        assert!(drawn.svg_string.contains("z=5"));
    }
}
