use std::cell::Cell;

use kernel_host::geometry::EdgeSet;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

use super::{attachments, shapes3d, tags};

const MASK_TAG: &str = "remove";

#[derive(Clone, Copy)]
struct EdgeContext {
    length: f64,
    angle: f64,
}

thread_local! {
    static EDGE: Cell<Option<EdgeContext>> = const { Cell::new(None) };
}

fn within_edge<T>(context: EdgeContext, body: impl FnOnce() -> T) -> T {
    let previous = EDGE.with(|cell| cell.replace(Some(context)));
    let out = body();
    EDGE.with(|cell| cell.set(previous));
    out
}

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    match name {
        "edge_mask" => edge_mask(ev, args, children, pos, env),
        "rounding_edge_mask" => rounding_edge_mask(args, children, pos),
        "chamfer_edge_mask" => chamfer_edge_mask(args, children, pos),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 rounding mask the importer handles"),
        )),
    }
}

fn edge_vector(axis: usize, index: usize) -> [f64; 3] {
    let (first, second) = match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut vector = [0.0; 3];
    vector[first] = if index & 1 == 1 { 1.0 } else { -1.0 };
    vector[second] = if index & 2 == 2 { 1.0 } else { -1.0 };
    vector
}

fn edge_rotation(vector: [f64; 3]) -> [f64; 3] {
    let theta = vector[1].atan2(vector[0]).to_degrees();
    if vector[2] < 0.0 {
        [90.0, 0.0, 180.0 + theta]
    } else if vector[2] == 0.0 && vector[0].signum() == vector[1].signum() {
        [0.0, 0.0, 135.0 + theta]
    } else if vector[2] == 0.0 {
        [0.0, 180.0, 45.0 + theta]
    } else {
        [-90.0, 0.0, 180.0 + theta]
    }
}

fn edge_mask(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    if children.is_empty() {
        return Err(Diag::eval(
            pos,
            "edge_mask() needs a mask to place; it was given none",
        ));
    }
    for key in args.named.keys() {
        if !matches!(key.as_str(), "edges" | "except") && !key.starts_with('$') {
            return Err(Diag::eval(
                pos,
                format!("edge_mask(): `{key}` is not an argument of BOSL2's edge_mask()"),
            ));
        }
    }
    if args.positional.len() > 2 {
        return Err(Diag::eval(
            pos,
            "edge_mask(): takes at most `edges` and `except` positionally",
        ));
    }
    let size = attachments::parent_prismoid(pos, "edge_mask")?;
    let edges: EdgeSet = shapes3d::edge_mask_selection(
        args.named("edges").or_else(|| args.pos(0)),
        args.named("except").or_else(|| args.pos(1)),
        pos,
    )?;
    let mut placed: Vec<Shape> = Vec::new();
    for index in 0..4 {
        for axis in 0..3 {
            if !edges.get(axis, index) {
                continue;
            }
            let vector = edge_vector(axis, index);
            let anchor = [
                size[0] / 2.0 * vector[0],
                size[1] / 2.0 * vector[1],
                size[2] / 2.0 * vector[2],
            ];
            let context = EdgeContext {
                length: size[axis],
                angle: 90.0,
            };
            let masks = within_edge(context, || {
                masks_in_default_tag(|| ev.child_shapes(children, env))
            })?;
            if let Some(mask) = shape::union_all(masks) {
                placed.push(
                    mask.rotate(shape::oscad_euler_to_vcad(edge_rotation(vector)))
                        .translate(anchor),
                );
            }
        }
    }
    Ok(shape::union_all(placed))
}

fn masks_in_default_tag<T>(body: impl FnOnce() -> T) -> T {
    if tags::current_tag().is_empty() {
        tags::tagged(MASK_TAG, body)
    } else {
        body()
    }
}

fn number(args: &EArgs, key: &str, pos: Pos, name: &str) -> Result<Option<f64>, Diag> {
    match args.named(key) {
        None => Ok(None),
        Some(value) if value.is_undef() => Ok(None),
        Some(value) => match value.as_num() {
            Some(n) if n.is_finite() => Ok(Some(n)),
            _ => Err(Diag::eval(
                pos,
                format!("{name}(): `{key}` must be a finite number"),
            )),
        },
    }
}

fn first_number(args: &EArgs, keys: &[&str], pos: Pos, name: &str) -> Result<Option<f64>, Diag> {
    let mut found = None;
    for key in keys {
        if let Some(n) = number(args, key, pos, name)? {
            if found.is_some() {
                return Err(Diag::eval(
                    pos,
                    format!("{name}(): give only one of {}", keys.join(", ")),
                ));
            }
            found = Some(n);
        }
    }
    Ok(found)
}

