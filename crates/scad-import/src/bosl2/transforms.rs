use crate::builtins::{cos_degrees, sin_degrees};
use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

struct Axis {
    param: &'static str,
    index: usize,
    sign: f64,
}

struct SingleRot {
    axis: usize,
    vector: bool,
}

struct Shear {
    factor: &'static str,
    angle: &'static str,
    row: usize,
    column: usize,
}

const SHEARS: [Shear; 6] = [
    Shear {
        factor: "sxy",
        angle: "axy",
        row: 0,
        column: 1,
    },
    Shear {
        factor: "sxz",
        angle: "axz",
        row: 0,
        column: 2,
    },
    Shear {
        factor: "syx",
        angle: "ayx",
        row: 1,
        column: 0,
    },
    Shear {
        factor: "syz",
        angle: "ayz",
        row: 1,
        column: 2,
    },
    Shear {
        factor: "szx",
        angle: "azx",
        row: 2,
        column: 0,
    },
    Shear {
        factor: "szy",
        angle: "azy",
        row: 2,
        column: 1,
    },
];

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "up" | "zmove" => translate_axis(
            ev,
            name,
            Axis {
                param: "z",
                index: 2,
                sign: 1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "down" => translate_axis(
            ev,
            name,
            Axis {
                param: "z",
                index: 2,
                sign: -1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "left" => translate_axis(
            ev,
            name,
            Axis {
                param: "x",
                index: 0,
                sign: -1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "right" => translate_axis(
            ev,
            name,
            Axis {
                param: "x",
                index: 0,
                sign: 1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "fwd" => translate_axis(
            ev,
            name,
            Axis {
                param: "y",
                index: 1,
                sign: -1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "back" => translate_axis(
            ev,
            name,
            Axis {
                param: "y",
                index: 1,
                sign: 1.0,
            },
            args,
            children,
            pos,
            env,
        ),
        "xrot" => rotate_axis(
            ev,
            name,
            SingleRot {
                axis: 0,
                vector: false,
            },
            args,
            children,
            pos,
            env,
        ),
        "yrot" => rotate_axis(
            ev,
            name,
            SingleRot {
                axis: 1,
                vector: false,
            },
            args,
            children,
            pos,
            env,
        ),
        "zrot" => rotate_axis(
            ev,
            name,
            SingleRot {
                axis: 2,
                vector: true,
            },
            args,
            children,
            pos,
            env,
        ),
        "rot" => rot(ev, args, children, pos, env),
        "zscale" => zscale(ev, args, children, pos, env),
        "skew" => skew(ev, args, children, pos, env),
        other => Err(crate::builtins::unsupported_module(other, pos)),
    }
}

fn translate_axis(
    ev: &mut Evaluator,
    name: &str,
    axis: Axis,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, name, &[axis.param, "p"], pos)?;
    if args.positional.len() > 1 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): the module form does not take a `p=` argument"),
        ));
    }
    ensure_no_point(args, name, pos)?;
    let amount = scalar_arg(args, axis.param, 0.0, name, pos)?;
    let mut by = [0.0, 0.0, 0.0];
    by[axis.index] = axis.sign * amount;
    Ok(children_union(ev, children, env)?.map(|s| s.translate(by)))
}

fn rotate_axis(
    ev: &mut Evaluator,
    name: &str,
    rot: SingleRot,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, name, &["a", "p", "cp"], pos)?;
    if args.positional.len() > 1 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): the module form does not take a `p=` argument"),
        ));
    }
    ensure_no_point(args, name, pos)?;
    let oscad = match args.get("a", 0) {
        None => [0.0, 0.0, 0.0],
        Some(v) => angles_arg(v, rot.axis, rot.vector, name, pos)?,
    };
    let cp = cp_arg(args, name, false, pos)?;
    let euler = shape::oscad_euler_to_vcad(oscad);
    Ok(children_union(ev, children, env)?.map(|s| rotate_with_cp(s, euler, cp)))
}

