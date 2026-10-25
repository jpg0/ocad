pub mod lumps;
pub mod manifold;
pub mod slice;
pub mod voxel;

use kernel_host::geometry::Mesh;

pub type V3 = [f64; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

pub fn normalize(a: V3) -> V3 {
    let len = length(a);
    if len > 0.0 {
        scale(a, 1.0 / len)
    } else {
        a
    }
}

pub fn lerp(a: V3, b: V3, t: f64) -> V3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub fn triangle(mesh: &Mesh, index: usize) -> (V3, V3, V3) {
    let t = mesh.triangles[index];
    (
        mesh.vertices[t[0] as usize],
        mesh.vertices[t[1] as usize],
        mesh.vertices[t[2] as usize],
    )
}

pub fn triangle_area(a: V3, b: V3, c: V3) -> f64 {
    length(cross(sub(b, a), sub(c, a))) * 0.5
}

pub fn bounds(mesh: &Mesh) -> Option<(V3, V3)> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for v in &mesh.vertices {
        for i in 0..3 {
            if v[i] < lo[i] {
                lo[i] = v[i];
            }
            if v[i] > hi[i] {
                hi[i] = v[i];
            }
        }
    }
    if lo.iter().all(|x| x.is_finite()) && hi.iter().all(|x| x.is_finite()) {
        Some((lo, hi))
    } else {
        None
    }
}

pub fn signed_volume(mesh: &Mesh) -> f64 {
    let mut total = 0.0;
    for i in 0..mesh.triangles.len() {
        let (a, b, c) = triangle(mesh, i);
        total += dot(a, cross(b, c)) / 6.0;
    }
    total
}

pub fn extent(mesh: &Mesh) -> f64 {
    match bounds(mesh) {
        Some((lo, hi)) => length(sub(hi, lo)).max(1.0),
        None => 1.0,
    }
}

#[cfg(test)]
pub mod fixtures {
    use kernel_host::geometry::Mesh;

    const VERTS: [[f64; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];

    const ALL: [[u32; 3]; 12] = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];

    pub fn cube(size: f64) -> Mesh {
        cube_from(size, &ALL)
    }

    pub fn cube_missing_top(size: f64) -> Mesh {
        let triangles: Vec<[u32; 3]> = ALL
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != 2 && *index != 3)
            .map(|(_, triangle)| *triangle)
            .collect();
        cube_from(size, &triangles)
    }

    pub fn hollow_cube(size: f64, wall: f64) -> Mesh {
        let outer = cube(size);
        let inner_size = size - 2.0 * wall;
        let offset = outer.vertices.len() as u32;
        let mut mesh = outer;
        for v in VERTS {
            mesh.vertices.push([
                v[0] * inner_size + wall,
                v[1] * inner_size + wall,
                v[2] * inner_size + wall,
            ]);
        }
        for t in ALL {
            mesh.triangles
                .push([t[0] + offset, t[2] + offset, t[1] + offset]);
        }
        mesh
    }

    pub fn two_cubes(size: f64, gap: f64) -> Mesh {
        let mut mesh = cube(size);
        let offset = mesh.vertices.len() as u32;
        let shift = [size + gap, 0.0, 0.0];
        for v in VERTS {
            mesh.vertices
                .push([v[0] * size + shift[0], v[1] * size, v[2] * size]);
        }
        for t in ALL {
            mesh.triangles
                .push([t[0] + offset, t[1] + offset, t[2] + offset]);
        }
        mesh
    }

    fn cube_from(size: f64, triangles: &[[u32; 3]]) -> Mesh {
        Mesh {
            vertices: VERTS
                .iter()
                .map(|v| [v[0] * size, v[1] * size, v[2] * size])
                .collect(),
            triangles: triangles.to_vec(),
        }
    }
}
