use kernel_host::geometry::Mesh;

use crate::mesh::dot;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Top,
    Front,
    End,
}

impl View {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "top" => Some(Self::Top),
            "front" => Some(Self::Front),
            "end" => Some(Self::End),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Front => "front",
            Self::End => "end",
        }
    }

    pub fn horizontal(self) -> &'static str {
        match self {
            Self::Top => "x",
            Self::Front => "x",
            Self::End => "y",
        }
    }

    pub fn vertical(self) -> &'static str {
        match self {
            Self::Top => "y",
            Self::Front => "z",
            Self::End => "z",
        }
    }

    pub fn right(self) -> [f64; 3] {
        match self {
            Self::Top => [1.0, 0.0, 0.0],
            Self::Front => [1.0, 0.0, 0.0],
            Self::End => [0.0, 1.0, 0.0],
        }
    }

    pub fn up(self) -> [f64; 3] {
        match self {
            Self::Top => [0.0, 1.0, 0.0],
            Self::Front => [0.0, 0.0, 1.0],
            Self::End => [0.0, 0.0, 1.0],
        }
    }
}

pub struct Grid {
    pub width: usize,
    pub height: usize,
    pub pitch: f64,
    pub cells: Vec<bool>,
    pub bounds: ([f64; 2], [f64; 2]),
    pub filled: usize,
}

impl Grid {
    pub fn area_mm2(&self) -> f64 {
        self.filled as f64 * self.pitch * self.pitch
    }
}

pub fn dimensions(mesh: &Mesh, view: View, pitch: f64) -> (usize, usize) {
    let pitch = if pitch.is_finite() && pitch > 0.0 {
        pitch
    } else {
        1.0
    };
    let projected: Vec<[f64; 2]> = mesh.vertices.iter().map(|p| project(view, *p)).collect();
    let (min, max) = bounds(&projected);
    (
        (((max[0] - min[0]) / pitch).ceil()).max(1.0) as usize,
        (((max[1] - min[1]) / pitch).ceil()).max(1.0) as usize,
    )
}

pub fn silhouette(mesh: &Mesh, view: View, pitch: f64) -> Grid {
    let pitch = if pitch.is_finite() && pitch > 0.0 {
        pitch
    } else {
        1.0
    };
    let projected: Vec<[f64; 2]> = mesh.vertices.iter().map(|p| project(view, *p)).collect();
    let (min, max) = bounds(&projected);
    let width = (((max[0] - min[0]) / pitch).ceil()).max(1.0) as usize;
    let height = (((max[1] - min[1]) / pitch).ceil()).max(1.0) as usize;
    let mut cells = vec![false; width * height];
    for triangle in &mesh.triangles {
        let Some(a) = projected.get(triangle[0] as usize) else {
            continue;
        };
        let Some(b) = projected.get(triangle[1] as usize) else {
            continue;
        };
        let Some(c) = projected.get(triangle[2] as usize) else {
            continue;
        };
        rasterise([*a, *b, *c], min, &mut cells, width, height, pitch);
    }
    let filled = cells.iter().filter(|cell| **cell).count();
    Grid {
        width,
        height,
        pitch,
        cells,
        bounds: (min, max),
        filled,
    }
}

fn project(view: View, point: [f64; 3]) -> [f64; 2] {
    [dot(point, view.right()), dot(point, view.up())]
}

