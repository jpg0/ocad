use std::collections::{BTreeMap, HashMap};

use kernel_host::geometry::{
    LoftLayer, LoftRim, Op, Profile2D, Request, SpineCurve, SweepSpine, Tessellation, Tree,
};

use crate::shape::{Profile, Shape};

fn clean(x: f64) -> f64 {
    if x == 0.0 {
        0.0
    } else {
        x
    }
}

fn clean3(v: [f64; 3]) -> [f64; 3] {
    [clean(v[0]), clean(v[1]), clean(v[2])]
}

fn clean2(v: [f64; 2]) -> [f64; 2] {
    [clean(v[0]), clean(v[1])]
}

struct Builder {
    ids: HashMap<String, u64>,
    nodes: BTreeMap<u64, Op>,
    next: u64,
}

impl Builder {
    fn intern(&mut self, op: Op) -> u64 {
        let key = serde_json::to_string(&op).expect("an Op always serializes");
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        self.next += 1;
        let id = self.next;
        self.ids.insert(key, id);
        self.nodes.insert(id, op);
        id
    }
}

pub fn to_tree(shape: &Shape) -> Tree {
    let mut b = Builder {
        ids: HashMap::new(),
        nodes: BTreeMap::new(),
        next: 0,
    };
    let root = go(&mut b, shape);
    Tree {
        nodes: b.nodes,
        root,
    }
}

fn go(b: &mut Builder, s: &Shape) -> u64 {
    let op = match s {
        Shape::Cube(size) => Op::Cube {
            size: clean3(*size),
        },
        Shape::Sphere(radius) => Op::Sphere {
            radius: clean(*radius),
            segments: 0,
        },
        Shape::Cylinder { radius, height } => Op::Cylinder {
            radius: clean(*radius),
            height: clean(*height),
            segments: 0,
        },
        Shape::Cone {
            radius_bottom,
            radius_top,
            height,
        } => Op::Cone {
            radius_bottom: clean(*radius_bottom),
            radius_top: clean(*radius_top),
            height: clean(*height),
            segments: 0,
        },
        Shape::Torus {
            major_radius,
            minor_radius,
        } => Op::Torus {
            major_radius: clean(*major_radius),
            minor_radius: clean(*minor_radius),
            segments: 0,
        },
        Shape::Union(a, c) => {
            let left = go(b, a);
            let right = go(b, c);
            Op::Union { left, right }
        }
        Shape::Difference(a, c) => {
            let left = go(b, a);
            let right = go(b, c);
            Op::Difference { left, right }
        }
        Shape::Intersection(a, c) => {
            let left = go(b, a);
            let right = go(b, c);
            Op::Intersection { left, right }
        }
        Shape::Translate(by, c) => {
            let child = go(b, c);
            Op::Translate {
                child,
                offset: clean3(*by),
            }
        }
        Shape::Rotate(angles, c) => {
            let child = go(b, c);
            Op::Rotate {
                child,
                angles: clean3(*angles),
            }
        }
        Shape::Scale(by, c) => {
            let child = go(b, c);
            Op::Scale {
                child,
                factor: clean3(*by),
            }
        }
        Shape::Mirror {
            origin,
            normal,
            child: c,
        } => {
            let child = go(b, c);
            Op::Mirror {
                child,
                plane_origin: clean3(*origin),
                plane_normal: clean3(*normal),
            }
        }
        Shape::Square { size, center } => Op::Square {
            size: clean2(*size),
            center: *center,
        },
        Shape::Circle { radius, segments } => Op::Circle {
            radius: clean(*radius),
            segments: *segments,
        },
        Shape::Polygon(points) => Op::Polygon {
            points: points.iter().map(|p| clean2(*p)).collect(),
        },
        Shape::Text2D {
            text,
            font,
            size,
            alignment,
            vertical_alignment,
        } => Op::Text2D {
            origin: [0.0; 3],
            x_dir: [1.0, 0.0, 0.0],
            y_dir: [0.0, 1.0, 0.0],
            text: text.clone(),
            font: font.clone(),
            height: clean(*size),
            letter_spacing: None,
            line_spacing: None,
            alignment: *alignment,
            vertical_alignment: *vertical_alignment,
        },
        Shape::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            let child = go(b, child);
            Op::LinearExtrude {
                child,
                height: clean(*height),
                center: *center,
                twist: clean(*twist),
                scale: clean2(*scale),
                slices: *slices,
            }
        }
        Shape::EdgeBlend {
            child,
            treatments,
            trimcorners,
        } => {
            let child = go(b, child);
            Op::EdgeBlend {
                child,
                treatments: treatments.clone(),
                trimcorners: *trimcorners,
            }
        }
        Shape::Hull(child) => {
            let child = go(b, child);
            Op::Hull { child }
        }
        Shape::Offset {
            child,
            delta,
            segments,
            join,
        } => {
            let child = go(b, child);
            Op::Offset {
                child,
                delta: clean(*delta),
                segments: *segments,
                join: *join,
            }
        }
        Shape::RotateExtrude {
            child,
            angle,
            segments,
        } => {
            let child = go(b, child);
            Op::RotateExtrude {
                child,
                angle: clean(*angle),
                segments: *segments,
            }
        }
        Shape::Projection { child, cut } => {
            let child = go(b, child);
            Op::Projection { child, cut: *cut }
        }
        Shape::Resize { child, size, auto } => {
            let child = go(b, child);
            Op::Resize {
                child,
                size: clean3(*size),
                auto: *auto,
            }
        }
        Shape::Affine { child, matrix } => {
            let child = go(b, child);
            Op::Affine {
                child,
                matrix: *matrix,
            }
        }
        Shape::Polyhedron { points, faces } => Op::Polyhedron {
            points: points.iter().map(|point| clean3(*point)).collect(),
            faces: faces.clone(),
        },
        Shape::Sweep {
            profile,
            spine,
            closed,
            caps,
        } => {
            let profile = match profile {
                Profile::Points(points) => {
                    Profile2D::Points(points.iter().map(|point| clean2(*point)).collect())
                }
                Profile::Shape(shape) => Profile2D::Node(go(b, shape)),
            };
            let spine = match spine {
                SweepSpine::Points(points) => {
                    SweepSpine::Points(points.iter().map(|point| clean3(*point)).collect())
                }
                SweepSpine::Curve(curve) => SweepSpine::Curve(clean_curve(curve)),
            };
            Op::Sweep {
                profile,
                spine,
                closed: *closed,
                caps: *caps,
            }
        }
        Shape::Loft {
            profile,
            layers,
            join,
            caps,
            smooth,
            bottom,
            top,
        } => {
            let profile = match profile {
                Profile::Points(points) => {
                    Profile2D::Points(points.iter().map(|point| clean2(*point)).collect())
                }
                Profile::Shape(shape) => Profile2D::Node(go(b, shape)),
            };
            Op::Loft {
                profile,
                layers: layers
                    .iter()
                    .map(|layer| LoftLayer {
                        delta: clean(layer.delta),
                        z: clean(layer.z),
                    })
                    .collect(),
                join: *join,
                caps: *caps,
                smooth: *smooth,
                bottom: bottom.map(clean_rim),
                top: top.map(clean_rim),
            }
        }
    };
    b.intern(op)
}

