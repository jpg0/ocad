use std::rc::Rc;

use kernel_host::fonts::BUNDLED_FONT_NAME;
use kernel_host::geometry::{OffsetJoin, TextAlignment, VerticalAlignment};

use crate::ast::{Pos, Stmt};
use crate::bosl2::{attachments, shapes3d};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, matrix_from_axis_angle, Shape};
use crate::value::Value;

const BOSL2_ONLY_ARGS: &[&str] = &[
    "anchor", "spin", "orient", "atype", "cp", "rounding", "chamfer", "edges", "except", "realign",
    "teardrop", "trim",
];

const ANCHORED_BUILTINS: &[&str] = &["cube", "sphere", "cylinder"];

const ANCHORED_BUILTIN_ARGS: &[&str] = &["anchor", "spin", "orient"];

fn is_anchored_builtin(name: &str) -> bool {
    ANCHORED_BUILTINS.contains(&name)
}

fn is_builtin_module(name: &str) -> bool {
    matches!(
        name,
        "cube"
            | "sphere"
            | "cylinder"
            | "square"
            | "circle"
            | "polygon"
            | "translate"
            | "rotate"
            | "scale"
            | "mirror"
            | "multmatrix"
            | "union"
            | "difference"
            | "intersection"
            | "linear_extrude"
            | "polyhedron"
            | "color"
            | "render"
            | "group"
            | "children"
    )
}

