use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

const HALF_MASK_DEFAULT: f64 = 100.0;

const GRID_COPY_LIMIT: i128 = 1_000_000;

const POLYGON_EPSILON: f64 = 1e-9;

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

#[derive(Clone, Copy, PartialEq)]
enum Stagger {
    Square,
    Hex,
    Alternate,
}

#[derive(Clone, Copy)]
struct Axes {
    col: usize,
    row: usize,
}

enum Inside {
    Path(Vec<[f64; 2]>),
    Region(Vec<Vec<[f64; 2]>>),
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

    let stagger = stagger_arg(args, pos)?;
    let axes = axes_arg(args, pos)?;
    let inside = inside_arg(args, pos)?;
    let nonzero = nonzero_arg(args, inside.as_ref(), pos)?;

    let size_arg = match given(args, "size", 2) {
        None => None,
        Some(v) => Some(pair(v, "grid_copies(): `size`", pos)?),
    };
    let n_arg = match given(args, "n", 1) {
        None => None,
        Some(v) => Some(pair(v, "grid_copies(): `n`", pos)?),
    };
    let size = size_arg.or_else(|| inside.as_ref().map(Inside::size));
    let spacing = match given(args, "spacing", 0) {
        Some(v) => Some(spacing_arg(v, stagger, pos)?),
        None => size.map(|sz| match n_arg {
            Some(nn) => [sz[0] / (nn[0] - 1.0), sz[1] / (nn[1] - 1.0)],
            None => match stagger {
                Stagger::Square => sz,
                Stagger::Hex | Stagger::Alternate => [sz[0] / 2.0, sz[1] / 2.0],
            },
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
    if cols > 0 && rows > 0 && cols.checked_mul(rows).is_none_or(|c| c > GRID_COPY_LIMIT) {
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
    let positions = grid_positions(stagger, n, spacing, offset, inside.as_ref(), nonzero);
    let mut copies = Vec::with_capacity(positions.len());
    for point in positions {
        let mut by = [0.0; 3];
        by[axes.col] = point[0];
        by[axes.row] = point[1];
        copies.push(child.clone().translate(by));
    }
    Ok(shape::union_all(copies))
}

fn grid_positions(
    stagger: Stagger,
    n: [f64; 2],
    spacing: [f64; 2],
    offset: [f64; 2],
    inside: Option<&Inside>,
    nonzero: bool,
) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    match stagger {
        Stagger::Square => {
            for row in 0..n[1] as i128 {
                for col in 0..n[0] as i128 {
                    keep(
                        [
                            col as f64 * spacing[0] - offset[0],
                            row as f64 * spacing[1] - offset[1],
                        ],
                        inside,
                        nonzero,
                        &mut out,
                    );
                }
            }
        }
        Stagger::Hex | Stagger::Alternate => {
            let staggermod: i128 = if stagger == Stagger::Alternate { 1 } else { 0 };
            let cols1 = (n[0] / 2.0).ceil();
            let cols2 = n[0] - cols1;
            for row in 0..n[1] as i128 {
                let rowcols = if row.rem_euclid(2) == staggermod {
                    cols1
                } else {
                    cols2
                };
                if rowcols <= 0.0 {
                    continue;
                }
                let rowdx = if row.rem_euclid(2) != staggermod {
                    spacing[0]
                } else {
                    0.0
                };
                for col in 0..rowcols as i128 {
                    keep(
                        [
                            2.0 * col as f64 * spacing[0] + rowdx - offset[0],
                            row as f64 * spacing[1] - offset[1],
                        ],
                        inside,
                        nonzero,
                        &mut out,
                    );
                }
            }
        }
    }
    out
}

fn keep(point: [f64; 2], inside: Option<&Inside>, nonzero: bool, out: &mut Vec<[f64; 2]>) {
    let keep = match inside {
        None => true,
        Some(Inside::Path(poly)) => point_in_polygon(point, poly, nonzero) >= 0,
        Some(Inside::Region(region)) => point_in_region(point, region) >= 0,
    };
    if keep {
        out.push(point);
    }
}

fn given<'a>(args: &'a EArgs, key: &str, index: usize) -> Option<&'a Value> {
    args.get(key, index).filter(|v| !v.is_undef())
}

fn stagger_arg(args: &EArgs, pos: Pos) -> Result<Stagger, Diag> {
    match args.get("stagger", 3) {
        None | Some(Value::Bool(false)) => Ok(Stagger::Square),
        Some(Value::Bool(true)) => Ok(Stagger::Hex),
        Some(Value::Str(s)) if &**s == "alt" => Ok(Stagger::Alternate),
        Some(v) if v.as_num() == Some(0.0) => Ok(Stagger::Square),
        Some(v) if v.as_num() == Some(1.0) => Ok(Stagger::Hex),
        Some(v) => Err(Diag::eval(
            pos,
            format!(
                "grid_copies(): `stagger` must be `false`, `true` or `\"alt\"`, got {}",
                v.display()
            ),
        )),
    }
}

fn axes_arg(args: &EArgs, pos: Pos) -> Result<Axes, Diag> {
    let Some(value) = args.get("axes", 6) else {
        return Ok(Axes { col: 0, row: 1 });
    };
    let Some(text) = value.as_str() else {
        return Err(axes_error(pos, &value.display()));
    };
    let letters: Vec<char> = text.chars().collect();
    if letters.len() < 2 || letters[0] == letters[1] {
        return Err(axes_error(pos, text));
    }
    let (Some(col), Some(row)) = (axis_index(letters[0]), axis_index(letters[1])) else {
        return Err(axes_error(pos, text));
    };
    for letter in ['x', 'y', 'z'] {
        if text.find(letter).is_some_and(|i| i >= 2) {
            return Err(axes_error(pos, text));
        }
    }
    Ok(Axes { col, row })
}

fn axes_error(pos: Pos, got: &str) -> Diag {
    Diag::eval(
        pos,
        format!("grid_copies(): `axes` must name two different axes from \"xyz\", got `{got}`"),
    )
}

fn axis_index(letter: char) -> Option<usize> {
    match letter {
        'x' => Some(0),
        'y' => Some(1),
        'z' => Some(2),
        _ => None,
    }
}

fn inside_arg(args: &EArgs, pos: Pos) -> Result<Option<Inside>, Diag> {
    let Some(value) = given(args, "inside", 4) else {
        return Ok(None);
    };
    let entries = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "grid_copies(): `inside` must be a 2D polygon point list or a region of 2D \
polygons, got {}",
                value.type_name()
            ),
        )
    })?;
    if entries.iter().all(|entry| point2(entry).is_some()) {
        return Ok(Some(Inside::Path(polygon(
            "grid_copies(): `inside`",
            &entries,
            pos,
        )?)));
    }
    let mut region = Vec::with_capacity(entries.len());
    for entry in &entries {
        let points = entry.as_list().ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "grid_copies(): `inside` must be a 2D polygon point list or a region of 2D \
polygons, but one region entry is {}",
                    entry.type_name()
                ),
            )
        })?;
        region.push(polygon(
            "grid_copies(): `inside` region polygon",
            &points,
            pos,
        )?);
    }
    Ok(Some(Inside::Region(region)))
}

