use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

const HALF_MASK_DEFAULT: f64 = 100.0;

const GRID_COPY_LIMIT: i128 = 1_000_000;

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "top_half" | "bottom_half" => half(ev, name, args, children, pos, env),
        "grid_copies" => grid_copies(ev, args, children, pos, env),
        "yflip_copy" => yflip_copy(ev, args, children, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 partition or distributor"),
        )),
    }
}

fn children_union(ev: &mut Evaluator, children: &[Stmt], env: &Env) -> Result<Option<Shape>, Diag> {
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}

fn half(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_args(name, args, &["s", "z"], 2, pos)?;
    let s = match args.get("s", 0) {
        None => HALF_MASK_DEFAULT,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `s` must be a number")))?,
    };
    if !s.is_finite() || s <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): `s` must be a positive number, got {s}"),
        ));
    }
    let z = match args.get("z", 1) {
        None => 0.0,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `z` must be a number")))?,
    };
    if !z.is_finite() {
        return Err(Diag::eval(
            pos,
            format!("{name}(): `z` must be a finite number"),
        ));
    }
    let child = children_union(ev, children, env)?
        .ok_or_else(|| Diag::eval(pos, format!("{name}() needs children to cut")))?;
    let mask = if name == "top_half" {
        Shape::Cube([s, s, s]).translate([-s / 2.0, -s / 2.0, z])
    } else {
        Shape::Cube([s, s, s]).translate([-s / 2.0, -s / 2.0, z - s])
    };
    Ok(Some(child.intersection(mask)))
}

fn grid_copies(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_args(
        "grid_copies",
        args,
        &[
            "spacing", "n", "size", "stagger", "inside", "nonzero", "axes",
        ],
        7,
        pos,
    )?;

    if let Some(v) = args.get("stagger", 3) {
        if !matches!(v, Value::Bool(false)) {
            return Err(Diag::eval(
                pos,
                "grid_copies(): only a plain square grid (`stagger=false`) is supported; \
`stagger=true`/`\"alt\"` builds a hexagonal grid the Geometry tree cannot express",
            ));
        }
    }
    if args.get("inside", 4).is_some() {
        return Err(Diag::eval(
            pos,
            "grid_copies(): `inside=` keeps only the copies inside a polygon or region, \
which the importer cannot evaluate",
        ));
    }
    if args.get("nonzero", 5).is_some() {
        return Err(Diag::eval(
            pos,
            "grid_copies(): `nonzero=` only applies to `inside=`, which is not supported",
        ));
    }
    if let Some(v) = args.get("axes", 6) {
        let axes = v
            .as_str()
            .ok_or_else(|| Diag::eval(pos, "grid_copies(): `axes` must be a two-letter string"))?;
        if axes != "xy" {
            return Err(Diag::eval(
                pos,
                format!("grid_copies(): only `axes=\"xy\"` is supported, got `{axes}`"),
            ));
        }
    }

    let size = match args.get("size", 2) {
        None => None,
        Some(v) => Some(pair(v, "grid_copies(): `size`", pos)?),
    };
    let n_arg = match args.get("n", 1) {
        None => None,
        Some(v) => Some(pair(v, "grid_copies(): `n`", pos)?),
    };
    let spacing = match args.get("spacing", 0) {
        Some(v) => Some(pair(v, "grid_copies(): `spacing`", pos)?),
        None => size.map(|sz| match n_arg {
            Some(nn) => [sz[0] / (nn[0] - 1.0), sz[1] / (nn[1] - 1.0)],
            None => sz,
        }),
    };
    let n = match n_arg {
        Some(nn) => nn,
        None => match (size, spacing) {
            (Some(sz), Some(sp)) => [(sz[0] / sp[0]).floor() + 1.0, (sz[1] / sp[1]).floor() + 1.0],
            _ => [2.0, 2.0],
        },
    };
    let Some(spacing) = spacing else {
        return Err(Diag::eval(
            pos,
            "grid_copies() needs a `spacing` (a number or [x, y] pair), or a `size` to derive it from",
        ));
    };
    if !spacing[0].is_finite() || !spacing[1].is_finite() {
        return Err(Diag::eval(
            pos,
            "grid_copies(): the derived `spacing` is not finite (check `size` and `n`)",
        ));
    }
    if n.iter().any(|c| !c.is_finite() || *c != c.round()) {
        return Err(Diag::eval(
            pos,
            format!(
                "grid_copies(): the number of columns and rows must be whole numbers, got [{}, {}]",
                n[0], n[1]
            ),
        ));
    }

    let cols = n[0] as i128;
    let rows = n[1] as i128;
    if cols > 0 && rows > 0 && cols * rows > GRID_COPY_LIMIT {
        return Err(Diag::eval(
            pos,
            format!(
                "grid_copies(): {cols} by {rows} copies exceeds the {GRID_COPY_LIMIT}-copy limit"
            ),
        ));
    }

    let child = children_union(ev, children, env)?
        .ok_or_else(|| Diag::eval(pos, "grid_copies() needs children to copy"))?;
    let offset = [
        spacing[0] * (n[0] - 1.0) / 2.0,
        spacing[1] * (n[1] - 1.0) / 2.0,
    ];
    let mut copies = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            copies.push(child.clone().translate([
                col as f64 * spacing[0] - offset[0],
                row as f64 * spacing[1] - offset[1],
                0.0,
            ]));
        }
    }
    Ok(shape::union_all(copies))
}

