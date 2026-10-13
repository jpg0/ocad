use std::f64::consts::PI;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

const CUBOID_ARGS: &[&str] = &[
    "size",
    "center",
    "rounding",
    "chamfer",
    "edges",
    "except",
    "except_edges",
    "trimcorners",
    "teardrop",
    "clip_angle",
    "anchor",
    "spin",
    "orient",
    "p1",
    "p2",
];

const CYL_ARGS: &[&str] = &[
    "h",
    "r",
    "center",
    "l",
    "r1",
    "r2",
    "d",
    "d1",
    "d2",
    "chamfer",
    "chamfer1",
    "chamfer2",
    "chamfang",
    "chamfang1",
    "chamfang2",
    "rounding",
    "rounding1",
    "rounding2",
    "circum",
    "realign",
    "shift",
    "teardrop",
    "clip_angle",
    "from_end",
    "from_end1",
    "from_end2",
    "texture",
    "tex_size",
    "tex_reps",
    "tex_counts",
    "tex_inset",
    "tex_rot",
    "tex_scale",
    "tex_depth",
    "tex_samples",
    "tex_taper",
    "style",
    "tex_style",
    "extra",
    "extra1",
    "extra2",
    "anchor",
    "spin",
    "orient",
    "length",
    "height",
];

const TUBE_ARGS: &[&str] = &[
    "h",
    "or",
    "ir",
    "center",
    "od",
    "id",
    "wall",
    "or1",
    "or2",
    "od1",
    "od2",
    "ir1",
    "ir2",
    "id1",
    "id2",
    "realign",
    "l",
    "length",
    "height",
    "anchor",
    "spin",
    "orient",
    "orounding1",
    "irounding1",
    "orounding2",
    "irounding2",
    "rounding1",
    "rounding2",
    "rounding",
    "ochamfer1",
    "ichamfer1",
    "ochamfer2",
    "ichamfer2",
    "chamfer1",
    "chamfer2",
    "chamfer",
    "irounding",
    "ichamfer",
    "orounding",
    "ochamfer",
    "teardrop",
    "clip_angle",
    "shift",
    "ifn",
    "rounding_fn",
    "circum",
];

const WEDGE_ARGS: &[&str] = &["size", "center", "anchor", "spin", "orient"];

const PIE_ARGS: &[&str] = &[
    "h", "r", "ang", "center", "r1", "r2", "d", "d1", "d2", "l", "length", "height", "anchor",
    "spin", "orient",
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
        "cuboid" => cuboid(ev, args, children, pos, env),
        "cyl" => cyl(ev, args, children, pos, env),
        "tube" => tube(ev, args, children, pos, env),
        "wedge" => wedge(ev, args, children, pos, env),
        "pie_slice" => pie_slice(ev, args, children, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 3D shape the importer handles"),
        )),
    }
}

fn with_children(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    body: Shape,
    center_shift: [f64; 3],
) -> Result<Shape, Diag> {
    if children.is_empty() {
        return Ok(body);
    }
    match shape::union_all(ev.child_shapes(children, env)?) {
        Some(child) => Ok(body.union(child.translate(neg(center_shift)))),
        None => Ok(body),
    }
}