fn polygon(ctx: &str, points: &[Value], pos: Pos) -> Result<Vec<[f64; 2]>, Diag> {
    if points.len() <= 2 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx} must be a polygon with more than 2 points, got {}",
                points.len()
            ),
        ));
    }
    points
        .iter()
        .map(|point| {
            point2(point).ok_or_else(|| {
                Diag::eval(
                    pos,
                    format!("{ctx} must be a polygon of 2D points, and one point is not a 2-vector of numbers"),
                )
            })
        })
        .collect()
}

fn point2(value: &Value) -> Option<[f64; 2]> {
    let items = value.as_list()?;
    if items.len() != 2 {
        return None;
    }
    Some([items[0].as_num()?, items[1].as_num()?])
}

fn nonzero_arg(args: &EArgs, inside: Option<&Inside>, pos: Pos) -> Result<bool, Diag> {
    let Some(value) = given(args, "nonzero", 5) else {
        return Ok(false);
    };
    match inside {
        Some(Inside::Path(_)) => Ok(value.truthy()),
        _ => Err(Diag::eval(
            pos,
            "grid_copies(): `nonzero` only applies when `inside` is a polygon point list, \
which is what BOSL2 requires too",
        )),
    }
}

fn spacing_arg(value: &Value, stagger: Stagger, pos: Pos) -> Result<[f64; 2], Diag> {
    let ctx = "grid_copies(): `spacing`";
    if matches!(value, Value::List(_)) {
        return pair(value, ctx, pos);
    }
    let n = value.as_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: expected a number or [x, y] pair, got {}",
                value.type_name()
            ),
        )
    })?;
    if !n.is_finite() {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: expected a finite number, got {n}"),
        ));
    }
    Ok(match stagger {
        Stagger::Square => [n, n],
        Stagger::Hex | Stagger::Alternate => [n * 0.5, n * (3.0f64).sqrt() / 2.0],
    })
}

