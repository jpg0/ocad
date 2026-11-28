use kernel_host::geometry::{
    EdgeTreatment, LoftLayer, LoftRim, OffsetJoin, SweepCap, SweepSpine, TextAlignment,
    VerticalAlignment,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Profile {
    Points(Vec<[f64; 2]>),
    Shape(Box<Shape>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Cube([f64; 3]),
    Sphere(f64),
    Cylinder {
        radius: f64,
        height: f64,
    },
    Cone {
        radius_bottom: f64,
        radius_top: f64,
        height: f64,
    },
    Torus {
        major_radius: f64,
        minor_radius: f64,
    },
    Union(Box<Shape>, Box<Shape>),
    Difference(Box<Shape>, Box<Shape>),
    Intersection(Box<Shape>, Box<Shape>),
    Translate([f64; 3], Box<Shape>),
    Rotate([f64; 3], Box<Shape>),
    Scale([f64; 3], Box<Shape>),
    Mirror {
        origin: [f64; 3],
        normal: [f64; 3],
        child: Box<Shape>,
    },
    Square {
        size: [f64; 2],
        center: bool,
    },
    Circle {
        radius: f64,
        segments: u32,
    },
    Polygon(Vec<[f64; 2]>),
    Text2D {
        text: String,
        font: String,
        size: f64,
        alignment: TextAlignment,
        vertical_alignment: VerticalAlignment,
    },
    LinearExtrude {
        child: Box<Shape>,
        height: f64,
        center: bool,
        twist: f64,
        scale: [f64; 2],
        slices: u32,
    },
    EdgeBlend {
        child: Box<Shape>,
        treatments: Vec<EdgeTreatment>,
        trimcorners: bool,
    },
    Hull(Box<Shape>),
    Offset {
        child: Box<Shape>,
        delta: f64,
        segments: u32,
        join: OffsetJoin,
    },
    RotateExtrude {
        child: Box<Shape>,
        angle: f64,
        segments: u32,
    },
    Projection {
        child: Box<Shape>,
        cut: bool,
    },
    Resize {
        child: Box<Shape>,
        size: [f64; 3],
        auto: [bool; 3],
    },
    Affine {
        child: Box<Shape>,
        matrix: [f64; 12],
    },
    Polyhedron {
        points: Vec<[f64; 3]>,
        faces: Vec<Vec<u32>>,
    },
    Sweep {
        profile: Profile,
        spine: SweepSpine,
        closed: bool,
        caps: SweepCap,
    },
    Loft {
        profile: Profile,
        layers: Vec<LoftLayer>,
        join: OffsetJoin,
        caps: bool,
        smooth: bool,
        bottom: Option<LoftRim>,
        top: Option<LoftRim>,
    },
}

impl Shape {
    pub fn affine(self, matrix: [f64; 12]) -> Shape {
        Shape::Affine {
            child: Box::new(self),
            matrix,
        }
    }

    pub fn translate(mut self, by: [f64; 3]) -> Shape {
        if by == [0.0, 0.0, 0.0] {
            return self;
        }
        if let Shape::Translate(inner, child) = self {
            self = Shape::Translate(add(by, inner), child);
        } else {
            self = Shape::Translate(by, Box::new(self));
        }
        self
    }

    pub fn rotate(self, angles: [f64; 3]) -> Shape {
        if angles == [0.0, 0.0, 0.0] {
            self
        } else {
            Shape::Rotate(angles, Box::new(self))
        }
    }

    pub fn scale(self, by: [f64; 3]) -> Shape {
        if by == [1.0, 1.0, 1.0] {
            self
        } else {
            Shape::Scale(by, Box::new(self))
        }
    }

    pub fn mirror(self, origin: [f64; 3], normal: [f64; 3]) -> Shape {
        Shape::Mirror {
            origin,
            normal,
            child: Box::new(self),
        }
    }

    pub fn union(self, other: Shape) -> Shape {
        Shape::Union(Box::new(self), Box::new(other))
    }

    pub fn difference(self, other: Shape) -> Shape {
        Shape::Difference(Box::new(self), Box::new(other))
    }

    pub fn intersection(self, other: Shape) -> Shape {
        Shape::Intersection(Box::new(self), Box::new(other))
    }
}

pub fn union_all(shapes: Vec<Shape>) -> Option<Shape> {
    let mut it = shapes.into_iter();
    let first = it.next()?;
    Some(it.fold(first, Shape::union))
}

pub fn intersection_all(shapes: Vec<Shape>) -> Option<Shape> {
    let mut it = shapes.into_iter();
    let first = it.next()?;
    Some(it.fold(first, Shape::intersection))
}

pub fn intersection_slots(slots: Vec<Option<Shape>>) -> Option<Shape> {
    intersection_all(slots.into_iter().collect::<Option<Vec<_>>>()?)
}

pub fn difference_slots(slots: Vec<Option<Shape>>) -> Option<Shape> {
    let mut it = slots.into_iter();
    let base = it.next()??;
    let removed: Vec<Shape> = it.flatten().collect();
    Some(match union_all(removed) {
        Some(sub) => base.difference(sub),
        None => base,
    })
}

pub fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn matrix_from_euler(angles: [f64; 3]) -> [f64; 9] {
    let d = std::f64::consts::PI / 180.0;
    let (sx, cx) = (angles[0] * d).sin_cos();
    let (sy, cy) = (angles[1] * d).sin_cos();
    let (sz, cz) = (angles[2] * d).sin_cos();
    [
        cz * cy,
        cz * sy * sx - sz * cx,
        cz * sy * cx + sz * sx,
        sz * cy,
        sz * sy * sx + cz * cx,
        sz * sy * cx - cz * sx,
        -sy,
        cy * sx,
        cy * cx,
    ]
}

pub fn euler_from_matrix(m: [f64; 9]) -> [f64; 3] {
    let r = 180.0 / std::f64::consts::PI;
    let b = (-m[6]).clamp(-1.0, 1.0).asin();
    let a = m[7].atan2(m[8]);
    let g = m[3].atan2(m[0]);
    [a * r, b * r, g * r]
}

pub fn matrix_from_vcad_euler(angles: [f64; 3]) -> [f64; 9] {
    let d = std::f64::consts::PI / 180.0;
    let (sx, cx) = (angles[0] * d).sin_cos();
    let (sy, cy) = (angles[1] * d).sin_cos();
    let (sz, cz) = (angles[2] * d).sin_cos();
    [
        cy * cz,
        -cy * sz,
        sy,
        cx * sz + sx * sy * cz,
        cx * cz - sx * sy * sz,
        -sx * cy,
        sx * sz - cx * sy * cz,
        sx * cz + cx * sy * sz,
        cx * cy,
    ]
}

pub fn vcad_euler_from_matrix(m: [f64; 9]) -> [f64; 3] {
    let r = 180.0 / std::f64::consts::PI;
    let m02 = m[2].clamp(-1.0, 1.0);
    let b = m02.asin();
    let (a, c) = if m02.abs() > 1.0 - 1e-9 {
        (0.0, m[3].atan2(m[4]))
    } else {
        ((-m[5]).atan2(m[8]), (-m[1]).atan2(m[0]))
    };
    [a * r, b * r, c * r]
}

pub fn oscad_euler_to_vcad(angles: [f64; 3]) -> [f64; 3] {
    vcad_euler_from_matrix(matrix_from_euler(angles))
}

pub fn matrix_from_axis_angle(axis: [f64; 3], angle_deg: f64) -> [f64; 9] {
    let n = norm(axis);
    if n == 0.0 {
        return [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
    }
    let [x, y, z] = [axis[0] / n, axis[1] / n, axis[2] / n];
    let a = angle_deg.to_radians();
    let (s, c) = a.sin_cos();
    let t = 1.0 - c;
    [
        t * x * x + c,
        t * x * y - s * z,
        t * x * z + s * y,
        t * x * y + s * z,
        t * y * y + c,
        t * y * z - s * x,
        t * x * z - s * y,
        t * y * z + s * x,
        t * z * z + c,
    ]
}

pub fn norm(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_same_matrix(a: [f64; 9], b: [f64; 9], ctx: &str) {
        for i in 0..9 {
            assert!(
                (a[i] - b[i]).abs() < 1e-9,
                "{ctx}: matrices differ at {i}\n{a:?}\n{b:?}"
            );
        }
    }

    #[test]
    fn oscad_euler_converts_to_vcad_order() {
        for e in [
            [0.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [0.0, 0.0, 30.0],
            [0.0, 20.0, 0.0],
            [30.0, 20.0, 10.0],
            [45.0, 45.0, 0.0],
            [0.0, 45.0, 45.0],
            [15.0, -25.0, 35.0],
            [-10.0, 20.0, -30.0],
            [90.0, 0.0, 90.0],
            [120.0, 90.0, 5.0],
            [10.0, -90.0, 40.0],
        ] {
            let v = oscad_euler_to_vcad(e);
            assert_same_matrix(
                matrix_from_euler(e),
                matrix_from_vcad_euler(v),
                &format!("{e:?} -> {v:?}"),
            );
        }
        for (oscad, want) in [
            ([0.0, 0.0, 45.0], [0.0, 0.0, 45.0]),
            ([30.0, 0.0, 0.0], [30.0, 0.0, 0.0]),
        ] {
            let v = oscad_euler_to_vcad(oscad);
            for i in 0..3 {
                assert!((v[i] - want[i]).abs() < 1e-9, "{oscad:?} -> {v:?}");
            }
        }
    }

    #[test]
    fn axis_angle_recovers_vcad_euler() {
        for (axis, angle) in [
            ([0.0, 0.0, 1.0], 90.0),
            ([1.0, 1.0, 0.0], 30.0),
            ([0.0, 1.0, 0.0], -42.0),
            ([1.0, 0.0, 1.0], 115.0),
        ] {
            let m = matrix_from_axis_angle(axis, angle);
            let e = vcad_euler_from_matrix(m);
            assert_same_matrix(m, matrix_from_vcad_euler(e), &format!("axis {axis:?}"));
        }
    }
}