fn cuboid(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "cuboid", CUBOID_ARGS, pos)?;
    check_positional(args, "cuboid", 1, pos)?;
    if args.pos(0).is_some() && args.named("size").is_some() {
        return Err(Diag::eval(
            pos,
            "cuboid(): give `size` once, positionally or by name",
        ));
    }
    refuse_cuboid(args, pos)?;
    let size = match args.named("size").or_else(|| args.pos(0)) {
        None => [1.0, 1.0, 1.0],
        Some(v) => v
            .as_vec3(true)
            .map_err(|e| Diag::eval(pos, format!("cuboid(): `size` {e}")))?,
    };
    if size.iter().any(|s| !s.is_finite() || *s <= 0.0) {
        return Err(Diag::eval(
            pos,
            "cuboid(): every component of `size` must be a positive number",
        ));
    }
    let chamfer = edge_value(args, "chamfer", "cuboid", pos)?;
    let rounding = edge_value(args, "rounding", "cuboid", pos)?;
    if chamfer.is_some() && rounding.is_some() {
        return Err(Diag::eval(
            pos,
            "cuboid(): give either `rounding` or `chamfer`, not both",
        ));
    }
    let treatment = match (rounding, chamfer) {
        (Some(r), _) => Some((r, false)),
        (None, Some(c)) => Some((c, true)),
        (None, None) => None,
    };
    if let Some((r, _)) = treatment {
        if size.iter().any(|s| 2.0 * r > *s + 1e-9) {
            return Err(Diag::eval(
                pos,
                format!(
                    "cuboid(): a rounding/chamfer of {r} does not fit a cuboid of size {size:?}; \
                     every rounded edge needs {:.1} of that axis",
                    2.0 * r
                ),
            ));
        }
    }
    let mut body = Shape::Cube(size);
    if let Some((radius, chamfer)) = treatment {
        body = Shape::EdgeBlend {
            child: Box::new(body),
            radius,
            chamfer,
        };
    }
    let anchor = anchor_arg(
        args,
        pos,
        "cuboid",
        named_center(args),
        [-1.0, -1.0, -1.0],
        [0.0, 0.0, 0.0],
    )?;
    let spin = spin_arg(args, pos, "cuboid")?;
    let orient = orient_arg(args, pos, "cuboid")?;
    let center_shift = neg(mul_scalar(size, 0.5));
    let body = with_children(ev, children, env, body, center_shift)?;
    Ok(Some(place(body, size, center_shift, anchor, spin, orient)))
}

fn refuse_cuboid(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    if args.named("edges").is_some() {
        return Err(Diag::eval(
            pos,
            "cuboid(): `edges=` selects a subset of edges to round or chamfer; the importer only \
             treats all twelve edges, so it refuses a subset rather than round the wrong ones",
        ));
    }
    if args.named("except").is_some() || args.named("except_edges").is_some() {
        return Err(Diag::eval(
            pos,
            "cuboid(): `except=`/`except_edges=` exclude edges from rounding, which the importer \
             does not implement",
        ));
    }
    if args.named("trimcorners").is_some_and(|v| !v.truthy()) {
        return Err(Diag::eval(
            pos,
            "cuboid(): `trimcorners=false` leaves the corners square, which the importer does not \
             implement",
        ));
    }
    if args
        .named("teardrop")
        .is_some_and(|v| !v.is_undef() && v.truthy())
    {
        return Err(Diag::eval(
            pos,
            "cuboid(): `teardrop=` is not implemented; the importer refuses it rather than round \
             the edge the wrong way",
        ));
    }
    if args.named("clip_angle").is_some_and(|v| !v.is_undef()) {
        return Err(Diag::eval(
            pos,
            "cuboid(): `clip_angle=` is not implemented",
        ));
    }
    if args.named("p1").is_some_and(|v| !v.is_undef())
        || args.named("p2").is_some_and(|v| !v.is_undef())
    {
        return Err(Diag::eval(
            pos,
            "cuboid(): the `p1=`/`p2=` corner form is not implemented; give `size` and `anchor`",
        ));
    }
    Ok(())
}