fn bounds(points: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    if points.is_empty() {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let mut min = points[0];
    let mut max = points[0];
    for point in points {
        if point[0] < min[0] {
            min[0] = point[0];
        }
        if point[1] < min[1] {
            min[1] = point[1];
        }
        if point[0] > max[0] {
            max[0] = point[0];
        }
        if point[1] > max[1] {
            max[1] = point[1];
        }
    }
    (min, max)
}

fn rasterise(
    triangle: [[f64; 2]; 3],
    origin: [f64; 2],
    cells: &mut [bool],
    width: usize,
    height: usize,
    pitch: f64,
) {
    let y_min = triangle[0][1].min(triangle[1][1]).min(triangle[2][1]);
    let y_max = triangle[0][1].max(triangle[1][1]).max(triangle[2][1]);
    let first = (((y_min - origin[1]) / pitch).floor() as isize).max(0);
    let last = (((y_max - origin[1]) / pitch).ceil() as isize - 1).min(height as isize - 1);
    for row in first..=last {
        let y = origin[1] + (row as f64 + 0.5) * pitch;
        if let Some((left, right)) = span(triangle, y) {
            fill_span(left, right, origin[0], row as usize, cells, width, pitch);
        }
    }
}

fn span(triangle: [[f64; 2]; 3], y: f64) -> Option<(f64, f64)> {
    let mut crossings = [0.0f64; 3];
    let mut count = 0;
    for index in 0..3 {
        let a = triangle[index];
        let b = triangle[(index + 1) % 3];
        let straddles = (a[1] <= y && y < b[1]) || (b[1] <= y && y < a[1]);
        if straddles {
            crossings[count] = a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            count += 1;
        }
    }
    if count != 2 {
        return None;
    }
    Some((
        crossings[0].min(crossings[1]),
        crossings[0].max(crossings[1]),
    ))
}

fn fill_span(
    left: f64,
    right: f64,
    origin: f64,
    row: usize,
    cells: &mut [bool],
    width: usize,
    pitch: f64,
) {
    let first = (((left - origin) / pitch) - 0.5).ceil() as isize;
    let last = (((right - origin) / pitch) - 0.5).floor() as isize;
    let first = first.max(0);
    let last = last.min(width as isize - 1);
    for column in first..=last {
        cells[row * width + column as usize] = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX_TRIANGLES: [[u32; 3]; 12] = [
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

    fn box_mesh(sx: f64, sy: f64, sz: f64) -> Mesh {
        Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [sx, 0.0, 0.0],
                [sx, sy, 0.0],
                [0.0, sy, 0.0],
                [0.0, 0.0, sz],
                [sx, 0.0, sz],
                [sx, sy, sz],
                [0.0, sy, sz],
            ],
            triangles: BOX_TRIANGLES.to_vec(),
        }
    }

    fn quad(mesh: &mut Mesh, a: u32, b: u32, c: u32, d: u32) {
        mesh.triangles.push([a, b, c]);
        mesh.triangles.push([a, c, d]);
    }

    fn reversed_quad(mesh: &mut Mesh, a: u32, b: u32, c: u32, d: u32) {
        mesh.triangles.push([a, c, b]);
        mesh.triangles.push([a, d, c]);
    }

    fn frame_mesh() -> Mesh {
        let mut mesh = Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [20.0, 0.0, 0.0],
                [20.0, 20.0, 0.0],
                [0.0, 20.0, 0.0],
                [0.0, 0.0, 5.0],
                [20.0, 0.0, 5.0],
                [20.0, 20.0, 5.0],
                [0.0, 20.0, 5.0],
                [6.0, 6.0, 0.0],
                [14.0, 6.0, 0.0],
                [14.0, 14.0, 0.0],
                [6.0, 14.0, 0.0],
                [6.0, 6.0, 5.0],
                [14.0, 6.0, 5.0],
                [14.0, 14.0, 5.0],
                [6.0, 14.0, 5.0],
            ],
            triangles: Vec::new(),
        };
        quad(&mut mesh, 0, 1, 5, 4);
        quad(&mut mesh, 1, 2, 6, 5);
        quad(&mut mesh, 2, 3, 7, 6);
        quad(&mut mesh, 3, 0, 4, 7);
        reversed_quad(&mut mesh, 8, 9, 13, 12);
        reversed_quad(&mut mesh, 9, 10, 14, 13);
        reversed_quad(&mut mesh, 10, 11, 15, 14);
        reversed_quad(&mut mesh, 11, 8, 12, 15);
        quad(&mut mesh, 4, 5, 13, 12);
        quad(&mut mesh, 5, 6, 14, 13);
        quad(&mut mesh, 6, 7, 15, 14);
        quad(&mut mesh, 7, 4, 12, 15);
        quad(&mut mesh, 0, 1, 9, 8);
        quad(&mut mesh, 1, 2, 10, 9);
        quad(&mut mesh, 2, 3, 11, 10);
        quad(&mut mesh, 3, 0, 8, 11);
        mesh
    }

    fn hollow_cube(size: f64, wall: f64) -> Mesh {
        let mut mesh = box_mesh(size, size, size);
        let inner = size - 2.0 * wall;
        let offset = mesh.vertices.len() as u32;
        for corner in [
            [wall, wall, wall],
            [wall + inner, wall, wall],
            [wall + inner, wall + inner, wall],
            [wall, wall + inner, wall],
            [wall, wall, wall + inner],
            [wall + inner, wall, wall + inner],
            [wall + inner, wall + inner, wall + inner],
            [wall, wall + inner, wall + inner],
        ] {
            mesh.vertices.push(corner);
        }
        for triangle in BOX_TRIANGLES {
            mesh.triangles.push([
                triangle[0] + offset,
                triangle[2] + offset,
                triangle[1] + offset,
            ]);
        }
        mesh
    }

    fn only(mesh: &Mesh, view: View, pitch: f64) -> Grid {
        silhouette(mesh, view, pitch)
    }

    #[test]
    fn cube_covers_one_cell_per_millimetre() {
        let mesh = box_mesh(10.0, 10.0, 10.0);
        for view in [View::Top, View::Front, View::End] {
            let grid = only(&mesh, view, 1.0);
            assert_eq!((grid.width, grid.height), (10, 10));
            assert_eq!(grid.filled, 100);
            assert_eq!(grid.area_mm2(), 100.0);
            assert_eq!(grid.bounds, ([0.0, 0.0], [10.0, 10.0]));
        }
    }

    #[test]
    fn finer_pitch_scales_the_grid() {
        let mesh = box_mesh(10.0, 10.0, 10.0);
        let grid = only(&mesh, View::Top, 0.5);
        assert_eq!((grid.width, grid.height), (20, 20));
        assert_eq!(grid.filled, 400);
        assert_eq!(grid.area_mm2(), 100.0);
    }

    #[test]
    fn box_pins_view_axes() {
        let mesh = box_mesh(30.0, 20.0, 10.0);
        let top = only(&mesh, View::Top, 1.0);
        assert_eq!((top.width, top.height), (30, 20));
        let front = only(&mesh, View::Front, 1.0);
        assert_eq!((front.width, front.height), (30, 10));
        let end = only(&mesh, View::End, 1.0);
        assert_eq!((end.width, end.height), (20, 10));
    }

    #[test]
    fn hollow_cube_has_no_cavity_window() {
        let mesh = hollow_cube(20.0, 2.0);
        let grid = only(&mesh, View::Top, 1.0);
        assert_eq!((grid.width, grid.height), (20, 20));
        assert_eq!(grid.filled, 400);
    }

    #[test]
    fn through_hole_is_empty() {
        let grid = only(&frame_mesh(), View::Top, 1.0);
        assert_eq!((grid.width, grid.height), (20, 20));
        assert_eq!(grid.filled, 336);
        assert!(!grid.cells[10 * 20 + 10]);
    }

    #[test]
    fn edge_on_sheets_project_to_nothing() {
        let mesh = Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        let top = only(&mesh, View::Top, 1.0);
        assert_eq!((top.width, top.height), (10, 10));
        assert_eq!(top.filled, 100);
        let front = only(&mesh, View::Front, 1.0);
        assert_eq!((front.width, front.height), (10, 1));
        assert_eq!(front.filled, 0);
    }

    #[test]
    fn empty_mesh_is_one_empty_cell() {
        let grid = only(&Mesh { vertices: Vec::new(), triangles: Vec::new() }, View::Top, 1.0);
        assert_eq!((grid.width, grid.height), (1, 1));
        assert_eq!(grid.filled, 0);
        assert_eq!(grid.area_mm2(), 0.0);
    }

    #[test]
    fn view_parse_is_exact() {
        assert_eq!(View::parse("top"), Some(View::Top));
        assert_eq!(View::parse("front"), Some(View::Front));
        assert_eq!(View::parse("end"), Some(View::End));
        assert_eq!(View::parse("Top"), None);
        assert_eq!(View::parse("right"), None);
        assert_eq!(View::parse(""), None);
    }
}