fn reject_bosl2_args(name: &str, args: &EArgs, pos: Pos) -> Result<(), Diag> {
    let mut found: Vec<&str> = args
        .named
        .keys()
        .map(String::as_str)
        .filter(|arg| BOSL2_ONLY_ARGS.contains(arg))
        .filter(|arg| !(is_anchored_builtin(name) && ANCHORED_BUILTIN_ARGS.contains(arg)))
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    found.sort_unstable();
    let list = found
        .iter()
        .map(|arg| format!("`{arg}`"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(Diag::eval(
        pos,
        format!(
            "`{name}()` was given the BOSL2-only named argument(s) {list}; the OpenSCAD importer \
             implements BOSL2's placement arguments `anchor`, `spin` and `orient` on `cube()`, \
             `sphere()` and `cylinder()` only, and refuses the rest instead of silently ignoring \
             them"
        ),
    ))
}

pub(crate) fn call_module(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    if is_builtin_module(name) {
        reject_bosl2_args(name, args, pos)?;
    }
    match name {
        "cube" => prim_cube(ev, args, children, pos, env),
        "sphere" => prim_sphere(ev, args, children, pos, env),
        "cylinder" => prim_cylinder(ev, args, children, pos, env),
        "square" => prim_square(args),
        "circle" => prim_circle(args, env),
        "polygon" => prim_polygon(args, pos),

        "translate" => {
            let by = vec3(args, "v", 0, false, 0.0, pos, "translate()")?;
            Ok(children_union(ev, children, env)?.map(|s| s.translate(by)))
        }
        "rotate" => rotate(ev, args, children, pos, env),
        "scale" => {
            let by = vec3(args, "v", 0, true, 1.0, pos, "scale()")?;
            Ok(children_union(ev, children, env)?.map(|s| s.scale(by)))
        }
        "mirror" => {
            let normal = vec3(args, "v", 0, false, 0.0, pos, "mirror()")?;
            if shape::norm(normal) == 0.0 {
                return Err(Diag::eval(pos, "mirror() needs a non-zero normal vector"));
            }
            Ok(children_union(ev, children, env)?.map(|s| s.mirror([0.0, 0.0, 0.0], normal)))
        }
        "multmatrix" => multmatrix(ev, args, children, pos, env),

        "union" => Ok(children_union(ev, children, env)?),
        "difference" => difference(ev, children, env),
        "intersection" => intersection(ev, children, env),

        "linear_extrude" => linear_extrude(ev, args, children, pos, env),
        "hull" => hull(ev, args, children, pos, env),
        "offset" => offset(ev, args, children, pos, env),
        "rotate_extrude" => rotate_extrude(ev, args, children, pos, env),
        "projection" => projection(ev, args, children, pos, env),
        "resize" => resize(ev, args, children, pos, env),
        "polyhedron" => crate::polyhedron::polyhedron(args, pos),

        "text" => prim_text(ev, args, pos),

        "color" => Ok(children_union(ev, children, env)?),
        "render" => Ok(children_union(ev, children, env)?),
        "group" => Ok(children_union(ev, children, env)?),

        "children" => ev.call_children(args, pos),

        "echo" => {
            let message: Vec<String> = args
                .positional
                .iter()
                .map(Value::str_form)
                .chain(args.named.values().map(Value::str_form))
                .collect();
            crate::diagnostics::emit_echo(pos, &message.join(", "));
            Ok(children_union(ev, children, env)?)
        }
        "assert" => {
            let ok = args.pos(0).map(Value::truthy).unwrap_or(false);
            if !ok {
                let message = args
                    .pos(1)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| "assertion failed".to_string());
                return Err(Diag::eval(pos, format!("assertion failed: {message}")));
            }
            Ok(children_union(ev, children, env)?)
        }

        _ if crate::bosl2::is_bosl2(name) => {
            crate::bosl2::call_module(ev, name, args, children, pos, env)
        }
        other => Err(unsupported_module(other, pos)),
    }
}

pub(crate) fn call_function(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Value, Diag> {
    let n = |i: usize| -> Result<f64, Diag> {
        args.pos(i).and_then(Value::as_num).ok_or_else(|| {
            Diag::eval(
                pos,
                format!("{name}() needs a number as argument {}", i + 1),
            )
        })
    };
    let v3 = |i: usize| -> Result<[f64; 3], Diag> {
        args.pos(i)
            .and_then(|v| v.as_vec3(false).ok())
            .ok_or_else(|| {
                Diag::eval(
                    pos,
                    format!("{name}() needs a 3-vector as argument {}", i + 1),
                )
            })
    };
    let un = |x: f64| x.to_degrees();

    Ok(match name {
        "version_num" => Value::Num(20210100.0),
        "abs" => Value::Num(n(0)?.abs()),
        "sign" => Value::Num(sign_of(n(0)?)),
        "floor" => Value::Num(n(0)?.floor()),
        "ceil" => Value::Num(n(0)?.ceil()),
        "round" => Value::Num(n(0)?.round()),
        "sqrt" => Value::Num(n(0)?.sqrt()),
        "exp" => Value::Num(n(0)?.exp()),
        "ln" => Value::Num(n(0)?.ln()),
        "log" => Value::Num(n(0)?.log10()),
        "sin" => Value::Num(sin_degrees(n(0)?)),
        "cos" => Value::Num(cos_degrees(n(0)?)),
        "tan" => Value::Num(tan_degrees(n(0)?)),
        "asin" => Value::Num(un(n(0)?.asin())),
        "acos" => Value::Num(un(n(0)?.acos())),
        "atan" => Value::Num(un(n(0)?.atan())),
        "atan2" => Value::Num(un(n(0)?.atan2(n(1)?))),
        "pow" => Value::Num(n(0)?.powf(n(1)?)),
        "min" => Value::Num(fold_numbers(args, true, pos, name)?),
        "max" => Value::Num(fold_numbers(args, false, pos, name)?),
        "norm" => {
            let inner = args
                .pos(0)
                .ok_or_else(|| Diag::eval(pos, "norm() needs an argument"))?;
            match inner.as_list() {
                Some(items) => {
                    let mut acc = 0.0;
                    for v in &items {
                        let x = v
                            .as_num()
                            .ok_or_else(|| Diag::eval(pos, "norm() needs a list of numbers"))?;
                        acc += x * x;
                    }
                    Value::Num(acc.sqrt())
                }
                None => Value::Num(n(0)?.abs()),
            }
        }
        "cross" => {
            let a = v3(0)?;
            let b = v3(1)?;
            Value::list(vec![
                Value::Num(a[1] * b[2] - a[2] * b[1]),
                Value::Num(a[2] * b[0] - a[0] * b[2]),
                Value::Num(a[0] * b[1] - a[1] * b[0]),
            ])
        }
        "len" => {
            let v = args
                .pos(0)
                .ok_or_else(|| Diag::eval(pos, "len() needs an argument"))?;
            Value::Num(v.len().ok_or_else(|| {
                Diag::eval(
                    pos,
                    format!("len() needs a list, range or string, got {}", v.type_name()),
                )
            })? as f64)
        }
        "concat" => {
            let mut out = Vec::new();
            for v in &args.positional {
                match v.as_list() {
                    Some(items) => out.extend(items),
                    None => out.push(v.clone()),
                }
            }
            Value::list(out)
        }
        "str" => Value::Str(Rc::from(
            args.positional
                .iter()
                .map(Value::str_form)
                .collect::<Vec<_>>()
                .join("")
                .as_str(),
        )),
        "chr" => {
            let c = char::from_u32(n(0)?.max(0.0) as u32)
                .ok_or_else(|| Diag::eval(pos, "chr() got an invalid code point"))?;
            Value::Str(Rc::from(c.to_string().as_str()))
        }
        "ord" => match args
            .pos(0)
            .and_then(Value::as_str)
            .and_then(|s| s.chars().next())
        {
            Some(c) => Value::Num(c as u32 as f64),
            None => Value::Undef,
        },
        "is_undef" => Value::Bool(args.pos(0).map(Value::is_undef).unwrap_or(true)),
        "is_bool" => Value::Bool(matches!(args.pos(0), Some(Value::Bool(_)))),
        "is_num" => Value::Bool(matches!(args.pos(0), Some(Value::Num(_)))),
        "is_string" => Value::Bool(matches!(args.pos(0), Some(Value::Str(_)))),
        "is_list" => Value::Bool(matches!(
            args.pos(0),
            Some(Value::List(_)) | Some(Value::Vnf(_)) | Some(Value::Path(_))
        )),
        "is_function" => Value::Bool(matches!(args.pos(0), Some(Value::Function(_)))),
        "version" => Value::list(vec![Value::Num(2019.0), Value::Num(5.0), Value::Num(0.0)]),
        _ if crate::bosl2::is_bosl2_function(name) => {
            crate::bosl2::call_function(ev, name, args, pos, env)?
        }
        other => {
            return Err(Diag::eval(
                pos,
                format!("unknown function `{other}()` (not a Geometry-tree construct)"),
            ))
        }
    })
}

enum RightAngle {
    Zero,
    Quarter,
    Half,
    ThreeQuarter,
}

fn right_angle(x: f64) -> Option<RightAngle> {
    let turn = x % 360.0;
    if turn % 90.0 != 0.0 {
        return None;
    }
    Some(match ((turn / 90.0) as i64).rem_euclid(4) {
        0 => RightAngle::Zero,
        1 => RightAngle::Quarter,
        2 => RightAngle::Half,
        _ => RightAngle::ThreeQuarter,
    })
}

pub(crate) fn sin_degrees(x: f64) -> f64 {
    match right_angle(x) {
        Some(RightAngle::Zero) | Some(RightAngle::Half) => 0.0,
        Some(RightAngle::Quarter) => 1.0,
        Some(RightAngle::ThreeQuarter) => -1.0,
        None => x.to_radians().sin(),
    }
}

pub(crate) fn cos_degrees(x: f64) -> f64 {
    match right_angle(x) {
        Some(RightAngle::Zero) => 1.0,
        Some(RightAngle::Half) => -1.0,
        Some(RightAngle::Quarter) | Some(RightAngle::ThreeQuarter) => 0.0,
        None => x.to_radians().cos(),
    }
}

fn tan_degrees(x: f64) -> f64 {
    match right_angle(x) {
        Some(RightAngle::Zero) | Some(RightAngle::Half) => 0.0,
        Some(RightAngle::Quarter) => f64::INFINITY,
        Some(RightAngle::ThreeQuarter) => f64::NEG_INFINITY,
        None => x.to_radians().tan(),
    }
}

fn sign_of(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn prim_cube(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let size = match args.named("size").or_else(|| args.pos(0)) {
        None | Some(Value::Undef) => [1.0; 3],
        Some(v) => match v.strict_num() {
            Some(n) => [n; 3],
            None => cube_size(v),
        },
    };
    if size.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
        return Ok(None);
    }
    let anchor = shapes3d::anchor_arg(
        args,
        pos,
        "cube",
        shapes3d::center_arg(args, 1),
        [-1.0, -1.0, -1.0],
        [-1.0, -1.0, -1.0],
        attachments::AnchorKind::Prismoid,
    )?;
    shapes3d::place_anchored(
        ev,
        args,
        children,
        env,
        pos,
        "cube",
        shapes3d::Anchored {
            body: Shape::Cube(size),
            center_shift: [-size[0] / 2.0, -size[1] / 2.0, -size[2] / 2.0],
            geom: attachments::prismoid(size),
            anchor,
        },
    )
}

fn cube_size(v: &Value) -> [f64; 3] {
    let Some(items) = v.as_list() else {
        return [1.0; 3];
    };
    if items.len() != 3 {
        return [1.0; 3];
    }
    let (Some(x), Some(y)) = (items[0].strict_num(), items[1].strict_num()) else {
        return [1.0; 3];
    };
    [x, y, items[2].strict_num().unwrap_or(1.0)]
}

fn prim_sphere(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let r = args
        .named("r")
        .and_then(Value::strict_num)
        .or_else(|| args.named("d").and_then(Value::strict_num).map(|d| d / 2.0))
        .or_else(|| args.pos(0).and_then(Value::strict_num))
        .unwrap_or(1.0);
    if !(r.is_finite() && r > 0.0) {
        return Ok(None);
    }
    if let Some(facets) = crate::facets::of(args, env, Some(r)) {
        crate::facets::warn_deferred(ev, pos, "sphere()", &facets);
    }
    let anchor = shapes3d::anchor_arg(
        args,
        pos,
        "sphere",
        None,
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        attachments::AnchorKind::Spheroid,
    )?;
    shapes3d::place_anchored(
        ev,
        args,
        children,
        env,
        pos,
        "sphere",
        shapes3d::Anchored {
            body: Shape::Sphere(r),
            center_shift: [0.0, 0.0, 0.0],
            geom: attachments::spheroid(r),
            anchor,
        },
    )
}

fn prim_cylinder(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let h = args
        .num("h", 0)
        .ok_or_else(|| Diag::eval(pos, "cylinder() needs a height `h`"))?;
    if h <= 0.0 {
        return Err(Diag::eval(pos, "cylinder() needs a positive height"));
    }
    let named = |k: &str| args.named(k).and_then(Value::strict_num);
    let (r1, r2) = if let Some(v) = named("r1") {
        (v, named("r2").unwrap_or(v))
    } else if let Some(d) = named("d1") {
        (d / 2.0, named("d2").map(|d| d / 2.0).unwrap_or(d / 2.0))
    } else if let Some(v) = named("r") {
        (v, v)
    } else if let Some(d) = named("d") {
        (d / 2.0, d / 2.0)
    } else {
        let first = args.pos(1).and_then(Value::strict_num).ok_or_else(|| {
            Diag::eval(
                pos,
                "cylinder() needs a radius (`r`, `d`, `r1`/`r2` or `d1`/`d2`)",
            )
        })?;
        let second = args.pos(2).and_then(Value::strict_num).unwrap_or(first);
        (first, second)
    };
    if r1 <= 0.0 && r2 <= 0.0 {
        return Err(Diag::eval(pos, "cylinder() needs a positive radius"));
    }
    if r1 < 0.0 || r2 < 0.0 {
        return Err(Diag::eval(pos, "cylinder() radii must not be negative"));
    }
    if let Some(facets) = crate::facets::of(args, env, Some(r1.max(r2))) {
        crate::facets::warn_deferred(ev, pos, "cylinder()", &facets);
    }
    let center = shapes3d::center_arg(args, 3).or_else(|| match args.pos(2) {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    });
    let body = if r1 == r2 {
        Shape::Cylinder {
            radius: r1,
            height: h,
        }
    } else {
        Shape::Cone {
            radius_bottom: r1,
            radius_top: r2,
            height: h,
        }
    };
    let anchor = shapes3d::anchor_arg(
        args,
        pos,
        "cylinder",
        center,
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
        attachments::AnchorKind::Conoid,
    )?;
    shapes3d::place_anchored(
        ev,
        args,
        children,
        env,
        pos,
        "cylinder",
        shapes3d::Anchored {
            body,
            center_shift: [0.0, 0.0, -h / 2.0],
            geom: attachments::conoid(r1, r2, h),
            anchor,
        },
    )
}

fn prim_square(args: &EArgs) -> Result<Option<Shape>, Diag> {
    let size = match args.named("size").or_else(|| args.pos(0)) {
        None | Some(Value::Undef) => [1.0; 2],
        Some(v) => match v.strict_num() {
            Some(n) => [n; 2],
            None => square_size(v),
        },
    };
    if size.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
        return Ok(None);
    }
    let center = args
        .named("center")
        .map(Value::truthy)
        .unwrap_or_else(|| args.pos(1).map(Value::truthy).unwrap_or(false));
    Ok(Some(Shape::Square { size, center }))
}

fn square_size(v: &Value) -> [f64; 2] {
    let Some(items) = v.as_list() else {
        return [1.0; 2];
    };
    if items.len() != 2 {
        return [1.0; 2];
    }
    let mut out = [0.0; 2];
    for (i, item) in items.iter().enumerate() {
        match item.strict_num() {
            Some(n) => out[i] = n,
            None => return [1.0; 2],
        }
    }
    out
}

fn prim_circle(args: &EArgs, env: &crate::value::Env) -> Result<Option<Shape>, Diag> {
    let radius = args
        .named("r")
        .and_then(Value::strict_num)
        .or_else(|| args.named("d").and_then(Value::strict_num).map(|d| d / 2.0))
        .or_else(|| args.pos(0).and_then(Value::strict_num))
        .unwrap_or(1.0);
    if !(radius.is_finite() && radius > 0.0) {
        return Ok(None);
    }
    Ok(Some(Shape::Circle {
        radius,
        segments: circle_segments(args, env),
    }))
}

fn circle_segments(args: &EArgs, env: &crate::value::Env) -> u32 {
    let raw = args
        .named("$fn")
        .and_then(Value::as_num)
        .or_else(|| env.get("$fn").and_then(|v| v.as_num()))
        .unwrap_or(0.0);
    if raw.is_finite() && raw >= 3.0 {
        raw.round() as u32
    } else {
        0
    }
}

fn prim_polygon(args: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
    if args.named("paths").is_some() {
        return Err(Diag::eval(
            pos,
            "polygon() `paths=` (several outlines or holes) is not supported; \
the OpenSCAD importer lowers a single outline, given by `points` in order",
        ));
    }
    let points = args
        .named("points")
        .or_else(|| args.pos(0))
        .ok_or_else(|| Diag::eval(pos, "polygon() needs `points`"))?
        .as_list()
        .ok_or_else(|| Diag::eval(pos, "polygon(): `points` must be a list of [x, y] pairs"))?;
    let mut out = Vec::with_capacity(points.len());
    for (i, point) in points.iter().enumerate() {
        out.push(
            point
                .as_vec2(false)
                .map_err(|e| Diag::eval(pos, format!("polygon(): point {i}: {e}")))?,
        );
    }
    Ok(Some(Shape::Polygon(out)))
}

const OPENSCAD_SIZE_TO_EM: f64 = 100.0 / 72.0;

pub(crate) fn prim_text(ev: &mut Evaluator, args: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
    if text_renders_nothing(args) {
        return Ok(None);
    }
    known_args(
        args,
        pos,
        "text()",
        &[
            "text",
            "size",
            "font",
            "halign",
            "valign",
            "spacing",
            "direction",
            "language",
            "script",
        ],
    )?;
    for (name, why) in [
        (
            "direction",
            "`direction` picks a writing direction, and this importer lays every string out left \
             to right",
        ),
        (
            "language",
            "`language` selects OpenType shaping rules, and this importer does no shaping",
        ),
        (
            "script",
            "`script` selects a writing system's shaping rules, and this importer does no shaping",
        ),
    ] {
        if args.named(name).is_some() {
            return Err(Diag::eval(
                pos,
                format!(
                    "text(): {why}; a parameter it cannot honour is refused rather than ignored, \
                     so omit `{name}` to get the one layout there is"
                ),
            ));
        }
    }
    if let Some(value) = args.named("spacing").or_else(|| args.pos(5)) {
        if value.strict_num() != Some(1.0) {
            return Err(Diag::eval(
                pos,
                "text(): `spacing` is refused unless it is 1, which is the spacing this importer \
                 produces; any other value multiplies the advance between characters, which the \
                 Geometry tree cannot carry",
            ));
        }
    }
    let label = args
        .named("text")
        .or_else(|| args.pos(0))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let size = match args.named("size").or_else(|| args.pos(1)) {
        None | Some(Value::Undef) => 10.0,
        Some(value) => value.strict_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("text(): `size` must be a number, got {}", value.type_name()),
            )
        })?,
    };
    if !(size.is_finite() && size > 0.0) {
        return Err(Diag::eval(
            pos,
            format!("text(): `size` must be positive, got {size}"),
        ));
    }
    let font = match args.named("font").or_else(|| args.pos(2)) {
        None | Some(Value::Undef) => BUNDLED_FONT_NAME.to_string(),
        Some(Value::Str(name)) if name.is_empty() => BUNDLED_FONT_NAME.to_string(),
        Some(Value::Str(name)) => {
            if name.as_ref() == BUNDLED_FONT_NAME {
                name.to_string()
            } else if let Some(style) = font_style_only(name) {
                ev.warn(
                    pos,
                    format!(
                        "text(): the font \"{name}\" names the style \"{style}\" and no family, so \
                         it draws the bundled face {BUNDLED_FONT_NAME:?}; this build carries that \
                         one face in one weight, so the style is not applied and the regular weight \
                         is drawn instead"
                    ),
                );
                BUNDLED_FONT_NAME.to_string()
            } else {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "text(): the font \"{name}\" is not the one this build carries, and \
                         substituting another would silently render a typeface the model did not \
                         ask for; the bundled font is {BUNDLED_FONT_NAME:?}, and an absent `font` \
                         selects it"
                    ),
                ));
            }
        }
        Some(value) => {
            return Err(Diag::eval(
                pos,
                format!("text(): `font` must be a string, got {}", value.type_name()),
            ))
        }
    };
    let alignment = match args.named("halign").or_else(|| args.pos(3)) {
        None | Some(Value::Undef) => TextAlignment::Left,
        Some(value) => match value.as_str() {
            Some("left") => TextAlignment::Left,
            Some("center" | "centre") => TextAlignment::Center,
            Some("right") => TextAlignment::Right,
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "text(): `halign` must be \"left\", \"center\" or \"right\", got {}",
                        other
                            .map(|name| format!("\"{name}\""))
                            .unwrap_or_else(|| value.type_name().to_string())
                    ),
                ))
            }
        },
    };
    let vertical_alignment = match args.named("valign").or_else(|| args.pos(4)) {
        None | Some(Value::Undef) => VerticalAlignment::Bottom,
        Some(value) => match value.as_str() {
            Some("bottom") => VerticalAlignment::Bottom,
            Some("center" | "centre") => VerticalAlignment::Center,
            Some("top") => VerticalAlignment::Top,
            Some("baseline") => VerticalAlignment::TopFirstLine,
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "text(): `valign` must be \"top\", \"center\", \"bottom\" or \"baseline\", \
                         got {}",
                        other
                            .map(|name| format!("\"{name}\""))
                            .unwrap_or_else(|| value.type_name().to_string())
                    ),
                ))
            }
        },
    };
    Ok(Some(Shape::Text2D {
        text: label,
        font,
        size: size * OPENSCAD_SIZE_TO_EM,
        alignment,
        vertical_alignment,
    }))
}

