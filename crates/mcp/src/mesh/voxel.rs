use std::cmp::Reverse;
use std::collections::BinaryHeap;

use anyhow::{bail, Result};
use kernel_host::geometry::Mesh;
use serde::Serialize;

use super::{bounds, cross, dot, sub, V3};

pub struct Grid {
    pub origin: V3,
    pub pitch: f64,
    pub dims: [usize; 3],
    pub solid: Vec<u8>,
}

impl Grid {
    pub fn cells(&self) -> usize {
        self.solid.len()
    }

    pub fn index(&self, i: usize, j: usize, k: usize) -> usize {
        (k * self.dims[1] + j) * self.dims[0] + i
    }

    pub fn coords(&self, index: usize) -> [usize; 3] {
        let i = index % self.dims[0];
        let j = (index / self.dims[0]) % self.dims[1];
        let k = index / (self.dims[0] * self.dims[1]);
        [i, j, k]
    }

    pub fn center(&self, i: usize, j: usize, k: usize) -> V3 {
        [
            self.origin[0] + (i as f64 + 0.5) * self.pitch,
            self.origin[1] + (j as f64 + 0.5) * self.pitch,
            self.origin[2] + (k as f64 + 0.5) * self.pitch,
        ]
    }

    pub fn is_solid(&self, i: usize, j: usize, k: usize) -> bool {
        self.solid[self.index(i, j, k)] != 0
    }

    pub fn cell_of(&self, point: V3) -> Result<[usize; 3]> {
        let mut cell = [0usize; 3];
        for axis in 0..3 {
            let raw = ((point[axis] - self.origin[axis]) / self.pitch).floor();
            if !(raw >= 0.0 && raw < self.dims[axis] as f64) {
                bail!(
                    "point {:?} is outside the voxel grid; it spans {:?} to {:?}",
                    point,
                    self.origin,
                    [
                        self.origin[0] + self.dims[0] as f64 * self.pitch,
                        self.origin[1] + self.dims[1] as f64 * self.pitch,
                        self.origin[2] + self.dims[2] as f64 * self.pitch,
                    ]
                );
            }
            cell[axis] = raw as usize;
        }
        Ok(cell)
    }
}

pub fn rasterize(mesh: &Mesh, pitch: f64, max_cells: usize) -> Result<Grid> {
    if !pitch.is_finite() || pitch <= 0.0 {
        bail!("pitch must be positive");
    }
    let (lo, hi) = match bounds(mesh) {
        Some(bounds) => bounds,
        None => bail!("the mesh is empty"),
    };
    let mut dims = [0usize; 3];
    for axis in 0..3 {
        dims[axis] = (((hi[axis] - lo[axis]) / pitch).ceil() as usize).saturating_add(3);
    }
    let cells = dims[0]
        .checked_mul(dims[1])
        .and_then(|n| n.checked_mul(dims[2]))
        .unwrap_or(usize::MAX);
    if cells > max_cells {
        let minimum = (((hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2]) / max_cells as f64)
            .cbrt())
        .max(pitch);
        bail!(
            "a {} mm voxel grid is {cells} cells, over the {max_cells} cap; \
             raise `pitch` to about {minimum:.2} mm or raise `max_cells`",
            pitch
        );
    }

    let origin = [lo[0] - pitch, lo[1] - pitch, lo[2] - pitch];
    let half = [pitch * 0.5; 3];
    let mut solid = vec![0u8; cells];

    for index in 0..mesh.triangles.len() {
        let t = mesh.triangles[index];
        let a = mesh.vertices[t[0] as usize];
        let b = mesh.vertices[t[1] as usize];
        let c = mesh.vertices[t[2] as usize];
        let mut start = [0usize; 3];
        let mut end = [0usize; 3];
        for axis in 0..3 {
            let min = a[axis].min(b[axis]).min(c[axis]);
            let max = a[axis].max(b[axis]).max(c[axis]);
            start[axis] = (((min - origin[axis]) / pitch).floor() as isize).max(0) as usize;
            end[axis] = ((((max - origin[axis]) / pitch).floor() as isize)
                .min(dims[axis] as isize - 1))
            .max(0) as usize;
        }
        for i in start[0]..=end[0] {
            for j in start[1]..=end[1] {
                for k in start[2]..=end[2] {
                    let center = [
                        origin[0] + (i as f64 + 0.5) * pitch,
                        origin[1] + (j as f64 + 0.5) * pitch,
                        origin[2] + (k as f64 + 0.5) * pitch,
                    ];
                    if tri_box([a, b, c], center, half) {
                        solid[(k * dims[1] + j) * dims[0] + i] = 1;
                    }
                }
            }
        }
    }

    let mut grid = Grid {
        origin,
        pitch,
        dims,
        solid,
    };
    classify_interior(&mut grid, mesh);
    Ok(grid)
}

