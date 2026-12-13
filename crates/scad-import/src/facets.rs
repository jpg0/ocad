use std::f64::consts::PI;

use crate::ast::Pos;
use crate::eval::{EArgs, Evaluator};
use crate::shape::Shape;
use crate::value::{Env, Value};

const GRID_FINE: f64 = 9.536_743_164_062_5e-7;
const DEFAULT_FA: f64 = 12.0;
const DEFAULT_FS: f64 = 2.0;
const MIN_FA: f64 = 0.01;
const MIN_FS: f64 = 0.01;
const MATERIAL_COS: f64 = 0.99;

pub(crate) enum Source {
    Fn(f64),
    FaFs { fa: f64, fs: f64 },
    Defaults,
}

impl Source {
    fn describe(&self) -> String {
        match self {
            Source::Fn(value) => format!("`$fn`={value}"),
            Source::FaFs { fa, fs } => {
                let mut parts = Vec::new();
                if *fa != DEFAULT_FA {
                    parts.push(format!("`$fa`={fa}"));
                }
                if *fs != DEFAULT_FS {
                    parts.push(format!("`$fs`={fs}"));
                }
                parts.join(" with ")
            }
            Source::Defaults => "the default `$fa`/`$fs`".to_string(),
        }
    }
}

pub(crate) struct Facets {
    pub(crate) count: u32,
    source: Source,
}

impl Facets {
    pub(crate) fn requested(&self) -> bool {
        !matches!(self.source, Source::Defaults)
    }

    pub(crate) fn material(&self) -> bool {
        (PI / f64::from(self.count)).cos() < MATERIAL_COS
    }
}

pub(crate) fn of(args: &EArgs, env: &Env, radius: Option<f64>) -> Option<Facets> {
    let radius = radius.map(f64::abs);
    let fn_value = special(args, env, "$fn").unwrap_or(0.0);
    if fn_value > 0.0 {
        let count = match radius {
            Some(r) if r < GRID_FINE => 3,
            _ => fn_value.ceil().max(3.0) as u32,
        };
        return Some(Facets {
            count,
            source: Source::Fn(fn_value),
        });
    }
    let radius = radius?;
    if radius < GRID_FINE {
        return Some(Facets {
            count: 3,
            source: Source::Defaults,
        });
    }
    let fa = special(args, env, "$fa").unwrap_or(DEFAULT_FA).max(MIN_FA);
    let fs = special(args, env, "$fs").unwrap_or(DEFAULT_FS).max(MIN_FS);
    let source = if fa == DEFAULT_FA && fs == DEFAULT_FS {
        Source::Defaults
    } else {
        Source::FaFs { fa, fs }
    };
    let by_angle = 360.0 / fa;
    let by_size = radius * 2.0 * PI / fs;
    Some(Facets {
        count: by_angle.min(by_size).max(5.0).ceil() as u32,
        source,
    })
}

pub(crate) fn warn_deferred(ev: &mut Evaluator, pos: Pos, primitive: &str, facets: &Facets) {
    if !facets.requested() || !facets.material() {
        return;
    }
    let flat = 100.0 * (1.0 - (PI / f64::from(facets.count)).cos());
    ev.warn(
        pos,
        format!(
            "{primitive} resolves to {} facets from {}, but the importer defers the resolution of \
             3D curved primitives (ADR §Facets), so the Kernel builds the smooth analytic solid; at {} \
             facets the flat sits {flat:.1}% of the radius inside the surface, so this is a different \
             shape, not a coarser mesh",
            facets.count,
            facets.source.describe(),
            facets.count
        ),
    );
}

pub(crate) fn profile_radius(s: &Shape) -> Option<f64> {
    extent(s).map(|e| e[0].abs().max(e[1].abs()))
}