fn linear_extrude(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let height = args
        .num("height", 0)
        .ok_or_else(|| Diag::eval(pos, "linear_extrude() needs a height"))?;
    let center = args
        .named("center")
        .map(Value::truthy)
        .unwrap_or_else(|| args.pos(1).map(Value::truthy).unwrap_or(false));
    let twist = match args.get("twist", 3) {
        None => 0.0,
        Some(v) => v.as_num().ok_or_else(|| {
            Diag::eval(pos, "linear_extrude(): `twist` must be a number of degrees")
        })?,
    };
    let scale = match args.get("scale", 5) {
        None => [1.0, 1.0],
        Some(v) => v.as_vec2(true).map_err(|e| {
            Diag::eval(
                pos,
                format!("linear_extrude(): `scale` must be a number or a 2-vector [x, y]; {e}"),
            )
        })?,
    };
    let scale = [
        if scale[0] < 0.0 { 0.0 } else { scale[0] },
        if scale[1] < 0.0 { 0.0 } else { scale[1] },
    ];
    let slices = args
        .num("slices", 4)
        .unwrap_or(0.0)
        .clamp(0.0, u32::MAX as f64) as u32;
    let Some(child) = children_union(ev, children, env)? else {
        return Ok(None);
    };
    Ok(Some(Shape::LinearExtrude {
        child: Box::new(child),
        height,
        center,
        twist,
        scale,
        slices,
    }))
}