fn mask_length(args: &EArgs, pos: Pos, name: &str) -> Result<f64, Diag> {
    let given = first_number(args, &["l", "length", "h", "height"], pos, name)?
        .or_else(|| args.pos(0).and_then(Value::as_num));
    let length = match given {
        Some(length) => length,
        None => EDGE.with(Cell::get).map(|e| e.length).ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "{name}() needs a length: give `l=`, or place it under `edge_mask()`, which \
                     supplies the edge's length"
                ),
            )
        })?,
    };
    if length <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): the length must be positive"),
        ));
    }
    Ok(length)
}

fn require_default_frame(args: &EArgs, pos: Pos, name: &str) -> Result<(), Diag> {
    for key in ["anchor", "spin", "orient"] {
        let Some(value) = args.named(key) else {
            continue;
        };
        let default = match key {
            "anchor" => value.as_vec3(false).is_ok_and(|v| v == [0.0, 0.0, 0.0]),
            "spin" => value.as_num() == Some(0.0),
            _ => value.as_vec3(false).is_ok_and(|v| v == [0.0, 0.0, 1.0]),
        };
        if !default && !value.is_undef() {
            return Err(Diag::eval(
                pos,
                format!(
                    "{name}(): `{key}=` moves the mask off the edge `edge_mask()` places it on; the \
                     importer refuses it rather than place the mask somewhere else"
                ),
            ));
        }
    }
    Ok(())
}

fn finish(
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    name: &str,
    mask: Shape,
) -> Result<Option<Shape>, Diag> {
    require_default_frame(args, pos, name)?;
    if !children.is_empty() {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): attaching children to a mask is not implemented; the importer refuses \
                 it rather than drop them"
            ),
        ));
    }
    Ok(masks_in_default_tag(|| tags::is_shown().then_some(mask)))
}

fn chamfer_edge_mask(args: &EArgs, children: &[Stmt], pos: Pos) -> Result<Option<Shape>, Diag> {
    let name = "chamfer_edge_mask";
    check_args(
        args,
        &[
            "l", "chamfer", "excess", "h", "length", "height", "anchor", "spin", "orient",
        ],
        pos,
        name,
    )?;
    let length = mask_length(args, pos, name)?;
    let chamfer = number(args, "chamfer", pos, name)?
        .or_else(|| args.pos(1).and_then(Value::as_num))
        .unwrap_or(1.0);
    let excess = number(args, "excess", pos, name)?
        .or_else(|| args.pos(2).and_then(Value::as_num))
        .unwrap_or(0.1);
    if chamfer <= 0.0 {
        return Err(Diag::eval(
            pos,
            "chamfer_edge_mask(): `chamfer` must be positive",
        ));
    }
    let diamond = Shape::Polygon(vec![
        [chamfer, 0.0],
        [0.0, chamfer],
        [-chamfer, 0.0],
        [0.0, -chamfer],
    ]);
    finish(
        args,
        children,
        pos,
        name,
        extrude_centred(diamond, length + excess),
    )
}

fn extrude_centred(profile: Shape, height: f64) -> Shape {
    Shape::LinearExtrude {
        child: Box::new(profile),
        height,
        center: true,
        twist: 0.0,
        scale: [1.0, 1.0],
        slices: 0,
    }
}

fn check_args(args: &EArgs, allowed: &[&str], pos: Pos, name: &str) -> Result<(), Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): `{key}` is not an argument the importer reads for BOSL2's {name}(); it \
                 refuses it rather than ignore it"
            ),
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum EndProfile {
    Square,
    Rounding(f64),
    Chamfer(f64),
}

fn end_profile(args: &EArgs, end: &str, pos: Pos) -> Result<EndProfile, Diag> {
    let name = "rounding_edge_mask";
    let rounding = match number(args, &format!("rounding{end}"), pos, name)? {
        Some(value) => Some(value),
        None => number(args, "rounding", pos, name)?,
    };
    let chamfer = match number(args, &format!("chamfer{end}"), pos, name)? {
        Some(value) => Some(value),
        None => number(args, "chamfer", pos, name)?,
    };
    match (
        rounding.filter(|r| *r != 0.0),
        chamfer.filter(|c| *c != 0.0),
    ) {
        (Some(_), Some(_)) => Err(Diag::eval(
            pos,
            "rounding_edge_mask(): cannot give both rounding and chamfer for one end",
        )),
        (Some(r), None) if r > 0.0 => Ok(EndProfile::Rounding(r)),
        (None, Some(c)) if c > 0.0 => Ok(EndProfile::Chamfer(c)),
        (None, None) => Ok(EndProfile::Square),
        _ => Err(Diag::eval(
            pos,
            "rounding_edge_mask(): roundings and chamfers must be nonnegative",
        )),
    }
}