impl Inside {
    fn size(&self) -> [f64; 2] {
        let (min, max) = match self {
            Inside::Path(path) => bounds(path.iter().copied()),
            Inside::Region(region) => bounds(region.iter().flatten().copied()),
        };
        [
            2.0 * min[0].abs().max(max[0].abs()),
            2.0 * min[1].abs().max(max[1].abs()),
        ]
    }
}

fn bounds(points: impl Iterator<Item = [f64; 2]>) -> ([f64; 2], [f64; 2]) {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in points {
        for (i, v) in point.iter().enumerate() {
            min[i] = min[i].min(*v);
            max[i] = max[i].max(*v);
        }
    }
    (min, max)
}

fn segments(poly: &[[f64; 2]]) -> impl Iterator<Item = ([f64; 2], [f64; 2])> + '_ {
    (0..poly.len()).map(move |i| (poly[i], poly[(i + 1) % poly.len()]))
}

fn point_in_polygon(point: [f64; 2], poly: &[[f64; 2]], nonzero: bool) -> i32 {
    let eps = POLYGON_EPSILON;
    let (min, max) = bounds(poly.iter().copied());
    if point[0] < min[0] - eps
        || point[0] > max[0] + eps
        || point[1] < min[1] - eps
        || point[1] > max[1] + eps
    {
        return -1;
    }
    if segments(poly).any(|(a, b)| norm(sub(a, b)) > eps && point_on_segment(point, a, b)) {
        return 0;
    }
    if nonzero {
        let winding: i32 = segments(poly)
            .map(|(a, b)| (sub(a, point), sub(b, point)))
            .filter(|(p0, p1)| norm(sub(*p0, *p1)) > eps)
            .map(|(p0, p1)| {
                let c = cross(p0, sub(p1, p0));
                if p0[1] <= 0.0 {
                    i32::from(p1[1] > 0.0 && c > 0.0)
                } else {
                    -i32::from(p1[1] <= 0.0 && c < 0.0)
                }
            })
            .sum();
        return if winding != 0 { 1 } else { -1 };
    }
    let crossings = segments(poly)
        .map(|(a, b)| (sub(a, point), sub(b, point)))
        .filter(|(p0, p1)| {
            ((p1[1] > eps && p0[1] <= eps) || (p1[1] <= eps && p0[1] > eps))
                && -eps < p0[0] - p0[1] * (p1[0] - p0[0]) / (p1[1] - p0[1])
        })
        .count();
    2 * (crossings % 2) as i32 - 1
}

fn point_in_region(point: [f64; 2], region: &[Vec<[f64; 2]>]) -> i32 {
    let mut inside = 0;
    for poly in region {
        match point_in_polygon(point, poly, false) {
            0 => return 0,
            side if side > 0 => inside += 1,
            _ => {}
        }
    }
    if inside % 2 == 1 {
        1
    } else {
        -1
    }
}

fn point_on_segment(point: [f64; 2], a: [f64; 2], b: [f64; 2]) -> bool {
    let v1 = sub(b, a);
    let v0 = sub(point, a);
    let t = dot(v0, v1) / dot(v1, v1);
    cross(v0, v1).abs() <= POLYGON_EPSILON * norm(v1)
        && (-POLYGON_EPSILON..1.0 + POLYGON_EPSILON).contains(&t)
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn cross(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn norm(a: [f64; 2]) -> f64 {
    dot(a, a).sqrt()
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