fn hull(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    known_args(args, pos, "hull()", &["convexity"])?;
    Ok(children_union(ev, children, env)?.map(|child| Shape::Hull(Box::new(child))))
}

fn offset(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    known_args(
        args,
        pos,
        "offset()",
        &["r", "delta", "chamfer", "convexity"],
    )?;
    let r = offset_number(ev, args, "r", 0, pos);
    let delta = offset_number(ev, args, "delta", 1, pos);
    let chamfer = offset_chamfer(ev, args, pos);
    let (delta, join) = match (r, delta) {
        (Some(r), delta) => {
            if delta.is_some() {
                ev.warn(
                    pos,
                    "offset(): `delta` is ignored because `r` is defined too, as OpenSCAD does; `r` \
                     grows the outline with a round join and `delta` with a sharp one",
                );
            }
            (r, OffsetJoin::Round)
        }
        (None, Some(delta)) if chamfer => (delta, OffsetJoin::Chamfer),
        (None, Some(delta)) => (delta, OffsetJoin::Sharp),
        (None, None) => (1.0, OffsetJoin::Round),
    };
    let Some(child) = children_union(ev, children, env)? else {
        return Ok(None);
    };
    if !is_2d(&child) {
        return Err(Diag::eval(
            pos,
            "offset() of a 3D child is not supported: the Geometry tree's Offset op grows or shrinks \
             a 2D region only, so the importer refuses the 3D form instead of returning the unoffset \
             solid",
        ));
    }
    if join == OffsetJoin::Round && delta != 0.0 {
        if let Some(facets) = crate::facets::of(args, env, Some(delta.abs())) {
            crate::facets::warn_deferred(ev, pos, "offset()", &facets);
        }
    }
    Ok(Some(Shape::Offset {
        child: Box::new(child),
        delta,
        segments: circle_segments(args, env),
        join,
    }))
}