fn cyl(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "cyl", CYL_ARGS, pos)?;
    check_positional(args, "cyl", 3, pos)?;
    refuse_cyl(args, pos)?;
    let height = length_arg(args, "cyl", pos)?;
    if !is_positive(height) {
        return Err(Diag::eval(pos, "cyl(): `h` must be a positive length"));
    }
    let r = num_arg(args, "r", 1, "cyl", pos)?;
    let d = num_arg(args, "d", 6, "cyl", pos)?;
    let bottom = get_radius(
        num_arg(args, "r1", 4, "cyl", pos)?,
        num_arg(args, "d1", 7, "cyl", pos)?,
        r,
        d,
        1.0,
    );
    let top = get_radius(
        num_arg(args, "r2", 5, "cyl", pos)?,
        num_arg(args, "d2", 8, "cyl", pos)?,
        r,
        d,
        1.0,
    );
    check_radii(pos, "cyl", bottom, top)?;
    let body = if same(bottom, top) {
        Shape::Cylinder {
            radius: bottom,
            height,
        }
    } else {
        Shape::Cone {
            radius_bottom: bottom,
            radius_top: top,
            height,
        }
    };
    let maxr = bottom.max(top);
    let anchor = anchor_arg(
        args,
        pos,
        "cyl",
        center_arg(args, 2),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 0.0],
    )?;
    let spin = spin_arg(args, pos, "cyl")?;
    let orient = orient_arg(args, pos, "cyl")?;
    let center_shift = [0.0, 0.0, -height / 2.0];
    let body = with_children(ev, children, env, body, center_shift)?;
    Ok(Some(place(
        body,
        [2.0 * maxr, 2.0 * maxr, height],
        center_shift,
        anchor,
        spin,
        orient,
    )))
}

fn refuse_cyl(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    refuse_present(
        args,
        pos,
        "cyl",
        &[
            "chamfer",
            "chamfer1",
            "chamfer2",
            "chamfang",
            "chamfang1",
            "chamfang2",
            "rounding",
            "rounding1",
            "rounding2",
        ],
        "chamfered or rounded cylinder ends need a profile the Geometry tree does not carry",
    )?;
    refuse_present(
        args,
        pos,
        "cyl",
        &["from_end", "from_end1", "from_end2", "shift", "clip_angle"],
        "the importer implements a plain upright cylinder only",
    )?;
    refuse_present(
        args,
        pos,
        "cyl",
        &[
            "texture",
            "tex_size",
            "tex_reps",
            "tex_counts",
            "tex_inset",
            "tex_rot",
            "tex_scale",
            "tex_depth",
            "tex_samples",
            "tex_taper",
            "style",
            "tex_style",
            "extra",
            "extra1",
            "extra2",
        ],
        "textures and extra profiles are not Geometry-tree constructs",
    )?;
    refuse_flag(
        args,
        pos,
        "cyl",
        &["circum", "realign", "teardrop"],
        "the importer implements the plain circumscribed, aligned, teardrop-free cylinder only",
    )?;
    Ok(())
}

fn tube(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "tube", TUBE_ARGS, pos)?;
    check_positional(args, "tube", 7, pos)?;
    refuse_tube(args, pos)?;
    let height = length_arg(args, "tube", pos)?;
    if !is_positive(height) {
        return Err(Diag::eval(pos, "tube(): `h` must be a positive length"));
    }
    let or_direct = num_arg(args, "or", 1, "tube", pos)?;
    let outer_diameter = num_arg(args, "od", 4, "tube", pos)?;
    let ir_direct = num_arg(args, "ir", 2, "tube", pos)?;
    let inner_diameter = num_arg(args, "id", 5, "tube", pos)?;
    let orr = or_direct.or_else(|| outer_diameter.map(|d| d / 2.0));
    let irr = ir_direct.or_else(|| inner_diameter.map(|d| d / 2.0));
    let wall = num_arg(args, "wall", 6, "tube", pos)?.unwrap_or(1.0);
    let (outer, inner) =
        match (orr, irr) {
            (Some(o), Some(i)) => (o, i),
            (Some(o), None) => (o, o - wall),
            (None, Some(i)) => (i + wall, i),
            (None, None) => return Err(Diag::eval(
                pos,
                "tube(): give two of an outer radius/diameter, an inner radius/diameter, or a wall",
            )),
        };
    if !is_positive(outer) || !is_positive(wall) {
        return Err(Diag::eval(pos, "tube(): the outer radius must be positive"));
    }
    if inner < 0.0 || inner >= outer {
        return Err(Diag::eval(
            pos,
            format!("tube(): the inner radius {inner} must be at least 0 and smaller than the outer radius {outer}"),
        ));
    }
    let outer_body = Shape::Cylinder {
        radius: outer,
        height,
    }
    .translate([0.0, 0.0, -height / 2.0]);
    let cutter_height = height + 2.0;
    let cutter = Shape::Cylinder {
        radius: inner,
        height: cutter_height,
    }
    .translate([0.0, 0.0, -cutter_height / 2.0]);
    let body = outer_body.difference(cutter);
    let anchor = anchor_arg(
        args,
        pos,
        "tube",
        center_arg(args, 3),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 0.0],
    )?;
    let spin = spin_arg(args, pos, "tube")?;
    let orient = orient_arg(args, pos, "tube")?;
    let body = with_children(ev, children, env, body, [0.0, 0.0, 0.0])?;
    Ok(Some(place(
        body,
        [2.0 * outer, 2.0 * outer, height],
        [0.0, 0.0, 0.0],
        anchor,
        spin,
        orient,
    )))
}