fn rot(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "rot", &["a", "v", "cp", "from", "to", "reverse"], pos)?;
    if args.positional.len() > 2 {
        return Err(Diag::eval(pos, "rot(): too many positional arguments"));
    }
    if args.named("reverse").is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            "rot(): `reverse=true` is not supported by the importer",
        ));
    }
    let a = args.named("a").or_else(|| args.pos(0));
    let v = args.named("v").or_else(|| args.pos(1));
    let from = args.named("from");
    let to = args.named("to");
    if from.is_some() != to.is_some() {
        return Err(Diag::eval(
            pos,
            "rot(): `from` and `to` must be given together",
        ));
    }
    let cp = cp_arg(args, "rot", false, pos)?;
    let euler = if let (Some(from), Some(to)) = (from, to) {
        if a.is_some() || v.is_some() {
            return Err(Diag::eval(
                pos,
                "rot(): give either `a`/`v` or `from`/`to`, not both",
            ));
        }
        from_to_euler(
            vec3_arg(from, "from", "rot", pos)?,
            vec3_arg(to, "to", "rot", pos)?,
            pos,
        )?
    } else if let Some(axis) = v {
        let axis = vec3_arg(axis, "v", "rot", pos)?;
        if shape::norm(axis) == 0.0 {
            return Err(Diag::eval(pos, "rot(): `v` must be a non-zero axis"));
        }
        let angle = match a {
            None => 0.0,
            Some(a) => a.as_num().ok_or_else(|| {
                Diag::eval(
                    pos,
                    "rot(): with `v`, `a` must be a scalar angle in degrees",
                )
            })?,
        };
        shape::vcad_euler_from_matrix(shape::matrix_from_axis_angle(axis, angle))
    } else {
        let oscad = match a {
            None => [0.0, 0.0, 0.0],
            Some(v) => angles_arg(v, 2, true, "rot", pos)?,
        };
        shape::oscad_euler_to_vcad(oscad)
    };
    Ok(children_union(ev, children, env)?.map(|s| rotate_with_cp(s, euler, cp)))
}

fn zscale(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "zscale", &["z", "p", "cp"], pos)?;
    if args.positional.len() > 1 {
        return Err(Diag::eval(
            pos,
            "zscale(): the module form does not take a `p=` argument",
        ));
    }
    ensure_no_point(args, "zscale", pos)?;
    let z = match args.get("z", 0) {
        None => 1.0,
        Some(Value::List(items)) if items.len() == 3 => {
            let mut v = [0.0; 3];
            for (i, it) in items.iter().enumerate() {
                v[i] = it.as_num().ok_or_else(|| {
                    Diag::eval(pos, "zscale(): every component of `z` must be a number")
                })?;
            }
            if v[0] != 1.0 || v[1] != 1.0 {
                return Err(Diag::eval(
                    pos,
                    "zscale(): scales along z only; the first two components must be 1",
                ));
            }
            v[2]
        }
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, "zscale(): `z` must be a number"))?,
    };
    let cp = cp_arg(args, "zscale", true, pos)?;
    Ok(children_union(ev, children, env)?.map(|s| scale_with_cp(s, [1.0, 1.0, z], cp)))
}

fn skew(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(
        args,
        "skew",
        &[
            "p", "sxy", "axy", "sxz", "axz", "syx", "ayx", "syz", "ayz", "szx", "azx", "szy", "azy",
        ],
        pos,
    )?;
    if !args.positional.is_empty() {
        return Err(Diag::eval(
            pos,
            "skew(): positional arguments bind to `p`, which the module form does not accept",
        ));
    }
    ensure_no_point(args, "skew", pos)?;
    let mut matrix = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let mut shear = false;
    for axis in SHEARS {
        let factor = shear_factor(args, &axis, pos)?;
        shear |= factor != 0.0;
        matrix[axis.row * 4 + axis.column] = factor;
    }
    let child = children_union(ev, children, env)?;
    if !shear {
        return Ok(child);
    }
    Ok(child.map(|s| Shape::Affine {
        child: Box::new(s),
        matrix,
    }))
}