fn offset_number(
    ev: &mut Evaluator,
    args: &EArgs,
    name: &str,
    idx: usize,
    pos: Pos,
) -> Option<f64> {
    let value = args.get(name, idx)?;
    match value.strict_num() {
        Some(n) => Some(n),
        None => {
            if !value.is_undef() {
                ev.warn(
                    pos,
                    format!(
                        "offset(): `{name}` is {}, which OpenSCAD does not read as a distance and so \
                         ignores; the importer reads it the same way, so `{name}` has no effect",
                        value.type_name()
                    ),
                );
            }
            None
        }
    }
}

fn offset_chamfer(ev: &mut Evaluator, args: &EArgs, pos: Pos) -> bool {
    match args.get("chamfer", 2) {
        None | Some(Value::Undef) | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(other) => {
            ev.warn(
                pos,
                format!(
                    "offset(): `chamfer` is {}, not a boolean, and OpenSCAD only chamfers when it is \
                     `true`; the importer reads it the same way, so the offset keeps a sharp join",
                    other.type_name()
                ),
            );
            false
        }
    }
}

fn rotate_extrude(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    known_args(args, pos, "rotate_extrude()", &["angle", "convexity"])?;
    let angle = match args.get("angle", 0) {
        None => 360.0,
        Some(v) => v.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "rotate_extrude(): `angle` must be a number of degrees, got {}",
                    v.type_name()
                ),
            )
        })?,
    };
    if !angle.is_finite() || !(0.0..=360.0).contains(&angle) {
        return Err(Diag::eval(
            pos,
            format!(
                "rotate_extrude(): `angle` must be between 0 and 360 degrees, got {angle}; the Kernel \
                 reads a negative or over-full turn as a full revolve"
            ),
        ));
    }
    let Some(child) = children_union(ev, children, env)? else {
        return Ok(None);
    };
    if !is_2d(&child) {
        return Err(Diag::eval(
            pos,
            "rotate_extrude() needs a 2D child (a square, circle, polygon or 2D region) to revolve \
             about the Z axis; the child is 3D, so there is no profile",
        ));
    }
    if let Some(facets) = crate::facets::of(args, env, crate::facets::profile_radius(&child)) {
        crate::facets::warn_deferred(ev, pos, "rotate_extrude()", &facets);
    }
    Ok(Some(Shape::RotateExtrude {
        child: Box::new(child),
        angle,
        segments: circle_segments(args, env),
    }))
}