fn refuse_tube(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    refuse_present(
        args,
        pos,
        "tube",
        &["or1", "or2", "od1", "od2", "ir1", "ir2", "id1", "id2"],
        "differing top and bottom radii are not implemented yet",
    )?;
    refuse_present(
        args,
        pos,
        "tube",
        &[
            "orounding1",
            "irounding1",
            "orounding2",
            "irounding2",
            "rounding1",
            "rounding2",
            "rounding",
            "ochamfer1",
            "ichamfer1",
            "ochamfer2",
            "ichamfer2",
            "chamfer1",
            "chamfer2",
            "chamfer",
            "irounding",
            "ichamfer",
            "orounding",
            "ochamfer",
        ],
        "chamfered or rounded tube ends need a profile the Geometry tree does not carry",
    )?;
    refuse_present(
        args,
        pos,
        "tube",
        &["shift", "clip_angle", "ifn", "rounding_fn"],
        "the importer implements a plain upright tube only",
    )?;
    refuse_flag(
        args,
        pos,
        "tube",
        &["realign", "circum", "teardrop"],
        "the importer implements the plain circumscribed, aligned, teardrop-free tube only",
    )?;
    Ok(())
}

fn wedge(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "wedge", WEDGE_ARGS, pos)?;
    check_positional(args, "wedge", 2, pos)?;
    let size = match args.named("size").or_else(|| args.pos(0)) {
        None => [1.0, 1.0, 1.0],
        Some(v) => v
            .as_vec3(true)
            .map_err(|e| Diag::eval(pos, format!("wedge(): `size` {e}")))?,
    };
    if size.iter().any(|s| !s.is_finite() || *s <= 0.0) {
        return Err(Diag::eval(
            pos,
            "wedge(): every component of `size` must be a positive number",
        ));
    }
    let triangle = vec![[0.0, 0.0], [0.0, size[1]], [-size[2], 0.0]];
    let body = Shape::LinearExtrude {
        child: Box::new(Shape::Polygon(triangle)),
        height: size[0],
        center: false,
        twist: 0.0,
        scale: 1.0,
        slices: 0,
    }
    .rotate([0.0, 90.0, 0.0]);
    let anchor = anchor_arg(
        args,
        pos,
        "wedge",
        center_arg(args, 1),
        [-1.0, -1.0, -1.0],
        [-1.0, -1.0, -1.0],
    )?;
    let spin = spin_arg(args, pos, "wedge")?;
    let orient = orient_arg(args, pos, "wedge")?;
    let center_shift = neg(mul_scalar(size, 0.5));
    let body = with_children(ev, children, env, body, center_shift)?;
    Ok(Some(place(body, size, center_shift, anchor, spin, orient)))
}