fn rounding_edge_mask(args: &EArgs, children: &[Stmt], pos: Pos) -> Result<Option<Shape>, Diag> {
    let name = "rounding_edge_mask";
    check_args(
        args,
        &[
            "l",
            "r",
            "ang",
            "r1",
            "r2",
            "excess",
            "d1",
            "d2",
            "d",
            "length",
            "h",
            "height",
            "anchor",
            "spin",
            "orient",
            "rounding",
            "rounding1",
            "rounding2",
            "chamfer",
            "chamfer1",
            "chamfer2",
        ],
        pos,
        name,
    )?;
    let length = mask_length(args, pos, name)?;
    let angle = number(args, "ang", pos, name)?
        .or_else(|| EDGE.with(Cell::get).map(|e| e.angle))
        .unwrap_or(90.0);
    if (angle - 90.0).abs() > 1e-9 {
        return Err(Diag::eval(
            pos,
            format!(
                "rounding_edge_mask(): an edge angle of {angle} degrees is not implemented; the \
                 importer masks only square (90 degree) edges rather than round the wrong profile"
            ),
        ));
    }
    let radius = |base: &str, diameter: &str| -> Result<Option<f64>, Diag> {
        Ok(number(args, base, pos, name)?.or(number(args, diameter, pos, name)?.map(|d| d / 2.0)))
    };
    let shared = radius("r", "d")?;
    let r1 = radius("r1", "d1")?.or(shared);
    let r2 = radius("r2", "d2")?.or(shared);
    let (Some(r1), Some(r2)) = (r1, r2) else {
        return Err(Diag::eval(
            pos,
            "rounding_edge_mask(): needs a radius: give `r=`, `d=` or both `r1=`/`r2=`",
        ));
    };
    if (r1 - r2).abs() > 1e-9 {
        return Err(Diag::eval(
            pos,
            format!(
                "rounding_edge_mask(): a tapered mask (r1={r1}, r2={r2}) is not implemented; the \
                 importer builds only the straight mask rather than approximate the taper"
            ),
        ));
    }
    if r1 <= 0.0 {
        return Err(Diag::eval(
            pos,
            "rounding_edge_mask(): the radius must be positive",
        ));
    }
    let excess = number(args, "excess", pos, name)?.unwrap_or(0.01);
    let bottom = end_profile(args, "1", pos)?;
    let top = end_profile(args, "2", pos)?;
    let extra = |end: EndProfile| match end {
        EndProfile::Square => 0.0,
        _ => excess,
    };
    let mask = rounding_mask(r1, length, excess, bottom, top, extra(bottom), extra(top));
    finish(args, children, pos, name, mask)
}

fn rounding_mask(
    radius: f64,
    length: f64,
    excess: f64,
    bottom: EndProfile,
    top: EndProfile,
    bottom_extra: f64,
    top_extra: f64,
) -> Shape {
    let corner = Shape::Square {
        size: [radius + excess, radius + excess],
        center: false,
    }
    .translate([-excess, -excess, 0.0]);
    let disc = Shape::Circle {
        radius,
        segments: 0,
    }
    .translate([radius, radius, 0.0]);
    let section = corner.difference(disc);
    let span = length + bottom_extra + top_extra;
    let body =
        extrude_centred(section, span).translate([0.0, 0.0, (top_extra - bottom_extra) / 2.0]);
    let mut parts = vec![body];
    if let Some(flare) = end_flare(radius, length / 2.0, top, excess) {
        parts.push(flare);
    }
    if let Some(flare) = end_flare(radius, length / 2.0, bottom, excess) {
        parts.push(flare.mirror([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]));
    }
    shape::union_all(parts).expect("a mask has a body")
}

fn end_flare(radius: f64, half: f64, end: EndProfile, excess: f64) -> Option<Shape> {
    let (size, profile) = match end {
        EndProfile::Square => return None,
        EndProfile::Rounding(r) => {
            let block = Shape::Square {
                size: [r, r + excess],
                center: false,
            }
            .translate([radius - r, half - r, 0.0]);
            let quarter = Shape::Circle {
                radius: r,
                segments: 0,
            }
            .translate([radius - r, half - r, 0.0]);
            (r, block.difference(quarter))
        }
        EndProfile::Chamfer(c) => {
            let wedge = Shape::Polygon(vec![
                [radius, half - c],
                [radius, half + excess],
                [radius - c, half + excess],
                [radius - c, half],
            ]);
            (c, wedge)
        }
    };
    if size <= 0.0 {
        return None;
    }
    let revolved = Shape::RotateExtrude {
        child: Box::new(profile),
        angle: 90.0,
        segments: 0,
    };
    Some(
        revolved
            .rotate([0.0, 0.0, 180.0])
            .translate([radius, radius, 0.0]),
    )
}