fn projection(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    known_args(args, pos, "projection()", &["cut", "convexity"])?;
    let cut = args.get("cut", 0).map(Value::truthy).unwrap_or(false);
    let Some(child) = children_union(ev, children, env)? else {
        return Ok(None);
    };
    Ok(Some(Shape::Projection {
        child: Box::new(child),
        cut,
    }))
}

fn resize(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    known_args(args, pos, "resize()", &["newsize", "auto", "convexity"])?;
    let newsize = args
        .get("newsize", 0)
        .ok_or_else(|| Diag::eval(pos, "resize() needs `newsize`"))?;
    let size = newsize.as_vec3(true).map_err(|e| {
        Diag::eval(
            pos,
            format!("resize(): `newsize` {e}; give a number or a 3-vector"),
        )
    })?;
    let requested = match args.get("auto", 1) {
        None => [false; 3],
        Some(v) => bools3(v).map_err(|e| Diag::eval(pos, format!("resize(): `auto` {e}")))?,
    };
    let Some(child) = children_union(ev, children, env)? else {
        return Ok(None);
    };
    let mut auto = [false; 3];
    for (i, target) in size.iter().enumerate() {
        if *target != 0.0 {
            continue;
        }
        if !requested[i] {
            return Err(Diag::eval(
                pos,
                format!(
                    "resize(): `newsize` entry {} is 0, which OpenSCAD reads as leaving that dimension \
                     alone; the Kernel's Resize op models only explicit target sizes plus the \
                     auto-scaling derived from them, so the importer refuses it instead of collapsing \
                     the dimension — give a non-zero target, or set `auto` for that axis",
                    i + 1
                ),
            ));
        }
        auto[i] = true;
    }
    if size.iter().all(|target| *target == 0.0) {
        return Err(Diag::eval(
            pos,
            "resize(): every `newsize` entry is 0, so no dimension is left to derive the auto-scale \
             factor from",
        ));
    }
    Ok(Some(Shape::Resize {
        child: Box::new(child),
        size,
        auto,
    }))
}