fn pie_slice(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "pie_slice", PIE_ARGS, pos)?;
    check_positional(args, "pie_slice", 4, pos)?;
    let height = length_arg(args, "pie_slice", pos)?;
    if !is_positive(height) {
        return Err(Diag::eval(
            pos,
            "pie_slice(): `h` must be a positive length",
        ));
    }
    let r = num_arg(args, "r", 1, "pie_slice", pos)?;
    let d = num_arg(args, "d", 6, "pie_slice", pos)?;
    let r1 = get_radius(
        num_arg(args, "r1", 4, "pie_slice", pos)?,
        num_arg(args, "d1", 7, "pie_slice", pos)?,
        r,
        d,
        10.0,
    );
    let r2 = get_radius(
        num_arg(args, "r2", 5, "pie_slice", pos)?,
        num_arg(args, "d2", 8, "pie_slice", pos)?,
        r,
        d,
        10.0,
    );
    if !is_positive(r1) || r2 < 0.0 {
        return Err(Diag::eval(
            pos,
            "pie_slice(): `r1` must be positive and `r2` must not be negative",
        ));
    }
    let ang = match args.named("ang").or_else(|| args.pos(2)) {
        None => 30.0,
        Some(v) if v.is_undef() => 30.0,
        Some(v) => v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, "pie_slice(): `ang` must be a number of degrees"))?,
    };
    if !is_positive(ang) || ang >= 360.0 {
        return Err(Diag::eval(
            pos,
            "pie_slice(): `ang` must be more than 0 and less than 360 degrees; a full turn is `cyl()`",
        ));
    }
    let maxr = r1.max(r2);
    let sides = arc_sides(env, args, maxr, ang);
    let step = ang / sides as f64;
    let mut points = Vec::with_capacity(sides + 2);
    for i in 0..=sides {
        let theta = (i as f64 * step).to_radians();
        points.push([r1 * theta.cos(), r1 * theta.sin()]);
    }
    points.push([0.0, 0.0]);
    let body = Shape::LinearExtrude {
        child: Box::new(Shape::Polygon(points)),
        height,
        center: false,
        twist: 0.0,
        scale: r2 / r1,
        slices: 0,
    };
    let anchor = anchor_arg(
        args,
        pos,
        "pie_slice",
        center_arg(args, 3),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
    )?;
    let spin = spin_arg(args, pos, "pie_slice")?;
    let orient = orient_arg(args, pos, "pie_slice")?;
    let center_shift = [0.0, 0.0, -height / 2.0];
    let body = with_children(ev, children, env, body, center_shift)?;
    Ok(Some(place(
        body,
        [2.0 * maxr, 2.0 * maxr, height],
        center_shift,
        anchor,
        spin,
        orient,
    )))
}

fn arc_sides(env: &Env, args: &EArgs, radius: f64, ang: f64) -> usize {
    let fn_value = args
        .named("$fn")
        .and_then(Value::as_num)
        .or_else(|| env.get("$fn").and_then(|v| v.as_num()))
        .unwrap_or(0.0);
    let fragments = if fn_value > 0.0 {
        if fn_value > 3.0 {
            fn_value
        } else {
            3.0
        }
    } else {
        let fa = env
            .get("$fa")
            .and_then(|v| v.as_num())
            .filter(|v| *v > 0.0)
            .unwrap_or(12.0);
        let fs = env
            .get("$fs")
            .and_then(|v| v.as_num())
            .filter(|v| *v > 0.0)
            .unwrap_or(2.0);
        (360.0 / fa)
            .min(radius.abs() * 2.0 * PI / fs)
            .max(5.0)
            .ceil()
    };
    (fragments * ang / 360.0).ceil().max(1.0) as usize
}

fn place(
    body: Shape,
    extent: [f64; 3],
    center_shift: [f64; 3],
    anchor: [f64; 3],
    spin: f64,
    orient: [f64; 3],
) -> Shape {
    let offset = shape::sub(center_shift, mul(anchor, mul_scalar(extent, 0.5)));
    let placed = body.translate(offset).rotate([0.0, 0.0, spin]);
    orient_shape(placed, orient)
}