fn extent(s: &Shape) -> Option<[f64; 4]> {
    match s {
        Shape::Square { size, center } => Some(if *center {
            [-size[0] / 2.0, size[0] / 2.0, -size[1] / 2.0, size[1] / 2.0]
        } else {
            [0.0, size[0], 0.0, size[1]]
        }),
        Shape::Circle { radius, .. } => Some([-radius, *radius, -radius, *radius]),
        Shape::Polygon(points) => {
            let mut e = [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for p in points {
                e[0] = e[0].min(p[0]);
                e[1] = e[1].max(p[0]);
                e[2] = e[2].min(p[1]);
                e[3] = e[3].max(p[1]);
            }
            (e[0] <= e[1]).then_some(e)
        }
        Shape::Union(a, b) => {
            let (a, b) = (extent(a)?, extent(b)?);
            Some([
                a[0].min(b[0]),
                a[1].max(b[1]),
                a[2].min(b[2]),
                a[3].max(b[3]),
            ])
        }
        Shape::Difference(a, _) => extent(a),
        Shape::Intersection(a, b) => {
            let (a, b) = (extent(a)?, extent(b)?);
            let e = [
                a[0].max(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].min(b[3]),
            ];
            (e[0] <= e[1] && e[2] <= e[3]).then_some(e)
        }
        Shape::Translate(by, child) => {
            let e = extent(child)?;
            Some([e[0] + by[0], e[1] + by[0], e[2] + by[1], e[3] + by[1]])
        }
        Shape::Rotate(angles, child) => {
            let e = extent(child)?;
            if angles[0] != 0.0 || angles[1] != 0.0 {
                return None;
            }
            if angles[2] == 0.0 {
                return Some(e);
            }
            let turn = angles[2].to_radians();
            let (sin, cos) = (turn.sin(), turn.cos());
            let mut out = [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for x in [e[0], e[1]] {
                for y in [e[2], e[3]] {
                    let (rx, ry) = (x * cos - y * sin, x * sin + y * cos);
                    out[0] = out[0].min(rx);
                    out[1] = out[1].max(rx);
                    out[2] = out[2].min(ry);
                    out[3] = out[3].max(ry);
                }
            }
            Some(out)
        }
        Shape::Scale(by, child) => {
            let e = extent(child)?;
            let (x0, x1) = (e[0] * by[0], e[1] * by[0]);
            let (y0, y1) = (e[2] * by[1], e[3] * by[1]);
            Some([x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1)])
        }
        Shape::Mirror {
            origin,
            normal,
            child,
        } => {
            let e = extent(child)?;
            let mut out = [
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ];
            for x in [e[0], e[1]] {
                for y in [e[2], e[3]] {
                    let p = reflect([x, y], [origin[0], origin[1]], [normal[0], normal[1]])?;
                    out[0] = out[0].min(p[0]);
                    out[1] = out[1].max(p[0]);
                    out[2] = out[2].min(p[1]);
                    out[3] = out[3].max(p[1]);
                }
            }
            Some(out)
        }
        Shape::Offset { child, delta, .. } => {
            let e = extent(child)?;
            let d = delta.abs();
            Some([e[0] - d, e[1] + d, e[2] - d, e[3] + d])
        }
        Shape::Hull(child) => extent(child),
        Shape::Projection { cut: true, child } => extent(child),
        _ => None,
    }
}

fn reflect(p: [f64; 2], origin: [f64; 2], normal: [f64; 2]) -> Option<[f64; 2]> {
    let length = normal[0] * normal[0] + normal[1] * normal[1];
    if length == 0.0 {
        return None;
    }
    let d = ((p[0] - origin[0]) * normal[0] + (p[1] - origin[1]) * normal[1]) * 2.0 / length;
    Some([p[0] - d * normal[0], p[1] - d * normal[1]])
}

fn special(args: &EArgs, env: &Env, name: &str) -> Option<f64> {
    args.named(name)
        .and_then(Value::as_num)
        .or_else(|| env.get(name).and_then(|v| v.as_num()))
        .filter(|v| v.is_finite())
}