fn clean_curve(curve: &SpineCurve) -> SpineCurve {
    match curve {
        SpineCurve::Polyline { points } => SpineCurve::Polyline {
            points: points.iter().map(|p| clean3(*p)).collect(),
        },
        SpineCurve::BSpline { points } => SpineCurve::BSpline {
            points: points.iter().map(|p| clean3(*p)).collect(),
        },
        SpineCurve::Arc { start, mid, end } => SpineCurve::Arc {
            start: clean3(*start),
            mid: clean3(*mid),
            end: clean3(*end),
        },
        SpineCurve::Circle {
            center,
            normal,
            radius,
        } => SpineCurve::Circle {
            center: clean3(*center),
            normal: clean3(*normal),
            radius: clean(*radius),
        },
    }
}

fn clean_rim(rim: LoftRim) -> LoftRim {
    match rim {
        LoftRim::Fillet { radius } => LoftRim::Fillet {
            radius: clean(radius),
        },
        LoftRim::Chamfer { width, height } => LoftRim::Chamfer {
            width: clean(width),
            height: clean(height),
        },
    }
}

pub fn to_request(shape: &Shape, deg: f64) -> Request {
    Request {
        tree: to_tree(shape),
        tessellation: Tessellation { deg },
    }
}

pub fn to_json(shape: &Shape, deg: f64) -> String {
    serde_json::to_string(&to_request(shape, deg)).expect("a Request always serializes")
}