fn orient_shape(s: Shape, orient: [f64; 3]) -> Shape {
    let n = shape::norm(orient);
    if same(n, 0.0) {
        return s;
    }
    let target = mul_scalar(orient, 1.0 / n);
    let up = [0.0, 0.0, 1.0];
    if same3(target, up) {
        return s;
    }
    let axis = cross(up, target);
    if shape::norm(axis) < 1e-9 {
        return s.rotate(shape::vcad_euler_from_matrix(
            shape::matrix_from_axis_angle([0.0, 1.0, 0.0], 180.0),
        ));
    }
    let angle = dot(up, target).clamp(-1.0, 1.0).acos().to_degrees();
    s.rotate(shape::vcad_euler_from_matrix(
        shape::matrix_from_axis_angle(axis, angle),
    ))
}

fn anchor_arg(
    args: &EArgs,
    pos: Pos,
    name: &str,
    center: Option<bool>,
    uncentered: [f64; 3],
    dflt: [f64; 3],
) -> Result<[f64; 3], Diag> {
    let from_anchor = match args.named("anchor") {
        None => None,
        Some(v) if v.is_undef() => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{name}(): `anchor` is `undef`; the importer cannot tell which anchor it names, \
                     so it refuses to place the shape somewhere else"
                ),
            ));
        }
        Some(v) => Some(anchor_components(v, pos, name)?),
    };
    Ok(match center {
        Some(true) => [0.0, 0.0, 0.0],
        Some(false) => uncentered,
        None => from_anchor.unwrap_or(dflt),
    })
}

fn anchor_components(v: &Value, pos: Pos, name: &str) -> Result<[f64; 3], Diag> {
    let items = v.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!("{name}(): `anchor` must be a 3-vector of -1, 0 or 1"),
        )
    })?;
    if items.len() != 3 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): `anchor` must have 3 components"),
        ));
    }
    let mut out = [0.0; 3];
    for (i, item) in items.iter().enumerate() {
        let n = item.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("{name}(): anchor component {} is not a number", i + 1),
            )
        })?;
        if !(-1.0..=1.0).contains(&n) || (n - n.round()).abs() > 1e-12 {
            return Err(Diag::eval(
                pos,
                format!(
                    "{name}(): anchor component {} is {n}; the importer only knows the -1, 0 and 1 \
                     (BOTTOM/BACK/LEFT, CENTER, TOP/FRONT/RIGHT) anchors",
                    i + 1
                ),
            ));
        }
        out[i] = n;
    }
    Ok(out)
}

fn spin_arg(args: &EArgs, pos: Pos, name: &str) -> Result<f64, Diag> {
    match args.named("spin") {
        None => Ok(0.0),
        Some(v) if v.is_undef() => Err(Diag::eval(
            pos,
            format!("{name}(): `spin` is `undef`; the importer cannot tell which angle it names"),
        )),
        Some(v) => {
            let n = v.as_num().ok_or_else(|| {
                Diag::eval(pos, format!("{name}(): `spin` must be a number of degrees"))
            })?;
            if n.is_finite() {
                Ok(n)
            } else {
                Err(Diag::eval(
                    pos,
                    format!("{name}(): `spin` must be a finite number of degrees"),
                ))
            }
        }
    }
}

fn orient_arg(args: &EArgs, pos: Pos, name: &str) -> Result<[f64; 3], Diag> {
    match args.named("orient") {
        None => Ok([0.0, 0.0, 1.0]),
        Some(v) if v.is_undef() => Err(Diag::eval(
            pos,
            format!(
                "{name}(): `orient` is `undef`; the importer cannot tell which direction it names"
            ),
        )),
        Some(v) => {
            let o = v
                .as_vec3(false)
                .map_err(|e| Diag::eval(pos, format!("{name}(): `orient` {e}")))?;
            if same(shape::norm(o), 0.0) {
                return Err(Diag::eval(
                    pos,
                    format!("{name}(): `orient` must be a non-zero direction"),
                ));
            }
            Ok(o)
        }
    }
}

fn center_arg(args: &EArgs, index: usize) -> Option<bool> {
    match args.named("center") {
        Some(v) if !v.is_undef() => Some(v.truthy()),
        Some(_) => None,
        None => args.pos(index).filter(|v| !v.is_undef()).map(Value::truthy),
    }
}