fn shear_factor(args: &EArgs, shear: &Shear, pos: Pos) -> Result<f64, Diag> {
    let factor = args.named(shear.factor).filter(|v| !v.is_undef());
    let angle = args.named(shear.angle).filter(|v| !v.is_undef());
    match (factor, angle) {
        (Some(_), Some(_)) => Err(Diag::eval(
            pos,
            format!(
                "skew(): give either `{}` or `{}`, not both",
                shear.factor, shear.angle
            ),
        )),
        (None, None) => Ok(0.0),
        (Some(value), None) => {
            let factor = value.as_num().ok_or_else(|| {
                Diag::eval(pos, format!("skew(): `{}` must be a number", shear.factor))
            })?;
            finite_factor(factor, shear.factor, pos)
        }
        (None, Some(value)) => {
            let degrees = value.as_num().ok_or_else(|| {
                Diag::eval(
                    pos,
                    format!("skew(): `{}` must be a number of degrees", shear.angle),
                )
            })?;
            finite_factor(degrees.to_radians().tan(), shear.angle, pos)
        }
    }
}

fn finite_factor(value: f64, param: &str, pos: Pos) -> Result<f64, Diag> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Diag::eval(
            pos,
            format!("skew(): `{param}` must be a finite skew factor"),
        ))
    }
}

fn angles_arg(
    value: &Value,
    axis: usize,
    allow_vector: bool,
    name: &str,
    pos: Pos,
) -> Result<[f64; 3], Diag> {
    if let Some(items) = value.as_list() {
        if !allow_vector {
            return Err(Diag::eval(
                pos,
                format!("{name}(): `a` must be a number of degrees, not a vector"),
            ));
        }
        if items.len() != 3 {
            return Err(Diag::eval(
                pos,
                format!("{name}(): a rotation vector must have 3 components"),
            ));
        }
        let mut out = [0.0; 3];
        for (i, it) in items.iter().enumerate() {
            out[i] = it.as_num().ok_or_else(|| {
                Diag::eval(pos, format!("{name}(): angle {} is not a number", i + 1))
            })?;
        }
        return Ok(out);
    }
    let n = value
        .as_num()
        .ok_or_else(|| Diag::eval(pos, format!("{name}(): `a` must be a number of degrees")))?;
    let mut out = [0.0; 3];
    out[axis] = n;
    Ok(out)
}

fn from_to_euler(from: [f64; 3], to: [f64; 3], pos: Pos) -> Result<[f64; 3], Diag> {
    let nf = shape::norm(from);
    let nt = shape::norm(to);
    if nf == 0.0 || nt == 0.0 {
        return Err(Diag::eval(
            pos,
            "rot(): `from` and `to` must be non-zero vectors",
        ));
    }
    let f = [from[0] / nf, from[1] / nf, from[2] / nf];
    let t = [to[0] / nt, to[1] / nt, to[2] / nt];
    if (0..3).all(|i| (f[i] - t[i]).abs() < 1e-9) {
        return Ok([0.0, 0.0, 0.0]);
    }
    let m = if f[2] == 0.0 && t[2] == 0.0 {
        let delta = t[1].atan2(t[0]) - f[1].atan2(f[0]);
        shape::matrix_from_axis_angle([0.0, 0.0, 1.0], delta.to_degrees())
    } else {
        let axis = perpendicular_axis(f, t);
        let dot = (f[0] * t[0] + f[1] * t[1] + f[2] * t[2]).clamp(-1.0, 1.0);
        shape::matrix_from_axis_angle(axis, dot.acos().to_degrees())
    };
    Ok(shape::vcad_euler_from_matrix(m))
}

fn perpendicular_axis(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let cross = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    let n = shape::norm(cross);
    if n > 1e-9 {
        return [cross[0] / n, cross[1] / n, cross[2] / n];
    }
    let abs_b = [b[0].abs(), b[1].abs(), b[2].abs()];
    let up = [0.0, 0.0, 1.0];
    let other = if (0..3).any(|i| (abs_b[i] - up[i]).abs() > 1e-6) {
        up
    } else {
        [1.0, 0.0, 0.0]
    };
    let fallback = [
        b[1] * other[2] - b[2] * other[1],
        b[2] * other[0] - b[0] * other[2],
        b[0] * other[1] - b[1] * other[0],
    ];
    let n = shape::norm(fallback);
    [fallback[0] / n, fallback[1] / n, fallback[2] / n]
}

