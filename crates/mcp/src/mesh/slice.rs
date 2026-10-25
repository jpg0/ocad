use std::collections::HashMap;

use kernel_host::geometry::Mesh;

use super::{cross, dot, extent, lerp, normalize, scale, sub, V3};

#[derive(Clone, Copy, Debug)]
pub struct Plane {
    pub normal: V3,
    pub offset: f64,
}

impl Plane {
    pub fn new(normal: V3, offset: f64) -> Self {
        Self {
            normal: normalize(normal),
            offset,
        }
    }

    pub fn axis(name: &str, at: f64) -> Option<Self> {
        let normal = match name {
            "x" => [1.0, 0.0, 0.0],
            "y" => [0.0, 1.0, 0.0],
            "z" => [0.0, 0.0, 1.0],
            _ => return None,
        };
        Some(Self { normal, offset: at })
    }

    pub fn signed_distance(&self, point: V3) -> f64 {
        dot(self.normal, point) - self.offset
    }

    pub fn label(&self) -> String {
        for (name, axis) in [
            ("x", [1.0, 0.0, 0.0]),
            ("y", [0.0, 1.0, 0.0]),
            ("z", [0.0, 0.0, 1.0]),
        ] {
            if (self.normal[0] - axis[0]).abs() < 1e-9
                && (self.normal[1] - axis[1]).abs() < 1e-9
                && (self.normal[2] - axis[2]).abs() < 1e-9
            {
                return format!("{name}={}", number(self.offset));
            }
        }
        format!(
            "n=[{},{},{}] at {}",
            number(self.normal[0]),
            number(self.normal[1]),
            number(self.normal[2]),
            number(self.offset)
        )
    }
}

fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[derive(Clone)]
pub struct Cut {
    pub loops: Vec<Vec<V3>>,
    pub signed_area: f64,
    pub perimeter: f64,
    pub segments: usize,
    pub open_chains: usize,
    pub coplanar_triangles: usize,
    pub bbox: Option<(V3, V3)>,
    pub basis: (V3, V3),
}

impl Cut {
    pub fn area(&self) -> f64 {
        self.signed_area.abs()
    }
}

fn basis(normal: V3) -> (V3, V3) {
    let helper = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let u = normalize(cross(helper, normal));
    let v = cross(normal, u);
    (u, v)
}

type Key = (i64, i64);

struct Segment {
    a: V3,
    b: V3,
    ka: Key,
    kb: Key,
}

pub fn cut(mesh: &Mesh, plane: &Plane) -> Cut {
    let (u, v) = basis(plane.normal);
    let tolerance = 1e-6 * extent(mesh);
    let inverse = 1.0 / tolerance;
    let key = |p: V3| -> Key {
        (
            (dot(p, u) * inverse).round() as i64,
            (dot(p, v) * inverse).round() as i64,
        )
    };

    let mut segments: Vec<Segment> = Vec::new();
    let mut coplanar = 0usize;

    for index in 0..mesh.triangles.len() {
        let t = mesh.triangles[index];
        let p = [
            mesh.vertices[t[0] as usize],
            mesh.vertices[t[1] as usize],
            mesh.vertices[t[2] as usize],
        ];
        let d = [
            plane.signed_distance(p[0]),
            plane.signed_distance(p[1]),
            plane.signed_distance(p[2]),
        ];
        if d.iter().all(|x| x.abs() <= tolerance) {
            coplanar += 1;
            continue;
        }
        if d.iter().all(|x| *x > tolerance) || d.iter().all(|x| *x < -tolerance) {
            continue;
        }

        let mut points: HashMap<Key, V3> = HashMap::new();
        for i in 0..3 {
            let j = (i + 1) % 3;
            if d[i].abs() <= tolerance {
                points.insert(key(p[i]), p[i]);
            }
            if (d[i] < -tolerance && d[j] > tolerance) || (d[i] > tolerance && d[j] < -tolerance) {
                let t_ratio = d[i] / (d[i] - d[j]);
                let point = lerp(p[i], p[j], t_ratio);
                points.insert(key(point), point);
            }
        }
        if points.len() < 2 {
            continue;
        }

        let candidates: Vec<V3> = points.into_values().collect();
        let mut best = (candidates[0], candidates[1]);
        let mut best_distance = 0.0;
        for i in 0..candidates.len() {
            for j in (i + 1)..candidates.len() {
                let distance = dot(
                    sub(candidates[i], candidates[j]),
                    sub(candidates[i], candidates[j]),
                );
                if distance > best_distance {
                    best_distance = distance;
                    best = (candidates[i], candidates[j]);
                }
            }
        }
        if best_distance.sqrt() <= tolerance {
            continue;
        }
        let face_normal = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        let along = cross(plane.normal, face_normal);
        let (a, b) = if dot(sub(best.1, best.0), along) < 0.0 {
            (best.1, best.0)
        } else {
            best
        };
        segments.push(Segment {
            a,
            b,
            ka: key(a),
            kb: key(b),
        });
    }

    let segment_count = segments.len();
    let mut adjacency: HashMap<Key, Vec<usize>> = HashMap::new();
    for (index, segment) in segments.iter().enumerate() {
        adjacency.entry(segment.ka).or_default().push(index);
    }

    let mut used = vec![false; segment_count];
    let mut loops: Vec<Vec<V3>> = Vec::new();
    let mut open_chains = 0usize;
    for start in 0..segment_count {
        if used[start] {
            continue;
        }
        used[start] = true;
        let first = &segments[start];
        let start_key = first.ka;
        let mut current = first.kb;
        let mut points = vec![first.a, first.b];
        let mut guard = 0usize;
        while current != start_key && guard <= segment_count {
            guard += 1;
            let Some(candidates) = adjacency.get(&current) else {
                break;
            };
            let Some(&next) = candidates.iter().find(|&&i| !used[i]) else {
                break;
            };
            used[next] = true;
            let segment = &segments[next];
            points.push(segment.b);
            current = segment.kb;
        }
        if points.len() >= 3 && current == start_key {
            loops.push(points);
        } else {
            open_chains += 1;
        }
    }

    let mut signed_area = 0.0;
    let mut perimeter = 0.0;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for points in &loops {
        let mut sum = [0.0; 3];
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            let c = cross(a, b);
            sum[0] += c[0];
            sum[1] += c[1];
            sum[2] += c[2];
            perimeter += dot(sub(b, a), sub(b, a)).sqrt();
            for k in 0..3 {
                lo[k] = lo[k].min(a[k]);
                hi[k] = hi[k].max(a[k]);
            }
        }
        signed_area += dot(sum, plane.normal) * 0.5;
    }

    Cut {
        loops,
        signed_area,
        perimeter,
        segments: segment_count,
        open_chains,
        coplanar_triangles: coplanar,
        bbox: if lo[0].is_finite() {
            Some((lo, hi))
        } else {
            None
        },
        basis: (u, v),
    }
}

