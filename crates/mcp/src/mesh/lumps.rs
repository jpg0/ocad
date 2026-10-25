use std::collections::HashMap;

use kernel_host::geometry::Mesh;
use serde::Serialize;

use super::{cross, dot, sub, triangle, triangle_area, V3};
use crate::util::UnionFind;

#[derive(Serialize)]
pub struct Lump {
    pub volume: f64,
    pub area: f64,
    pub watertight: bool,
    pub open_edges: usize,
    pub triangles: usize,
    pub bounds: (V3, V3),
    pub centroid: V3,
    pub centroid_basis: &'static str,
}

struct Component {
    triangles: Vec<usize>,
    signed_volume: f64,
    area: f64,
    watertight: bool,
    open_edges: usize,
    bounds: (V3, V3),
    volume_centroid: Option<V3>,
    area_centroid: V3,
}

/// Split a mesh into lumps of material. A connected surface is not a lump: a
/// hollow shell is one lump whose inner surface is a cavity, so a closed
/// component with negative signed volume is folded into the smallest closed
/// component that contains it.
pub fn split(mesh: &Mesh) -> Vec<Lump> {
    if mesh.triangles.is_empty() {
        return Vec::new();
    }
    let components = components(mesh);
    let mut used = vec![false; components.len()];
    let mut lumps: Vec<Lump> = Vec::new();

    let mut order: Vec<usize> = (0..components.len()).collect();
    order.sort_by(|&a, &b| {
        components[a]
            .signed_volume
            .abs()
            .partial_cmp(&components[b].signed_volume.abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for &inner in &order {
        if used[inner] {
            continue;
        }
        let component = &components[inner];
        if component.watertight && component.signed_volume < 0.0 {
            let point = component.volume_centroid.unwrap_or(component.area_centroid);
            let container = order
                .iter()
                .filter(|&&candidate| {
                    candidate != inner
                        && !used[candidate]
                        && components[candidate].watertight
                        && components[candidate].signed_volume > 0.0
                        && contains(mesh, &components[candidate], point)
                })
                .min_by(|&&a, &&b| {
                    components[a]
                        .signed_volume
                        .partial_cmp(&components[b].signed_volume)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            if let Some(&outer) = container {
                used[inner] = true;
                used[outer] = true;
                let volume = components[outer].signed_volume + component.signed_volume;
                let outer_centroid = components[outer].volume_centroid.unwrap_or([0.0; 3]);
                let inner_centroid = component.volume_centroid.unwrap_or([0.0; 3]);
                let centroid = if volume.abs() > 1e-9 {
                    [
                        (outer_centroid[0] * components[outer].signed_volume
                            + inner_centroid[0] * component.signed_volume)
                            / volume,
                        (outer_centroid[1] * components[outer].signed_volume
                            + inner_centroid[1] * component.signed_volume)
                            / volume,
                        (outer_centroid[2] * components[outer].signed_volume
                            + inner_centroid[2] * component.signed_volume)
                            / volume,
                    ]
                } else {
                    components[outer].area_centroid
                };
                lumps.push(Lump {
                    volume,
                    area: components[outer].area + component.area,
                    watertight: true,
                    open_edges: 0,
                    triangles: components[outer].triangles.len() + component.triangles.len(),
                    bounds: union_bounds(components[outer].bounds, component.bounds),
                    centroid,
                    centroid_basis: "volume",
                });
                continue;
            }
        }

        used[inner] = true;
        let (centroid, basis) = match component.volume_centroid {
            Some(centroid) if component.watertight && component.signed_volume > 0.0 => {
                (centroid, "volume")
            }
            _ => (component.area_centroid, "area"),
        };
        lumps.push(Lump {
            volume: if component.watertight {
                component.signed_volume.abs()
            } else {
                0.0
            },
            area: component.area,
            watertight: component.watertight,
            open_edges: component.open_edges,
            triangles: component.triangles.len(),
            bounds: component.bounds,
            centroid,
            centroid_basis: basis,
        });
    }

    lumps.sort_by(|a, b| {
        b.volume
            .partial_cmp(&a.volume)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.area
                    .partial_cmp(&a.area)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });
    lumps
}

fn union_bounds(a: (V3, V3), b: (V3, V3)) -> (V3, V3) {
    (
        [a.0[0].min(b.0[0]), a.0[1].min(b.0[1]), a.0[2].min(b.0[2])],
        [a.1[0].max(b.1[0]), a.1[1].max(b.1[1]), a.1[2].max(b.1[2])],
    )
}

fn contains(mesh: &Mesh, component: &Component, point: V3) -> bool {
    let direction = [0.3714, 0.5571, 0.7428];
    let mut hits = 0usize;
    for &index in &component.triangles {
        let (a, b, c) = triangle(mesh, index);
        if ray_triangle(point, direction, a, b, c) {
            hits += 1;
        }
    }
    hits % 2 == 1
}

fn ray_triangle(origin: V3, direction: V3, a: V3, b: V3, c: V3) -> bool {
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let p = cross(direction, edge2);
    let determinant = dot(edge1, p);
    if determinant.abs() < 1e-12 {
        return false;
    }
    let inverse = 1.0 / determinant;
    let tvec = sub(origin, a);
    let u = dot(tvec, p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = cross(tvec, edge1);
    let v = dot(direction, q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    dot(edge2, q) * inverse > 1e-9
}

fn components(mesh: &Mesh) -> Vec<Component> {
    let mut uf = UnionFind::new(mesh.triangles.len());
    let mut owner: HashMap<(u32, u32), usize> = HashMap::new();
    for (index, t) in mesh.triangles.iter().enumerate() {
        for (from, to) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
            if let Some(&first) = owner.get(&(lo, hi)) {
                uf.union(first, index);
            } else {
                owner.insert((lo, hi), index);
            }
        }
    }

    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for index in 0..mesh.triangles.len() {
        groups.entry(uf.find(index)).or_default().push(index);
    }
    groups.into_values().map(|t| measure(mesh, &t)).collect()
}

fn measure(mesh: &Mesh, triangles: &[usize]) -> Component {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    let mut volume = 0.0;
    let mut volume_centroid = [0.0f64; 3];
    let mut area = 0.0;
    let mut area_centroid = [0.0f64; 3];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];

    for &index in triangles {
        let t = mesh.triangles[index];
        let (a, b, c) = triangle(mesh, index);
        for (from, to) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (edge_lo, edge_hi) = if from <= to { (from, to) } else { (to, from) };
            *edges.entry((edge_lo, edge_hi)).or_default() += 1;
        }
        for vertex in [a, b, c] {
            for axis in 0..3 {
                lo[axis] = lo[axis].min(vertex[axis]);
                hi[axis] = hi[axis].max(vertex[axis]);
            }
        }
        let tri_area = triangle_area(a, b, c);
        area += tri_area;
        let tri_centroid = [
            (a[0] + b[0] + c[0]) / 3.0,
            (a[1] + b[1] + c[1]) / 3.0,
            (a[2] + b[2] + c[2]) / 3.0,
        ];
        for axis in 0..3 {
            area_centroid[axis] += tri_centroid[axis] * tri_area;
        }

        let tet_volume = dot(a, cross(b, c)) / 6.0;
        volume += tet_volume;
        let tet_centroid = [
            (a[0] + b[0] + c[0]) / 4.0,
            (a[1] + b[1] + c[1]) / 4.0,
            (a[2] + b[2] + c[2]) / 4.0,
        ];
        for axis in 0..3 {
            volume_centroid[axis] += tet_centroid[axis] * tet_volume;
        }
    }

    let open_edges = edges.values().filter(|&&n| n == 1).count();
    let non_manifold = edges.values().filter(|&&n| n > 2).count();
    let watertight = open_edges == 0 && non_manifold == 0;

    Component {
        triangles: triangles.to_vec(),
        signed_volume: volume,
        area,
        watertight,
        open_edges,
        bounds: (lo, hi),
        volume_centroid: if volume.abs() > 1e-9 {
            Some([
                volume_centroid[0] / volume,
                volume_centroid[1] / volume,
                volume_centroid[2] / volume,
            ])
        } else {
            None
        },
        area_centroid: if area > 1e-12 {
            [
                area_centroid[0] / area,
                area_centroid[1] / area,
                area_centroid[2] / area,
            ]
        } else {
            [0.0; 3]
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::fixtures::{hollow_cube, two_cubes};

    #[test]
    fn two_parts_are_two_lumps() {
        let lumps = split(&two_cubes(10.0, 5.0));
        assert_eq!(lumps.len(), 2);
        assert!(lumps.iter().all(|l| l.watertight));
        assert!((lumps[0].volume - 1000.0).abs() < 1e-6);
        assert!((lumps[1].volume - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn a_shell_is_one_lump() {
        let lumps = split(&hollow_cube(20.0, 2.0));
        assert_eq!(lumps.len(), 1);
        let expected = 20.0f64.powi(3) - 16.0f64.powi(3);
        assert!(
            (lumps[0].volume - expected).abs() < 1e-6,
            "{:?}",
            lumps[0].volume
        );
    }
}
