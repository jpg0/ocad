use std::collections::{HashMap, HashSet};

use kernel_host::geometry::Mesh;
use serde::Serialize;

use super::{bounds, signed_volume, triangle, triangle_area, V3};
use crate::util::UnionFind;

#[derive(Clone, Serialize)]
pub struct EdgeSample {
    pub a: V3,
    pub b: V3,
}

#[derive(Serialize)]
pub struct MeshReport {
    pub vertices: usize,
    pub triangles: usize,
    pub bounds: Option<(V3, V3)>,
    pub volume: f64,
    pub signed_volume: f64,
    pub watertight: bool,
    pub winding_consistent: bool,
    pub open_edges: usize,
    pub non_manifold_edges: usize,
    pub inconsistent_edges: usize,
    pub degenerate_triangles: usize,
    pub bodies: usize,
    pub euler_characteristic: i64,
    pub open_samples: Vec<EdgeSample>,
    pub non_manifold_samples: Vec<EdgeSample>,
}

#[derive(Default, Clone, Copy)]
struct Use {
    total: u32,
    forward: u32,
}

pub fn check(mesh: &Mesh, list: usize) -> MeshReport {
    let mut edges: HashMap<(u32, u32), Use> = HashMap::new();
    let mut degenerate = 0usize;
    let mut used_vertices: HashSet<u32> = HashSet::new();

    for index in 0..mesh.triangles.len() {
        let t = mesh.triangles[index];
        let (a, b, c) = triangle(mesh, index);
        used_vertices.extend(t.iter().copied());
        if triangle_area(a, b, c) <= 1e-12 {
            degenerate += 1;
        }
        for (from, to) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
            let entry = edges.entry((lo, hi)).or_default();
            entry.total += 1;
            if from == lo && to == hi {
                entry.forward += 1;
            }
        }
    }

    let mut open = Vec::new();
    let mut non_manifold = Vec::new();
    let mut inconsistent = 0usize;
    for (&(a, b), use_) in &edges {
        if use_.total == 1 {
            open.push((a, b));
        } else if use_.total > 2 {
            non_manifold.push((a, b));
        } else if use_.total == 2 && use_.forward != 1 {
            inconsistent += 1;
        }
    }

    let positions = |list: &[(u32, u32)], limit: usize| -> Vec<EdgeSample> {
        list.iter()
            .take(limit)
            .map(|&(a, b)| EdgeSample {
                a: mesh.vertices[a as usize],
                b: mesh.vertices[b as usize],
            })
            .collect()
    };

    MeshReport {
        vertices: mesh.vertices.len(),
        triangles: mesh.triangles.len(),
        bounds: bounds(mesh),
        volume: signed_volume(mesh).abs(),
        signed_volume: signed_volume(mesh),
        watertight: open.is_empty() && non_manifold.is_empty(),
        winding_consistent: inconsistent == 0 && non_manifold.is_empty(),
        open_edges: open.len(),
        non_manifold_edges: non_manifold.len(),
        inconsistent_edges: inconsistent,
        degenerate_triangles: degenerate,
        bodies: bodies(mesh),
        euler_characteristic: used_vertices.len() as i64 - edges.len() as i64
            + mesh.triangles.len() as i64,
        open_samples: positions(&open, list),
        non_manifold_samples: positions(&non_manifold, list),
    }
}

pub fn bodies(mesh: &Mesh) -> usize {
    if mesh.triangles.is_empty() {
        return 0;
    }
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
    let mut roots: HashSet<usize> = HashSet::new();
    for index in 0..mesh.triangles.len() {
        roots.insert(uf.find(index));
    }
    roots.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::fixtures::{cube, cube_missing_top, two_cubes};

    #[test]
    fn closed_cube_is_clean() {
        let report = check(&cube(10.0), 5);
        assert!(report.watertight);
        assert!(report.winding_consistent);
        assert_eq!(report.open_edges, 0);
        assert_eq!(report.non_manifold_edges, 0);
        assert_eq!(report.inconsistent_edges, 0);
        assert_eq!(report.bodies, 1);
        assert_eq!(report.euler_characteristic, 2);
        assert!((report.volume - 1000.0).abs() < 1e-6);
    }

    #[test]
    fn missing_top_is_open() {
        let report = check(&cube_missing_top(10.0), 5);
        assert!(!report.watertight);
        assert_eq!(report.open_edges, 4);
        assert_eq!(report.open_samples.len(), 4);
    }

    #[test]
    fn two_cubes_are_two_bodies() {
        assert_eq!(bodies(&two_cubes(10.0, 5.0)), 2);
    }
}