fn rotate_with_cp(s: Shape, euler: [f64; 3], cp: [f64; 3]) -> Shape {
    if cp == [0.0, 0.0, 0.0] {
        s.rotate(euler)
    } else {
        s.translate(neg(cp)).rotate(euler).translate(cp)
    }
}

fn scale_with_cp(s: Shape, factor: [f64; 3], cp: [f64; 3]) -> Shape {
    if cp == [0.0, 0.0, 0.0] {
        s.scale(factor)
    } else {
        s.translate(neg(cp)).scale(factor).translate(cp)
    }
}

fn neg(v: [f64; 3]) -> [f64; 3] {
    [-v[0], -v[1], -v[2]]
}

fn scalar_arg(args: &EArgs, param: &str, default: f64, name: &str, pos: Pos) -> Result<f64, Diag> {
    match args.get(param, 0) {
        None => Ok(default),
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `{param}` must be a number"))),
    }
}

fn vec3_arg(value: &Value, param: &str, name: &str, pos: Pos) -> Result<[f64; 3], Diag> {
    value
        .as_vec3(false)
        .map_err(|e| Diag::eval(pos, format!("{name}(): `{param}` {e}")))
}

fn cp_arg(args: &EArgs, name: &str, allow_scalar: bool, pos: Pos) -> Result<[f64; 3], Diag> {
    let Some(v) = args.named("cp") else {
        return Ok([0.0, 0.0, 0.0]);
    };
    if allow_scalar {
        if let Some(n) = v.as_num() {
            return Ok([0.0, 0.0, n]);
        }
    }
    let items = v
        .as_list()
        .ok_or_else(|| Diag::eval(pos, format!("{name}(): `cp` must be a vector")))?;
    if items.len() != 2 && items.len() != 3 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): `cp` must have 2 or 3 components"),
        ));
    }
    let mut out = [0.0; 3];
    for (i, it) in items.iter().enumerate() {
        out[i] = it.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("{name}(): `cp` component {} is not a number", i + 1),
            )
        })?;
    }
    Ok(out)
}

fn ensure_no_point(args: &EArgs, name: &str, pos: Pos) -> Result<(), Diag> {
    if args.named("p").is_some_and(|v| !v.is_undef()) {
        return Err(Diag::eval(
            pos,
            format!("{name}(): the module form does not take a `p=` argument"),
        ));
    }
    Ok(())
}

fn check_named(args: &EArgs, name: &str, allowed: &[&str], pos: Pos) -> Result<(), Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("{name}(): unknown argument `{key}`"),
        ));
    }
    Ok(())
}

fn children_union(ev: &mut Evaluator, children: &[Stmt], env: &Env) -> Result<Option<Shape>, Diag> {
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}