fn named_center(args: &EArgs) -> Option<bool> {
    match args.named("center") {
        Some(v) if !v.is_undef() => Some(v.truthy()),
        _ => None,
    }
}

fn check_positional(args: &EArgs, name: &str, max: usize, pos: Pos) -> Result<(), Diag> {
    if args.positional.len() > max {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): got {} positional arguments; the importer reads at most {max} and \
                 refuses the rest rather than ignore them",
                args.positional.len()
            ),
        ));
    }
    Ok(())
}

fn length_arg(args: &EArgs, name: &str, pos: Pos) -> Result<f64, Diag> {
    let mut found: Option<f64> = None;
    for key in ["l", "h", "length", "height"] {
        let Some(v) = args.named(key) else { continue };
        if v.is_undef() {
            continue;
        }
        let n = v
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `{key}` must be a number")))?;
        if found.is_some() {
            return Err(Diag::eval(
                pos,
                format!("{name}(): give only one of `l`, `h`, `length`, `height`"),
            ));
        }
        found = Some(n);
    }
    match found {
        Some(n) => Ok(n),
        None => Ok(num_arg(args, "h", 0, name, pos)?.unwrap_or(1.0)),
    }
}

fn get_radius(
    primary: Option<f64>,
    diameter: Option<f64>,
    r: Option<f64>,
    d: Option<f64>,
    dflt: f64,
) -> f64 {
    primary
        .or_else(|| diameter.map(|x| x / 2.0))
        .or(r)
        .or_else(|| d.map(|x| x / 2.0))
        .unwrap_or(dflt)
}

fn num_arg(
    args: &EArgs,
    key: &str,
    index: usize,
    name: &str,
    pos: Pos,
) -> Result<Option<f64>, Diag> {
    match args.get(key, index) {
        None => Ok(None),
        Some(v) if v.is_undef() => Ok(None),
        Some(v) => v
            .as_num()
            .map(Some)
            .ok_or_else(|| Diag::eval(pos, format!("{name}(): `{key}` must be a number"))),
    }
}

fn edge_value(args: &EArgs, key: &str, name: &str, pos: Pos) -> Result<Option<f64>, Diag> {
    match args.named(key) {
        None => Ok(None),
        Some(v) if v.is_undef() => Ok(None),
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
            if n < 0.0 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "{name}(): a negative `{key}` makes an external fillet, which the importer \
                         does not implement"
                    ),
                ));
            }
            if n < 1e-9 {
                Ok(None)
            } else {
                Ok(Some(n))
            }
        }
    }
}

fn check_radii(pos: Pos, name: &str, bottom: f64, top: f64) -> Result<(), Diag> {
    if bottom < 0.0 || top < 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): radii must not be negative"),
        ));
    }
    if bottom <= 0.0 && top <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{name}(): needs a positive radius"),
        ));
    }
    Ok(())
}

fn refuse_present(
    args: &EArgs,
    pos: Pos,
    name: &str,
    keys: &[&str],
    why: &str,
) -> Result<(), Diag> {
    for key in keys {
        if args.named(key).is_some_and(|v| !v.is_undef()) {
            return Err(Diag::eval(
                pos,
                format!("{name}(): `{key}=` is not supported by the importer: {why}"),
            ));
        }
    }
    Ok(())
}

fn refuse_flag(args: &EArgs, pos: Pos, name: &str, keys: &[&str], why: &str) -> Result<(), Diag> {
    for key in keys {
        if args.named(key).is_some_and(Value::truthy) {
            return Err(Diag::eval(
                pos,
                format!("{name}(): `{key}=true` is not supported by the importer: {why}"),
            ));
        }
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

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

fn is_positive(x: f64) -> bool {
    x > 0.0 && x.is_finite()
}

fn same3(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|i| same(a[i], b[i]))
}

fn mul_scalar(v: [f64; 3], k: f64) -> [f64; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn mul(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

fn neg(v: [f64; 3]) -> [f64; 3] {
    [-v[0], -v[1], -v[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