/// The surface voxels alone leave the solid's interior looking like air. Label
/// the non-wall cells, and mark a component as solid when one of its cells is
/// inside the mesh; a component outside that does not touch the grid boundary
/// is a real cavity and stays air.
fn classify_interior(grid: &mut Grid, mesh: &Mesh) {
    let mut component = vec![0u32; grid.solid.len()];
    let mut next = 0u32;
    let [di, dj, dk] = grid.dims;

    for start in 0..grid.solid.len() {
        if grid.solid[start] != 0 || component[start] != 0 {
            continue;
        }
        next += 1;
        let mut stack = vec![start];
        component[start] = next;
        let mut representative = start;
        let mut touches_boundary = false;
        while let Some(index) = stack.pop() {
            let [i, j, k] = grid.coords(index);
            if i == 0 || j == 0 || k == 0 || i == di - 1 || j == dj - 1 || k == dk - 1 {
                touches_boundary = true;
            }
            if index < representative {
                representative = index;
            }
            for (ni, nj, nk) in neighbours(i, j, k, grid.dims) {
                let next_index = grid.index(ni, nj, nk);
                if grid.solid[next_index] == 0 && component[next_index] == 0 {
                    component[next_index] = next;
                    stack.push(next_index);
                }
            }
        }
        if touches_boundary {
            continue;
        }
        let [i, j, k] = grid.coords(representative);
        if inside_mesh(mesh, grid.center(i, j, k)) {
            for (slot, id) in grid.solid.iter_mut().zip(component.iter()) {
                if *id == next {
                    *slot = 1;
                }
            }
        }
    }
}