fn yflip_copy(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_args("yflip_copy", args, &["offset", "y"], 2, pos)?;
    let offset = number(args, "offset", 0, 0.0, "yflip_copy", pos)?;
    let y = number(args, "y", 1, 0.0, "yflip_copy", pos)?;
    let child = children_union(ev, children, env)?
        .ok_or_else(|| Diag::eval(pos, "yflip_copy() needs children to copy"))?;
    let original = child.translate([0.0, offset, 0.0]);
    let copy = original.clone().mirror([0.0, y, 0.0], [0.0, 1.0, 0.0]);
    Ok(Some(original.union(copy)))
}

fn check_args(
    name: &str,
    args: &EArgs,
    allowed: &[&str],
    max_positional: usize,
    pos: Pos,
) -> Result<(), Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("{name}(): the `{key}` argument is not supported by the importer"),
        ));
    }
    if args.positional.len() > max_positional {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): expected at most {max_positional} positional argument(s), got {}",
                args.positional.len()
            ),
        ));
    }
    Ok(())
}

fn pair(v: &Value, ctx: &str, pos: Pos) -> Result<[f64; 2], Diag> {
    match v {
        Value::Num(n) => Ok([*n, *n]),
        Value::List(items) if items.len() == 2 => {
            let mut out = [0.0; 2];
            for (i, it) in items.iter().enumerate() {
                out[i] = it.as_num().ok_or_else(|| {
                    Diag::eval(pos, format!("{ctx}: component {} is not a number", i + 1))
                })?;
            }
            Ok(out)
        }
        Value::List(items) => Err(Diag::eval(
            pos,
            format!(
                "{ctx}: expected a number or [x, y] pair, got {} elements",
                items.len()
            ),
        )),
        other => Err(Diag::eval(
            pos,
            format!(
                "{ctx}: expected a number or [x, y] pair, got {}",
                other.type_name()
            ),
        )),
    }
}

fn number(
    args: &EArgs,
    key: &str,
    idx: usize,
    default: f64,
    name: &str,
    pos: Pos,
) -> Result<f64, Diag> {
    match args.get(key, idx) {
        None => Ok(default),
        Some(v) => {
            let n = v
                .as_num()
                .ok_or_else(|| Diag::eval(pos, format!("{name}(): `{key}` must be a number")))?;
            if !n.is_finite() {
                return Err(Diag::eval(
                    pos,
                    format!("{name}(): `{key}` must be a finite number"),
                ));
            }
            Ok(n)
        }
    }
}