fn is_2d(s: &Shape) -> bool {
    match s {
        Shape::Square { .. } | Shape::Circle { .. } | Shape::Polygon(_) | Shape::Text2D { .. } => {
            true
        }
        Shape::Union(a, b) | Shape::Difference(a, b) | Shape::Intersection(a, b) => {
            is_2d(a) && is_2d(b)
        }
        Shape::Translate(by, child) => by[2] == 0.0 && is_2d(child),
        Shape::Rotate(angles, child) => angles[0] == 0.0 && angles[1] == 0.0 && is_2d(child),
        Shape::Scale(by, child) => by[2] != 0.0 && is_2d(child),
        Shape::Mirror { normal, child, .. } => normal[2] == 0.0 && is_2d(child),
        Shape::Offset { child, .. } => is_2d(child),
        Shape::Projection { .. } => true,
        Shape::Hull(child) => is_2d(child),
        _ => false,
    }
}

fn bools3(v: &Value) -> Result<[bool; 3], String> {
    match v.as_list() {
        None => Ok([v.truthy(); 3]),
        Some(items) if items.len() == 3 => {
            Ok([items[0].truthy(), items[1].truthy(), items[2].truthy()])
        }
        Some(items) => Err(format!(
            "must be a boolean or a 3-vector, got {} elements",
            items.len()
        )),
    }
}