fn project(points: &[Vec<V3>], u: V3, v: V3) -> Vec<Vec<[f64; 2]>> {
    points
        .iter()
        .map(|loop_points| {
            loop_points
                .iter()
                .map(|p| [dot(*p, u), dot(*p, v)])
                .collect()
        })
        .collect()
}

fn inside(polygons: &[Vec<[f64; 2]>], point: [f64; 2]) -> bool {
    let mut inside = false;
    for polygon in polygons {
        let n = polygon.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = polygon[i];
            let b = polygon[(i + 1) % n];
            if (a[1] > point[1]) != (b[1] > point[1]) {
                let x = a[0] + (point[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                if point[0] < x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

fn ray_hit(
    polygons: &[Vec<[f64; 2]>],
    origin: [f64; 2],
    direction: [f64; 2],
    reach: f64,
) -> Option<f64> {
    let mut best = f64::INFINITY;
    for polygon in polygons {
        let n = polygon.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = polygon[i];
            let b = polygon[(i + 1) % n];
            let ex = b[0] - a[0];
            let ey = b[1] - a[1];
            let denominator = direction[0] * ey - direction[1] * ex;
            if denominator.abs() < 1e-12 {
                continue;
            }
            let wx = a[0] - origin[0];
            let wy = a[1] - origin[1];
            let t = (wx * ey - wy * ex) / denominator;
            let s = (wx * direction[1] - wy * direction[0]) / denominator;
            if t > 1e-6 && t <= reach && (-1e-9..=1.0 + 1e-9).contains(&s) {
                best = best.min(t);
            }
        }
    }
    if best.is_finite() {
        Some(best)
    } else {
        None
    }
}

/// The thinnest wall in the section, and where it is, in model coordinates.
pub fn thickness(cut: &Cut, plane: &Plane, step: f64, reach: f64) -> Option<(f64, V3)> {
    if cut.loops.is_empty() {
        return None;
    }
    let (u, v) = cut.basis;
    let polygons = project(&cut.loops, u, v);
    let origin = scale(plane.normal, plane.offset);
    let mut best = f64::INFINITY;
    let mut best_point = None;

    for polygon in &polygons {
        let n = polygon.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let a = polygon[i];
            let b = polygon[(i + 1) % n];
            let ex = b[0] - a[0];
            let ey = b[1] - a[1];
            let length = (ex * ex + ey * ey).sqrt();
            if length <= 1e-12 {
                continue;
            }
            let samples = (length / step).ceil().max(1.0) as usize;
            let tangent = [ex / length, ey / length];
            for j in 0..samples {
                let t = (j as f64 + 0.5) / samples as f64;
                let p = [a[0] + ex * t, a[1] + ey * t];
                for normal in [[-tangent[1], tangent[0]], [tangent[1], -tangent[0]]] {
                    let probe = [p[0] + normal[0] * 1e-4, p[1] + normal[1] * 1e-4];
                    if !inside(&polygons, probe) {
                        continue;
                    }
                    if let Some(distance) = ray_hit(&polygons, probe, normal, reach) {
                        if distance < best {
                            best = distance;
                            let at = [
                                origin[0] + u[0] * probe[0] + v[0] * probe[1],
                                origin[1] + u[1] * probe[0] + v[1] * probe[1],
                                origin[2] + u[2] * probe[0] + v[2] * probe[1],
                            ];
                            best_point = Some(at);
                        }
                    }
                }
            }
        }
    }

    best_point.map(|point| (best, point))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::fixtures::cube;

    #[test]
    fn mid_cube_section_is_a_square() {
        let mesh = cube(10.0);
        let plane = Plane::axis("z", 5.0).unwrap();
        let cut = cut(&mesh, &plane);
        assert_eq!(cut.loops.len(), 1);
        assert!((cut.area() - 100.0).abs() < 1e-6);
        assert!((cut.perimeter - 40.0).abs() < 1e-6);
        assert_eq!(cut.open_chains, 0);
        let (thin, _) = thickness(&cut, &plane, 0.5, 100.0).unwrap();
        assert!((thin - 10.0).abs() < 1e-3, "thickness was {thin}");
    }

    #[test]
    fn section_outside_is_empty() {
        let cut = cut(&cube(10.0), &Plane::axis("z", 20.0).unwrap());
        assert!(cut.loops.is_empty());
    }
}