pub(crate) fn call_function(name: &str, args: &EArgs, pos: Pos) -> Result<Value, Diag> {
    if name == "zscale" {
        return zscale_function(args, pos);
    }
    if matches!(name, "xrot" | "yrot" | "zrot") {
        return rotate_function(name, args, pos);
    }
    let (param, index, sign) = match name {
        "left" => ("x", 0, -1.0),
        "right" => ("x", 0, 1.0),
        "fwd" => ("y", 1, -1.0),
        "back" => ("y", 1, 1.0),
        "down" => ("z", 2, -1.0),
        "up" | "zmove" => ("z", 2, 1.0),
        other => {
            return Err(Diag::eval(
                pos,
                format!("`{other}()` is a BOSL2 function the importer does not implement yet"),
            ))
        }
    };
    check_named(args, name, &[param, "p"], pos)?;
    if args.positional.len() > 2 {
        return Err(Diag::eval(
            pos,
            format!("{name}() takes the amount to move and the thing to move"),
        ));
    }
    let amount = match args.named(param).or_else(|| args.pos(0)) {
        None => 0.0,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `{param}` must be a number")))?,
    };
    if !amount.is_finite() {
        return Err(Diag::eval(
            pos,
            format!("{name}(): `{param}` must be a finite number"),
        ));
    }
    let target = args
        .named("p")
        .or_else(|| args.pos(1))
        .filter(|v| !v.is_undef());
    if let Some(target) = target {
        return super::vnf::transform(
            target,
            |mut point| {
                point[index] += sign * amount;
                point
            },
            |shape| {
                let mut delta = [0.0; 3];
                delta[index] = sign * amount;
                Some(shape.translate(delta))
            },
            false,
            pos,
            &format!("{name}()"),
        );
    }
    let mut matrix = [0.0f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    matrix[index * 4 + 3] = sign * amount;
    Ok(matrix_value(matrix))
}

fn rotate_function(name: &str, args: &EArgs, pos: Pos) -> Result<Value, Diag> {
    check_named(args, name, &["a", "p"], pos)?;
    if args.positional.len() > 2 {
        return Err(Diag::eval(
            pos,
            format!("{name}() takes the angle and the thing to rotate"),
        ));
    }
    let angle = match args.named("a").or_else(|| args.pos(0)) {
        None => 0.0,
        Some(v) => v
            .as_num()
            .filter(|n| n.is_finite())
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `a` must be a finite number")))?,
    };
    let (s, c) = (sin_degrees(angle), cos_degrees(angle));
    let apply = move |p: [f64; 3]| match name_axis(name) {
        0 => [p[0], p[1] * c - p[2] * s, p[1] * s + p[2] * c],
        1 => [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c],
        _ => [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]],
    };
    let target = args
        .named("p")
        .or_else(|| args.pos(1))
        .filter(|v| !v.is_undef());
    if let Some(target) = target {
        return super::vnf::transform(
            target,
            apply,
            |shape| {
                let mut angles = [0.0; 3];
                angles[name_axis(name)] = angle;
                Some(shape.rotate(angles))
            },
            false,
            pos,
            &format!("{name}()"),
        );
    }
    let columns = [apply([1.0, 0.0, 0.0]), apply([0.0, 1.0, 0.0]), apply([0.0, 0.0, 1.0])];
    let mut matrix = [0.0f64; 16];
    for (col, vector) in columns.iter().enumerate() {
        for (row, value) in vector.iter().enumerate() {
            matrix[row * 4 + col] = *value;
        }
    }
    matrix[15] = 1.0;
    Ok(matrix_value(matrix))
}

fn name_axis(name: &str) -> usize {
    match name {
        "xrot" => 0,
        "yrot" => 1,
        _ => 2,
    }
}

fn zscale_function(args: &EArgs, pos: Pos) -> Result<Value, Diag> {
    check_named(args, "zscale", &["z", "p", "cp"], pos)?;
    if args.positional.len() > 2 {
        return Err(Diag::eval(
            pos,
            "zscale() takes the factor and the thing to scale",
        ));
    }
    let z = match args.named("z").or_else(|| args.pos(0)) {
        None => 1.0,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, "zscale(): the function form takes a numeric `z`"))?,
    };
    let cp = match args.named("cp").or_else(|| args.pos(2)) {
        None => 0.0,
        Some(v) if v.is_undef() => 0.0,
        Some(v) => match v.as_num() {
            Some(n) => n,
            None => v
                .as_vec3(false)
                .map_err(|e| Diag::eval(pos, format!("zscale(): `cp` {e}")))?[2],
        },
    };
    if !z.is_finite() || !cp.is_finite() {
        return Err(Diag::eval(pos, "zscale(): `z` and `cp` must be finite"));
    }
    let target = args
        .named("p")
        .or_else(|| args.pos(1))
        .filter(|v| !v.is_undef());
    if let Some(target) = target {
        return super::vnf::transform(
            target,
            |mut point| {
                point[2] = cp + (point[2] - cp) * z;
                point
            },
            |shape| (z == 1.0).then_some(shape),
            z < 0.0,
            pos,
            "zscale()",
        );
    }
    let mut matrix = [0.0f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = z;
    matrix[11] = cp * (1.0 - z);
    matrix[15] = 1.0;
    Ok(matrix_value(matrix))
}

fn matrix_value(matrix: [f64; 16]) -> Value {
    Value::list(
        (0..4)
            .map(|row| {
                Value::list(
                    (0..4)
                        .map(|col| Value::Num(matrix[row * 4 + col]))
                        .collect(),
                )
            })
            .collect(),
    )
}