fn known_args(args: &EArgs, pos: Pos, ctx: &str, allowed: &[&str]) -> Result<(), Diag> {
    for name in args.named.keys() {
        if name.starts_with('$') || allowed.contains(&name.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` is not an argument of {ctx}, and the importer refuses arguments it \
                 cannot honour"
            ),
        ));
    }
    Ok(())
}

fn rotate(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let a = args.named("a").or_else(|| args.pos(0));
    let axis = args.named("v").or_else(|| args.pos(1));
    let euler = match a {
        Some(Value::List(items)) if items.len() == 2 || items.len() == 3 => {
            let mut out = [0.0; 3];
            for (i, it) in items.iter().enumerate() {
                out[i] = it.as_num().ok_or_else(|| {
                    Diag::eval(pos, format!("rotate(): angle {} is not a number", i + 1))
                })?;
            }
            shape::oscad_euler_to_tree(out)
        }
        Some(v) => {
            let angle = v.as_num().ok_or_else(|| {
                Diag::eval(pos, "rotate(): `a` must be a number or a 2- or 3-vector")
            })?;
            match axis {
                Some(ax) => {
                    let axis = ax
                        .as_vec3(false)
                        .map_err(|e| Diag::eval(pos, format!("rotate(): {e}")))?;
                    let m = matrix_from_axis_angle(axis, angle);
                    shape::tree_euler_from_matrix(m)
                }
                None => [0.0, 0.0, angle],
            }
        }
        None => match axis {
            Some(_) => [0.0, 0.0, 0.0],
            None => return Err(Diag::eval(pos, "rotate() needs an angle `a`")),
        },
    };
    Ok(children_union(ev, children, env)?.map(|s| s.rotate(euler)))
}

fn multmatrix(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    let Some(m) = args.get("m", 0) else {
        return Err(Diag::eval(pos, "multmatrix() needs a matrix"));
    };
    let rows = m
        .as_list()
        .ok_or_else(|| Diag::eval(pos, "multmatrix(): the matrix must be a list of rows"))?;
    if !(3..=4).contains(&rows.len()) {
        return Err(Diag::eval(
            pos,
            "multmatrix(): the matrix must have 3 or 4 rows",
        ));
    }
    let width = rows[0]
        .as_list()
        .map(|row| row.len())
        .ok_or_else(|| Diag::eval(pos, "multmatrix(): row 0 is not a list"))?;
    if !(3..=4).contains(&width) {
        return Err(Diag::eval(
            pos,
            "multmatrix(): each row needs 3 or 4 columns",
        ));
    }
    let mut matrix = [0.0f64; 12];
    for (i, row) in rows.iter().enumerate().take(3) {
        let entries = row
            .as_list()
            .ok_or_else(|| Diag::eval(pos, format!("multmatrix(): row {i} is not a list")))?;
        if entries.len() != width {
            return Err(Diag::eval(
                pos,
                format!(
                    "multmatrix(): row {i} has {} columns, the others have {width}",
                    entries.len()
                ),
            ));
        }
        for (j, entry) in entries.iter().enumerate() {
            let value = entry
                .as_num()
                .ok_or_else(|| Diag::eval(pos, "multmatrix(): every entry must be a number"))?;
            matrix[i * 4 + j] = value;
        }
    }
    if rows.len() == 4 {
        let affine_row = match rows[3].as_list().map(|r| r.to_vec()) {
            Some(entries) if entries.len() == 3 => {
                entries.iter().all(|entry| entry.as_num() == Some(0.0))
            }
            Some(entries) if entries.len() == 4 => {
                entries[..3].iter().all(|entry| entry.as_num() == Some(0.0))
                    && entries[3].as_num() == Some(1.0)
            }
            _ => false,
        };
        if !affine_row {
            return Err(Diag::eval(
                pos,
                "multmatrix(): the last row must be 0 0 0 1 (a projective transform is not a Geometry-tree shape)",
            ));
        }
    }
    Ok(children_union(ev, children, env)?.map(|s| s.affine(matrix)))
}

fn difference(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    Ok(shape::difference_slots(ev.child_slots(children, env)?))
}

fn intersection(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    Ok(shape::intersection_slots(ev.child_slots(children, env)?))
}

fn text_renders_nothing(args: &EArgs) -> bool {
    match args.named("text").or_else(|| args.pos(0)) {
        None | Some(Value::Undef) => true,
        Some(value) => value.as_str().is_some_and(str::is_empty),
    }
}

fn font_style_only(name: &str) -> Option<&str> {
    let style = name.strip_prefix(':')?;
    Some(style.strip_prefix("style=").unwrap_or(style))
}

fn children_union(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &crate::value::Env,
) -> Result<Option<Shape>, Diag> {
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}

fn vec3(
    args: &EArgs,
    name: &str,
    idx: usize,
    allow_scalar: bool,
    pad: f64,
    pos: Pos,
    ctx: &str,
) -> Result<[f64; 3], Diag> {
    let v = args
        .get(name, idx)
        .ok_or_else(|| Diag::eval(pos, format!("{ctx} needs `{name}`")))?;
    vec3_lenient(v, allow_scalar, pad).map_err(|e| Diag::eval(pos, format!("{ctx}: {e}")))
}

fn vec3_lenient(v: &Value, allow_scalar: bool, pad: f64) -> Result<[f64; 3], String> {
    if let Some(items) = v.as_list() {
        if items.len() == 2 || items.len() == 3 {
            let mut out = [0.0, 0.0, pad];
            for (i, item) in items.iter().enumerate() {
                out[i] = item
                    .as_num()
                    .ok_or_else(|| format!("vector component {i} is not a number"))?;
            }
            return Ok(out);
        }
        return Err(format!(
            "expected a 2- or 3-vector, got {} elements",
            items.len()
        ));
    }
    if allow_scalar {
        if let Some(n) = v.as_num() {
            return Ok([n, n, n]);
        }
    }
    Err(format!("expected a 2- or 3-vector, got {}", v.type_name()))
}

fn fold_numbers(args: &EArgs, min: bool, pos: Pos, name: &str) -> Result<f64, Diag> {
    let mut nums = Vec::new();
    if args.positional.len() == 1 {
        if let Some(items) = args.positional[0].as_list() {
            for v in items {
                nums.push(v.as_num().ok_or_else(|| {
                    Diag::eval(pos, format!("{name}(): the list has a non-number"))
                })?);
            }
        } else {
            nums.push(
                args.positional[0]
                    .as_num()
                    .ok_or_else(|| Diag::eval(pos, format!("{name}() needs numbers")))?,
            );
        }
    } else {
        for v in &args.positional {
            nums.push(
                v.as_num()
                    .ok_or_else(|| Diag::eval(pos, format!("{name}() needs numbers")))?,
            );
        }
    }
    let first = nums
        .into_iter()
        .reduce(|a, b| if min { a.min(b) } else { a.max(b) })
        .ok_or_else(|| Diag::eval(pos, format!("{name}() needs at least one number")))?;
    Ok(first)
}

pub(crate) fn unsupported_module(name: &str, pos: Pos) -> Diag {
    let reason = match name {
        "minkowski" => "`minkowski` is a set operation the Geometry tree does not carry",
        "surface" | "import" | "import_stl" | "import_dxf" | "import_off" | "import_obj" => {
            "file imports read external data, which cannot be content-addressed (ADR §Tree)"
        }
        _ => "it has no Geometry-tree equivalent",
    };
    Diag::eval(
        pos,
        format!("`{name}()` is not supported by the OpenSCAD importer yet: {reason}"),
    )
}