/// Ray parity along a direction chosen to miss grid-aligned edges.
fn inside_mesh(mesh: &Mesh, point: V3) -> bool {
    let direction = [0.3714, 0.5571, 0.7428];
    let mut hits = 0usize;
    for index in 0..mesh.triangles.len() {
        let t = mesh.triangles[index];
        let a = mesh.vertices[t[0] as usize];
        let b = mesh.vertices[t[1] as usize];
        let c = mesh.vertices[t[2] as usize];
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

fn tri_box(triangle: [V3; 3], center: V3, half: V3) -> bool {
    let v = [
        sub(triangle[0], center),
        sub(triangle[1], center),
        sub(triangle[2], center),
    ];
    for axis in 0..3 {
        let min = v[0][axis].min(v[1][axis]).min(v[2][axis]);
        let max = v[0][axis].max(v[1][axis]).max(v[2][axis]);
        if min > half[axis] || max < -half[axis] {
            return false;
        }
    }

    let edges = [sub(v[1], v[0]), sub(v[2], v[1]), sub(v[0], v[2])];
    let normal = cross(edges[0], edges[1]);
    let radius = half[0] * normal[0].abs() + half[1] * normal[1].abs() + half[2] * normal[2].abs();
    if dot(normal, v[0]).abs() > radius {
        return false;
    }

    for i in 0..3 {
        let mut axis = [0.0; 3];
        axis[i] = 1.0;
        for edge in &edges {
            let separating = cross(axis, *edge);
            let min = dot(v[0], separating)
                .min(dot(v[1], separating))
                .min(dot(v[2], separating));
            let max = dot(v[0], separating)
                .max(dot(v[1], separating))
                .max(dot(v[2], separating));
            let radius = half[0] * separating[0].abs()
                + half[1] * separating[1].abs()
                + half[2] * separating[2].abs();
            if min > radius || max < -radius {
                return false;
            }
        }
    }
    true
}

/// Air cells reachable from the boundary of the padded grid.
pub fn outside_air(grid: &Grid) -> Vec<u8> {
    let mut seen = vec![0u8; grid.solid.len()];
    let mut stack: Vec<usize> = Vec::new();
    let [di, dj, dk] = grid.dims;
    for k in 0..dk {
        for j in 0..dj {
            for i in 0..di {
                let on_boundary =
                    i == 0 || j == 0 || k == 0 || i == di - 1 || j == dj - 1 || k == dk - 1;
                if !on_boundary {
                    continue;
                }
                let index = grid.index(i, j, k);
                if grid.solid[index] == 0 && seen[index] == 0 {
                    seen[index] = 1;
                    stack.push(index);
                }
            }
        }
    }

    while let Some(index) = stack.pop() {
        let [i, j, k] = grid.coords(index);
        for (di_, dj_, dk_) in neighbours(i, j, k, grid.dims) {
            let next = grid.index(di_, dj_, dk_);
            if grid.solid[next] == 0 && seen[next] == 0 {
                seen[next] = 1;
                stack.push(next);
            }
        }
    }
    seen
}

fn neighbours(i: usize, j: usize, k: usize, dims: [usize; 3]) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::with_capacity(6);
    if i > 0 {
        out.push((i - 1, j, k));
    }
    if i + 1 < dims[0] {
        out.push((i + 1, j, k));
    }
    if j > 0 {
        out.push((i, j - 1, k));
    }
    if j + 1 < dims[1] {
        out.push((i, j + 1, k));
    }
    if k > 0 {
        out.push((i, j, k - 1));
    }
    if k + 1 < dims[2] {
        out.push((i, j, k + 1));
    }
    out
}

#[derive(Serialize)]
pub struct Void {
    pub cells: usize,
    pub volume: f64,
    pub centroid: V3,
    pub bounds: (V3, V3),
}

/// Air that is enclosed: not solid, and not reachable from the outside.
pub fn voids(grid: &Grid, outside: &[u8]) -> Vec<Void> {
    let mut visited = vec![0u8; grid.solid.len()];
    let mut voids = Vec::new();
    for start in 0..grid.solid.len() {
        if grid.solid[start] != 0 || outside[start] != 0 || visited[start] != 0 {
            continue;
        }
        let mut stack = vec![start];
        visited[start] = 1;
        let mut cells = 0usize;
        let mut sum = [0.0; 3];
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        while let Some(index) = stack.pop() {
            let [i, j, k] = grid.coords(index);
            let center = grid.center(i, j, k);
            cells += 1;
            for axis in 0..3 {
                sum[axis] += center[axis];
                lo[axis] = lo[axis].min(center[axis]);
                hi[axis] = hi[axis].max(center[axis]);
            }
            for (ni, nj, nk) in neighbours(i, j, k, grid.dims) {
                let next = grid.index(ni, nj, nk);
                if grid.solid[next] == 0 && outside[next] == 0 && visited[next] == 0 {
                    visited[next] = 1;
                    stack.push(next);
                }
            }
        }
        let count = cells as f64;
        voids.push(Void {
            cells,
            volume: count * grid.pitch * grid.pitch * grid.pitch,
            centroid: [sum[0] / count, sum[1] / count, sum[2] / count],
            bounds: (lo, hi),
        });
    }
    voids.sort_by(|a, b| {
        b.volume
            .partial_cmp(&a.volume)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    voids
}

#[derive(Serialize)]
pub struct Spill {
    pub leaks: bool,
    pub level: Option<f64>,
    pub at: Option<V3>,
    pub seed: V3,
}

/// The first water level at which the basin containing `seed` meets the outside.
/// That is the path from the seed to the boundary whose highest cell is lowest.
pub fn spill(grid: &Grid, seed: V3) -> Result<Spill> {
    let seed_cell = grid.cell_of(seed)?;
    if grid.is_solid(seed_cell[0], seed_cell[1], seed_cell[2]) {
        bail!("the seed {seed:?} is inside material; pick a point in the air");
    }
    let start = grid.index(seed_cell[0], seed_cell[1], seed_cell[2]);
    let mut distance = vec![u32::MAX; grid.solid.len()];
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::new();
    distance[start] = seed_cell[2] as u32;
    heap.push(Reverse((seed_cell[2] as u32, start)));

    while let Some(Reverse((level, index))) = heap.pop() {
        if level > distance[index] {
            continue;
        }
        let [i, j, k] = grid.coords(index);
        let [di, dj, dk] = grid.dims;
        if i == 0 || j == 0 || k == 0 || i == di - 1 || j == dj - 1 || k == dk - 1 {
            return Ok(Spill {
                leaks: true,
                level: Some(grid.origin[2] + (k as f64 + 0.5) * grid.pitch),
                at: Some(grid.center(i, j, k)),
                seed,
            });
        }
        for (ni, nj, nk) in neighbours(i, j, k, grid.dims) {
            let next = grid.index(ni, nj, nk);
            if grid.solid[next] != 0 {
                continue;
            }
            let next_level = level.max(nk as u32);
            if next_level < distance[next] {
                distance[next] = next_level;
                heap.push(Reverse((next_level, next)));
            }
        }
    }

    Ok(Spill {
        leaks: false,
        level: None,
        at: None,
        seed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::fixtures::{cube, cube_missing_top, hollow_cube};

    #[test]
    fn closed_cube_has_no_cavity() {
        let grid = rasterize(&cube(10.0), 1.0, 10_000_000).unwrap();
        let outside = outside_air(&grid);
        assert!(voids(&grid, &outside).is_empty());
        assert!(spill(&grid, [5.0, 5.0, 5.0]).is_err());
    }

    #[test]
    fn hollow_cube_has_one_cavity() {
        let grid = rasterize(&hollow_cube(20.0, 2.0), 1.0, 10_000_000).unwrap();
        let outside = outside_air(&grid);
        let found = voids(&grid, &outside);
        assert_eq!(found.len(), 1);
        assert!(found[0].volume > 100.0);
        let result = spill(&grid, [10.0, 10.0, 10.0]).unwrap();
        assert!(!result.leaks);
    }

    #[test]
    fn open_top_leaks() {
        let grid = rasterize(&cube_missing_top(10.0), 1.0, 10_000_000).unwrap();
        let outside = outside_air(&grid);
        assert!(voids(&grid, &outside).is_empty());
        let result = spill(&grid, [5.0, 5.0, 5.0]).unwrap();
        assert!(result.leaks);
        assert!(result.level.unwrap() > 9.0);
    }
}
