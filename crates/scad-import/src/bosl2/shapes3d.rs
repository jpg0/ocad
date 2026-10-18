use std::collections::HashMap;
use std::f64::consts::PI;
use std::rc::Rc;

use kernel_host::geometry::{EdgeKind, EdgeSet, EdgeTreatment};

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

use super::attachments;
use super::tags;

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

const TEXT3D_ARGS: &[&str] = &[
    "text",
    "h",
    "size",
    "font",
    "spacing",
    "direction",
    "language",
    "script",
    "height",
    "thickness",
    "atype",
    "center",
    "anchor",
    "spin",
    "orient",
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
        "text3d" => text3d(ev, args, children, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 3D shape the importer handles"),
        )),
    }
}

pub(crate) fn with_children(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    body: Shape,
    center_shift: [f64; 3],
    geom: attachments::Geom,
) -> Result<Option<Shape>, Diag> {
    let body = tags::is_shown().then_some(body);
    if children.is_empty() {
        return Ok(body);
    }
    let shapes = attachments::publishing(geom, || ev.child_shapes(children, env))?;
    let attached = shape::union_all(shapes).map(|child| child.translate(neg(center_shift)));
    Ok(match (body, attached) {
        (Some(body), Some(attached)) => Some(body.union(attached)),
        (body, attached) => body.or(attached),
    })
}

pub(crate) struct Anchored {
    pub(crate) body: Shape,
    pub(crate) center_shift: [f64; 3],
    pub(crate) geom: attachments::Geom,
    pub(crate) anchor: [f64; 3],
}

pub(crate) fn place_anchored(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    env: &Env,
    pos: Pos,
    name: &str,
    anchored: Anchored,
) -> Result<Option<Shape>, Diag> {
    let Anchored {
        body,
        center_shift,
        geom,
        anchor,
    } = anchored;
    let spin = spin_arg(args, pos, name)?;
    let orient = orient_arg(args, pos, name)?;
    let anchor_pos = attachments::anchor_position(&geom, anchor).map_err(|e| Diag::eval(pos, e))?;
    let Some(body) = with_children(ev, children, env, body, center_shift, geom)? else {
        return Ok(None);
    };
    Ok(Some(place(body, center_shift, anchor_pos, spin, orient)))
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
        (Some(radius), _) => Some((radius, EdgeKind::Fillet)),
        (None, Some(size)) => Some((size, EdgeKind::Chamfer)),
        (None, None) => None,
    };
    let edges = edge_selection(args, pos)?;
    let mut body = Shape::Cube(size);
    if let Some((radius, kind)) = treatment {
        let trimcorners = match args.named("trimcorners") {
            Some(v) if !v.is_undef() => v.truthy(),
            _ => true,
        };
        if !trimcorners {
            return Err(Diag::eval(
                pos,
                "cuboid(): `trimcorners=false` leaves a square corner where two rounded edges \
                 meet, which the importer does not implement; it refuses rather than build the \
                 trimmed solid and round a corner the model left square",
            ));
        }
        let needed = needed_extent(edges, radius);
        for axis in 0..3 {
            if needed[axis] > size[axis] + 1e-9 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "cuboid(): a rounding/chamfer of {radius} does not fit a cuboid of size \
                         {size:?}: the {} axis needs {:.1} of its {:.1}",
                        ["X", "Y", "Z"][axis],
                        needed[axis],
                        size[axis]
                    ),
                ));
            }
        }
        if !edges.is_none() {
            body = Shape::EdgeBlend {
                child: Box::new(body),
                treatments: vec![EdgeTreatment {
                    edges,
                    kind,
                    size: radius,
                }],
                trimcorners: true,
            };
        }
    }
    let anchor = anchor_arg(
        args,
        pos,
        "cuboid",
        named_center(args),
        [-1.0, -1.0, -1.0],
        [0.0, 0.0, 0.0],
        attachments::AnchorKind::Prismoid,
    )?;
    let spin = spin_arg(args, pos, "cuboid")?;
    let orient = orient_arg(args, pos, "cuboid")?;
    let center_shift = neg(mul_scalar(size, 0.5));
    let body = with_children(
        ev,
        children,
        env,
        body,
        center_shift,
        attachments::prismoid(size),
    )?;
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(Some(place(
        body,
        center_shift,
        mul(anchor, mul_scalar(size, 0.5)),
        spin,
        orient,
    )))
}

fn refuse_cuboid(args: &EArgs, pos: Pos) -> Result<(), Diag> {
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

fn edge_selection(args: &EArgs, pos: Pos) -> Result<EdgeSet, Diag> {
    let included = match args.named("edges") {
        Some(value) => edge_set("cuboid", value, "edges", pos)?,
        None => EdgeSet::ALL,
    };
    let excluded = match (args.named("except_edges"), args.named("except")) {
        (Some(value), _) => edge_set("cuboid", value, "except_edges", pos)?,
        (None, Some(value)) => edge_set("cuboid", value, "except", pos)?,
        (None, None) => EdgeSet::NONE,
    };
    Ok(included.difference(excluded))
}

pub(crate) fn edge_mask_selection(
    included: Option<&Value>,
    excluded: Option<&Value>,
    pos: Pos,
) -> Result<EdgeSet, Diag> {
    let included = match included {
        Some(value) => edge_set("edge_mask", value, "edges", pos)?,
        None => EdgeSet::ALL,
    };
    let excluded = match excluded {
        Some(value) => edge_set("edge_mask", value, "except", pos)?,
        None => EdgeSet::NONE,
    };
    Ok(included.difference(excluded))
}

fn edge_set(who: &str, value: &Value, key: &str, pos: Pos) -> Result<EdgeSet, Diag> {
    if value.is_undef() {
        return Err(Diag::eval(
            pos,
            format!(
                "{who}(): `{key}=` is `undef`; the importer cannot tell which edges it names (a \
                 variable may be misspelled or not defined), so it refuses rather than round the \
                 wrong ones"
            ),
        ));
    }
    if let Some(text) = value.as_str() {
        return named_edge_set(text).ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "{who}(): `{key}=\"{text}\"` is not one of BOSL2's edge sets: \"X\", \"Y\", \
                     \"Z\", \"ALL\" or \"NONE\""
                ),
            )
        });
    }
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{who}(): `{key}=` must name BOSL2 edges: a direction vector such as TOP+RIGHT, a \
                 list of them, one of \"X\", \"Y\", \"Z\", \"ALL\" or \"NONE\", or a 3x4 edge array"
            ),
        )
    })?;
    if items.is_empty() {
        return Ok(EdgeSet::NONE);
    }
    if items.iter().all(|item| item.as_num().is_some()) {
        if items.len() != 3 {
            return Err(Diag::eval(
                pos,
                format!(
                    "{who}(): `{key}=` is a {}-number vector; a BOSL2 edge direction has three \
                     components",
                    items.len()
                ),
            ));
        }
        return direction_edge_set(who, &items, key, pos);
    }
    if is_edge_array(&items) {
        return Ok(edge_array(&items));
    }
    let mut set = EdgeSet::NONE;
    for item in &items {
        set = set.union(edge_set(who, item, key, pos)?);
    }
    Ok(set)
}

fn named_edge_set(text: &str) -> Option<EdgeSet> {
    let along = |axis: usize| (0..4).fold(EdgeSet::NONE, |set, index| set.with(axis, index));
    match text {
        "X" => Some(along(0)),
        "Y" => Some(along(1)),
        "Z" => Some(along(2)),
        "ALL" => Some(EdgeSet::ALL),
        "NONE" => Some(EdgeSet::NONE),
        _ => None,
    }
}

fn is_edge_array(items: &[Value]) -> bool {
    items.len() == 3
        && items.iter().all(|row| {
            row.as_list().is_some_and(|entries| {
                entries.len() == 4 && entries.iter().all(|entry| entry.as_num().is_some())
            })
        })
}

fn edge_array(rows: &[Value]) -> EdgeSet {
    let mut set = EdgeSet::NONE;
    for (axis, row) in rows.iter().enumerate() {
        for (index, entry) in row
            .as_list()
            .expect("an edge array row is a list")
            .iter()
            .enumerate()
        {
            if entry.as_num().expect("an edge array entry is a number") > 0.0 {
                set = set.with(axis, index);
            }
        }
    }
    set
}

fn direction_edge_set(who: &str, items: &[Value], key: &str, pos: Pos) -> Result<EdgeSet, Diag> {
    let mut direction = [0i8; 3];
    for (axis, item) in items.iter().enumerate() {
        let component = item.as_num().expect("every component is a number");
        if !component.is_finite()
            || (component.round() - component).abs() > 1e-9
            || component.abs() > 1.0
        {
            return Err(Diag::eval(
                pos,
                format!(
                    "{who}(): `{key}=` direction component {} is {component}; BOSL2 edge \
                     directions are sums of the -1, 0 and 1 direction vectors",
                    axis + 1
                ),
            ));
        }
        direction[axis] = component.round() as i8;
    }
    Ok(direction_edge_set_of(direction))
}

fn direction_edge_set_of(direction: [i8; 3]) -> EdgeSet {
    let nonzero = direction
        .iter()
        .filter(|component| **component != 0)
        .count();
    let mut set = EdgeSet::NONE;
    for axis in 0..3 {
        let (first, second) = perpendicular_axes(axis);
        for (a, b) in [(-1i8, -1i8), (-1, 1), (1, -1), (1, 1)] {
            let mut candidate = [0i8; 3];
            candidate[first] = a;
            candidate[second] = b;
            let matches = (0..3)
                .filter(|i| direction[*i] != 0 && direction[*i] == candidate[*i])
                .count();
            let selected = match nonzero {
                1 => matches == 1,
                2 => direction == candidate,
                3 => matches == 2,
                _ => false,
            };
            if selected {
                set = set.with(axis, (a > 0) as usize + 2 * (b > 0) as usize);
            }
        }
    }
    set
}

fn perpendicular_axes(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

fn needed_extent(edges: EdgeSet, radius: f64) -> [f64; 3] {
    let [x, y, z] = edges.rows();
    let pair = |a: bool, b: bool| (a as usize) + (b as usize);
    let along_x = [
        pair(y[0], y[1]),
        pair(y[2], y[3]),
        pair(z[0], z[1]),
        pair(z[2], z[3]),
        pair(y[0], z[1]),
        pair(y[0], z[3]),
        pair(y[1], z[0]),
        pair(y[1], z[2]),
        pair(y[2], z[1]),
        pair(y[2], z[3]),
        pair(y[3], z[0]),
        pair(y[3], z[2]),
    ];
    let along_y = [
        pair(x[0], x[1]),
        pair(x[2], x[3]),
        pair(z[0], z[2]),
        pair(z[1], z[3]),
        pair(x[0], z[2]),
        pair(x[0], z[3]),
        pair(x[1], z[0]),
        pair(x[1], z[1]),
        pair(x[2], z[2]),
        pair(x[2], z[3]),
        pair(x[3], z[0]),
        pair(x[3], z[1]),
    ];
    let along_z = [
        pair(x[0], x[2]),
        pair(x[1], x[3]),
        pair(y[0], y[2]),
        pair(y[1], y[3]),
        pair(x[0], y[2]),
        pair(x[0], y[3]),
        pair(x[1], y[2]),
        pair(x[1], y[3]),
        pair(x[2], y[0]),
        pair(x[2], y[1]),
        pair(x[3], y[0]),
        pair(x[3], y[1]),
    ];
    [along_x, along_y, along_z]
        .map(|terms| terms.iter().copied().max().unwrap_or(0) as f64 * radius)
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
    let body = match cyl_end_body(ev, env, args, pos, bottom, top, height)? {
        Some(body) => body,
        None if same(bottom, top) => {
            if let Some(facets) = crate::facets::of(args, env, Some(bottom)) {
                crate::facets::warn_deferred(ev, pos, "cyl()", &facets);
            }
            Shape::Cylinder {
                radius: bottom,
                height,
            }
        }
        None => {
            if let Some(facets) = crate::facets::of(args, env, Some(bottom.max(top))) {
                crate::facets::warn_deferred(ev, pos, "cyl()", &facets);
            }
            Shape::Cone {
                radius_bottom: bottom,
                radius_top: top,
                height,
            }
        }
    };
    let anchor = anchor_arg(
        args,
        pos,
        "cyl",
        center_arg(args, 2),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 0.0],
        attachments::AnchorKind::Conoid,
    )?;
    let spin = spin_arg(args, pos, "cyl")?;
    let orient = orient_arg(args, pos, "cyl")?;
    let center_shift = [0.0, 0.0, -height / 2.0];
    let body = with_children(
        ev,
        children,
        env,
        body,
        center_shift,
        attachments::conoid(bottom, top, height),
    )?;
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(Some(place(
        body,
        center_shift,
        attachments::conoid_anchor_position(bottom, top, height, anchor)
            .map_err(|e| Diag::eval(pos, e))?,
        spin,
        orient,
    )))
}

fn refuse_cyl(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    refuse_present(
        args,
        pos,
        "cyl",
        &["from_end", "from_end1", "from_end2"],
        "BOSL2's `from_end` measures a chamfer from the end rather than from the face, which the \
         importer does not implement",
    )?;
    refuse_present(
        args,
        pos,
        "cyl",
        &["shift", "clip_angle"],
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

fn cyl_end_body(
    ev: &mut Evaluator,
    env: &Env,
    args: &EArgs,
    pos: Pos,
    r1: f64,
    r2: f64,
    length: f64,
) -> Result<Option<Shape>, Diag> {
    let chamfer = end_value(args, "chamfer", "cyl", pos)?;
    let chamfer1 = end_value(args, "chamfer1", "cyl", pos)?;
    let chamfer2 = end_value(args, "chamfer2", "cyl", pos)?;
    let chamfang = end_value(args, "chamfang", "cyl", pos)?;
    let chamfang1 = end_value(args, "chamfang1", "cyl", pos)?;
    let chamfang2 = end_value(args, "chamfang2", "cyl", pos)?;
    let rounding = end_value(args, "rounding", "cyl", pos)?;
    let rounding1 = end_value(args, "rounding1", "cyl", pos)?;
    let rounding2 = end_value(args, "rounding2", "cyl", pos)?;
    refuse_end_pairs(
        pos,
        "cyl",
        &[
            ("chamfer", chamfer, "rounding", rounding),
            ("chamfer1", chamfer1, "rounding1", rounding1),
            ("chamfer2", chamfer2, "rounding2", rounding2),
        ],
    )?;
    if [chamfer, chamfer1, chamfer2, rounding, rounding1, rounding2]
        .iter()
        .all(Option::is_none)
    {
        return Ok(None);
    }
    let profile = EndProfile {
        chamfer1: chamfer1.or_else(|| if rounding1.is_none() { chamfer } else { None }),
        chamfer2: chamfer2.or_else(|| if rounding2.is_none() { chamfer } else { None }),
        chamfang1: chamfang1.or(chamfang),
        chamfang2: chamfang2.or(chamfang),
        rounding1: rounding1.or_else(|| if chamfer1.is_none() { rounding } else { None }),
        rounding2: rounding2.or_else(|| if chamfer2.is_none() { rounding } else { None }),
        segments: segment_count(env, args, r1.max(r2), None),
        noscale: true,
        arc_fn: None,
    };
    let points = end_profile(
        &EndCall {
            env,
            args,
            pos,
            name: "cyl",
        },
        r1,
        r2,
        length,
        &profile,
    )?;
    if let Some(facets) = crate::facets::of(args, env, Some(r1.max(r2))) {
        crate::facets::warn_deferred(ev, pos, "cyl()", &facets);
    }
    Ok(Some(Shape::RotateExtrude {
        child: Box::new(Shape::Polygon(revolved_profile(points, length, 0.0))),
        angle: 360.0,
        segments: profile.segments as u32,
    }))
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
    let body = match tube_end_body(ev, env, args, pos, outer, inner, height)? {
        Some(body) => body,
        None => {
            if let Some(facets) = crate::facets::of(args, env, Some(outer)) {
                crate::facets::warn_deferred(ev, pos, "tube()", &facets);
            }
            outer_body.difference(cutter)
        }
    };
    let anchor = anchor_arg(
        args,
        pos,
        "tube",
        center_arg(args, 3),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, 0.0],
        attachments::AnchorKind::Conoid,
    )?;
    let spin = spin_arg(args, pos, "tube")?;
    let orient = orient_arg(args, pos, "tube")?;
    let body = with_children(
        ev,
        children,
        env,
        body,
        [0.0, 0.0, 0.0],
        attachments::conoid(outer, outer, height),
    )?;
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(Some(place(
        body,
        [0.0, 0.0, 0.0],
        attachments::conoid_anchor_position(outer, outer, height, anchor)
            .map_err(|e| Diag::eval(pos, e))?,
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
        &["shift", "clip_angle"],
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

fn tube_end_body(
    ev: &mut Evaluator,
    env: &Env,
    args: &EArgs,
    pos: Pos,
    outer: f64,
    inner: f64,
    height: f64,
) -> Result<Option<Shape>, Diag> {
    let ends = TubeEnds::read(args, pos)?;
    if !ends.present() {
        return Ok(None);
    }
    refuse_end_pairs(
        pos,
        "tube",
        &[
            ("rounding", ends.rounding, "chamfer", ends.chamfer),
            ("irounding", ends.irounding, "ichamfer", ends.ichamfer),
            ("orounding", ends.orounding, "ochamfer", ends.ochamfer),
            ("rounding1", ends.rounding1, "chamfer1", ends.chamfer1),
            ("irounding1", ends.irounding1, "ichamfer1", ends.ichamfer1),
            ("orounding1", ends.orounding1, "ochamfer1", ends.ochamfer1),
            ("rounding2", ends.rounding2, "chamfer2", ends.chamfer2),
            ("irounding2", ends.irounding2, "ichamfer2", ends.ichamfer2),
            ("orounding2", ends.orounding2, "ochamfer2", ends.ochamfer2),
        ],
    )?;
    let resolved = ends.resolve();
    let rounding_fn = end_value(args, "rounding_fn", "tube", pos)?;
    let ifn = end_value(args, "ifn", "tube", pos)?;
    let outer_sides = segment_count(env, args, outer, None);
    let inner_sides = match ifn {
        Some(sides) if sides < 3.0 => {
            return Err(Diag::eval(
                pos,
                format!(
                    "tube(): `ifn` is {sides}; the inner hole needs at least 3 sides to have a \
                     profile at all"
                ),
            ))
        }
        Some(sides) => sides,
        None => segment_count(env, args, inner, None),
    };
    let call = EndCall {
        env,
        args,
        pos,
        name: "tube",
    };
    let outer_points = end_profile(
        &call,
        outer,
        outer,
        height,
        &EndProfile {
            chamfer1: resolved.outer_chamfer1,
            chamfer2: resolved.outer_chamfer2,
            chamfang1: None,
            chamfang2: None,
            rounding1: resolved.outer_rounding1,
            rounding2: resolved.outer_rounding2,
            segments: outer_sides,
            noscale: true,
            arc_fn: rounding_fn,
        },
    )?;
    let inner_points = end_profile(
        &call,
        inner,
        inner,
        height,
        &EndProfile {
            chamfer1: resolved.inner_chamfer1,
            chamfer2: resolved.inner_chamfer2,
            chamfang1: None,
            chamfang2: None,
            rounding1: resolved.inner_rounding1,
            rounding2: resolved.inner_rounding2,
            segments: inner_sides,
            noscale: true,
            arc_fn: rounding_fn,
        },
    )?;
    let body = Shape::RotateExtrude {
        child: Box::new(Shape::Polygon(revolved_profile(
            outer_points,
            height,
            -height / 2.0,
        ))),
        angle: 360.0,
        segments: outer_sides as u32,
    }
    .difference(Shape::RotateExtrude {
        child: Box::new(Shape::Polygon(cutter_profile(inner_points, height))),
        angle: 360.0,
        segments: inner_sides as u32,
    });
    if let Some(facets) = crate::facets::of(args, env, Some(outer)) {
        crate::facets::warn_deferred(ev, pos, "tube()", &facets);
    }
    Ok(Some(body))
}

struct TubeEnds {
    orounding1: Option<f64>,
    irounding1: Option<f64>,
    orounding2: Option<f64>,
    irounding2: Option<f64>,
    rounding1: Option<f64>,
    rounding2: Option<f64>,
    rounding: Option<f64>,
    ochamfer1: Option<f64>,
    ichamfer1: Option<f64>,
    ochamfer2: Option<f64>,
    ichamfer2: Option<f64>,
    chamfer1: Option<f64>,
    chamfer2: Option<f64>,
    chamfer: Option<f64>,
    irounding: Option<f64>,
    ichamfer: Option<f64>,
    orounding: Option<f64>,
    ochamfer: Option<f64>,
}

struct TubeProfile {
    outer_chamfer1: Option<f64>,
    outer_chamfer2: Option<f64>,
    outer_rounding1: Option<f64>,
    outer_rounding2: Option<f64>,
    inner_chamfer1: Option<f64>,
    inner_chamfer2: Option<f64>,
    inner_rounding1: Option<f64>,
    inner_rounding2: Option<f64>,
}

impl TubeEnds {
    fn read(args: &EArgs, pos: Pos) -> Result<Self, Diag> {
        Ok(Self {
            orounding1: end_value(args, "orounding1", "tube", pos)?,
            irounding1: end_value(args, "irounding1", "tube", pos)?,
            orounding2: end_value(args, "orounding2", "tube", pos)?,
            irounding2: end_value(args, "irounding2", "tube", pos)?,
            rounding1: end_value(args, "rounding1", "tube", pos)?,
            rounding2: end_value(args, "rounding2", "tube", pos)?,
            rounding: end_value(args, "rounding", "tube", pos)?,
            ochamfer1: end_value(args, "ochamfer1", "tube", pos)?,
            ichamfer1: end_value(args, "ichamfer1", "tube", pos)?,
            ochamfer2: end_value(args, "ochamfer2", "tube", pos)?,
            ichamfer2: end_value(args, "ichamfer2", "tube", pos)?,
            chamfer1: end_value(args, "chamfer1", "tube", pos)?,
            chamfer2: end_value(args, "chamfer2", "tube", pos)?,
            chamfer: end_value(args, "chamfer", "tube", pos)?,
            irounding: end_value(args, "irounding", "tube", pos)?,
            ichamfer: end_value(args, "ichamfer", "tube", pos)?,
            orounding: end_value(args, "orounding", "tube", pos)?,
            ochamfer: end_value(args, "ochamfer", "tube", pos)?,
        })
    }

    fn present(&self) -> bool {
        [
            self.orounding1,
            self.irounding1,
            self.orounding2,
            self.irounding2,
            self.rounding1,
            self.rounding2,
            self.rounding,
            self.ochamfer1,
            self.ichamfer1,
            self.ochamfer2,
            self.ichamfer2,
            self.chamfer1,
            self.chamfer2,
            self.chamfer,
            self.irounding,
            self.ichamfer,
            self.orounding,
            self.ochamfer,
        ]
        .iter()
        .any(Option::is_some)
    }

    fn resolve(&self) -> TubeProfile {
        let irounding1 = find_end_value(
            -1.0,
            &[
                (self.irounding1, self.ichamfer1),
                (self.rounding1, self.chamfer1),
                (self.irounding, self.ichamfer),
                (self.rounding, self.chamfer),
            ],
        );
        let irounding2 = find_end_value(
            -1.0,
            &[
                (self.irounding2, self.ichamfer2),
                (self.rounding2, self.chamfer2),
                (self.irounding, self.ichamfer),
                (self.rounding, self.chamfer),
            ],
        );
        let orounding1 = find_end_value(
            1.0,
            &[
                (self.orounding1, self.ochamfer1),
                (self.rounding1, self.chamfer1),
                (self.orounding, self.ochamfer),
                (self.rounding, self.chamfer),
            ],
        );
        let orounding2 = find_end_value(
            1.0,
            &[
                (self.orounding2, self.ochamfer2),
                (self.rounding2, self.chamfer2),
                (self.orounding, self.ochamfer),
                (self.rounding, self.chamfer),
            ],
        );
        let ichamfer1 = find_end_value(
            -1.0,
            &[
                (self.ichamfer1, irounding1),
                (self.chamfer1, self.rounding1),
                (self.ichamfer, self.irounding),
                (self.chamfer, self.rounding),
            ],
        );
        let ichamfer2 = find_end_value(
            -1.0,
            &[
                (self.ichamfer2, irounding2),
                (self.chamfer2, self.rounding2),
                (self.ichamfer, self.irounding),
                (self.chamfer, self.rounding),
            ],
        );
        let ochamfer1 = find_end_value(
            1.0,
            &[
                (self.ochamfer1, orounding1),
                (self.chamfer1, self.rounding1),
                (self.ochamfer, self.orounding),
                (self.chamfer, self.rounding),
            ],
        );
        let ochamfer2 = find_end_value(
            1.0,
            &[
                (self.ochamfer2, orounding2),
                (self.chamfer2, self.rounding2),
                (self.ochamfer, self.orounding),
                (self.chamfer, self.rounding),
            ],
        );
        TubeProfile {
            outer_chamfer1: ochamfer1,
            outer_chamfer2: ochamfer2,
            outer_rounding1: orounding1,
            outer_rounding2: orounding2,
            inner_chamfer1: ichamfer1,
            inner_chamfer2: ichamfer2,
            inner_rounding1: irounding1,
            inner_rounding2: irounding2,
        }
    }
}

fn find_end_value(factor: f64, pairs: &[(Option<f64>, Option<f64>)]) -> Option<f64> {
    for (value, conflicting) in pairs {
        if conflicting.is_some() {
            return None;
        }
        if let Some(value) = value {
            return Some(factor * value);
        }
    }
    None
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
        scale: [1.0, 1.0],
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
        attachments::AnchorKind::Prismoid,
    )?;
    let spin = spin_arg(args, pos, "wedge")?;
    let orient = orient_arg(args, pos, "wedge")?;
    let center_shift = neg(mul_scalar(size, 0.5));
    let body = with_children(
        ev,
        children,
        env,
        body,
        center_shift,
        attachments::prismoid(size),
    )?;
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(Some(place(
        body,
        center_shift,
        mul(anchor, mul_scalar(size, 0.5)),
        spin,
        orient,
    )))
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
        scale: [r2 / r1, r2 / r1],
        slices: 0,
    };
    let anchor = anchor_arg(
        args,
        pos,
        "pie_slice",
        center_arg(args, 3),
        [0.0, 0.0, -1.0],
        [0.0, 0.0, -1.0],
        attachments::AnchorKind::Conoid,
    )?;
    let spin = spin_arg(args, pos, "pie_slice")?;
    let orient = orient_arg(args, pos, "pie_slice")?;
    let center_shift = [0.0, 0.0, -height / 2.0];
    let body = with_children(
        ev,
        children,
        env,
        body,
        center_shift,
        attachments::conoid(r1, r2, height),
    )?;
    let Some(body) = body else {
        return Ok(None);
    };
    Ok(Some(place(
        body,
        center_shift,
        attachments::conoid_anchor_position(r1, r2, height, anchor)
            .map_err(|e| Diag::eval(pos, e))?,
        spin,
        orient,
    )))
}

fn text3d(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    _env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "text3d", TEXT3D_ARGS, pos)?;
    check_positional(args, "text3d", TEXT3D_ARGS.len(), pos)?;
    if !children.is_empty() {
        return Err(Diag::eval(pos, "text3d() takes no children"));
    }
    let height = text3d_height(args, pos)?;
    if !is_positive(height) {
        return Err(Diag::eval(
            pos,
            format!("text3d(): `h` is {height}; the extrusion height must be positive"),
        ));
    }
    refuse_text3d_center(args, pos)?;
    let anchor = text3d_anchor(args, pos)?;
    let atype = text3d_atype(args, pos)?;
    refuse_text3d_placement(args, pos)?;
    let Some(text) = crate::builtins::prim_text(ev, &text3d_text_args(args, anchor, atype), pos)?
    else {
        return Ok(None);
    };
    Ok(Some(Shape::LinearExtrude {
        child: Box::new(text),
        height,
        center: true,
        twist: 0.0,
        scale: [1.0, 1.0],
        slices: 0,
    }))
}

fn text3d_arg<'a>(args: &'a EArgs, name: &str, index: usize) -> Option<&'a Value> {
    args.named(name)
        .or_else(|| args.pos(index))
        .filter(|value| !value.is_undef())
}

fn text3d_height(args: &EArgs, pos: Pos) -> Result<f64, Diag> {
    let mut found: Option<f64> = None;
    for (name, index) in [("h", 1), ("height", 8), ("thickness", 9)] {
        let Some(value) = text3d_arg(args, name, index) else {
            continue;
        };
        let number = value
            .as_num()
            .ok_or_else(|| Diag::eval(pos, format!("text3d(): `{name}` must be a number")))?;
        if found.is_some() {
            return Err(Diag::eval(
                pos,
                "text3d(): give at most one of `h`, `height` and `thickness`; BOSL2 reads them as \
                 one value",
            ));
        }
        found = Some(number);
    }
    Ok(found.unwrap_or(1.0))
}

fn refuse_text3d_center(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    if !text3d_arg(args, "center", 11).is_some_and(Value::truthy) {
        return Ok(());
    }
    Err(Diag::eval(
        pos,
        "text3d(): `center=true` is BOSL2's shorthand for a centred anchor with \
         `atype=\"ycenter\"`, and \"ycenter\" names the ink box's vertical centre, which the \
         importer cannot compute without font metrics — the Kernel's `center` is the line box, a \
         different frame — so it refuses it rather than draw the text on another frame",
    ))
}

fn text3d_anchor(args: &EArgs, pos: Pos) -> Result<[f64; 3], Diag> {
    let Some(value) = text3d_arg(args, "anchor", 12) else {
        return Ok([-1.0, 0.0, 0.0]);
    };
    let anchor = anchor_components(value, pos, "text3d")?;
    if same3(anchor, [-1.0, 0.0, 0.0]) {
        return Ok(anchor);
    }
    Err(Diag::eval(
        pos,
        format!(
            "text3d(): `anchor` is {anchor:?}; BOSL2 places the text through its attachment \
             machinery, which the importer does not implement, so it refuses any anchor but the \
             default LEFT ([-1, 0, 0]) rather than put the text somewhere else"
        ),
    ))
}

fn text3d_atype(args: &EArgs, pos: Pos) -> Result<&'static str, Diag> {
    let dflt = "baseline";
    let Some(value) = text3d_arg(args, "atype", 10) else {
        return Ok(dflt);
    };
    let Some(atype) = value.as_str() else {
        return Err(Diag::eval(
            pos,
            "text3d(): `atype` must be \"baseline\" or \"ycenter\"",
        ));
    };
    if atype == dflt {
        return Ok(dflt);
    }
    Err(Diag::eval(
        pos,
        format!(
            "text3d(): `atype` is \"{atype}\"; \"ycenter\" names the ink box's vertical centre, \
             which the importer cannot compute without font metrics, and the Kernel's `center` is \
             the line box, a different frame, so the importer refuses it rather than draw the text \
             on another frame (only the default \"{dflt}\" is implemented)"
        ),
    ))
}

fn refuse_text3d_placement(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    let spin = match text3d_arg(args, "spin", 13) {
        None => 0.0,
        Some(value) => value
            .as_num()
            .ok_or_else(|| Diag::eval(pos, "text3d(): `spin` must be a number of degrees"))?,
    };
    if !spin.is_finite() {
        return Err(Diag::eval(
            pos,
            "text3d(): `spin` must be a finite number of degrees",
        ));
    }
    if !same(spin, 0.0) {
        return Err(Diag::eval(
            pos,
            format!(
                "text3d(): `spin` is {spin}; BOSL2 rotates the text through its attachment \
                 machinery, which the importer does not implement, so it refuses any spin but the \
                 default 0 rather than ignore it"
            ),
        ));
    }
    let orient = match text3d_arg(args, "orient", 14) {
        None => [0.0, 0.0, 1.0],
        Some(value) => value
            .as_vec3(false)
            .map_err(|e| Diag::eval(pos, format!("text3d(): `orient` {e}")))?,
    };
    if same(shape::norm(orient), 0.0) {
        return Err(Diag::eval(
            pos,
            "text3d(): `orient` must be a non-zero direction",
        ));
    }
    if !same3(orient, [0.0, 0.0, 1.0]) {
        return Err(Diag::eval(
            pos,
            format!(
                "text3d(): `orient` is {orient:?}; BOSL2 turns the text through its attachment \
                 machinery, which the importer does not implement, so it refuses any direction but \
                 the default UP ([0, 0, 1]) rather than ignore it"
            ),
        ));
    }
    Ok(())
}

fn text3d_text_args(args: &EArgs, anchor: [f64; 3], atype: &str) -> EArgs {
    let mut named = HashMap::new();
    for (name, index) in [
        ("text", 0),
        ("size", 2),
        ("font", 3),
        ("spacing", 4),
        ("direction", 5),
        ("language", 6),
        ("script", 7),
    ] {
        if let Some(value) = text3d_arg(args, name, index) {
            named.insert(name.to_string(), value.clone());
        }
    }
    let halign = if anchor[0] < 0.0 {
        "left"
    } else if anchor[0] > 0.0 {
        "right"
    } else {
        "center"
    };
    let valign = if anchor[1] < 0.0 {
        "bottom"
    } else if anchor[1] > 0.0 {
        "top"
    } else if atype == "baseline" {
        "baseline"
    } else {
        "center"
    };
    named.insert("halign".to_string(), Value::Str(Rc::from(halign)));
    named.insert("valign".to_string(), Value::Str(Rc::from(valign)));
    EArgs {
        positional: Vec::new(),
        named,
    }
}

fn arc_sides(env: &Env, args: &EArgs, radius: f64, ang: f64) -> usize {
    (segment_count(env, args, radius, None) * ang / 360.0)
        .ceil()
        .max(1.0) as usize
}

fn segment_count(env: &Env, args: &EArgs, radius: f64, override_fn: Option<f64>) -> f64 {
    let fn_value = override_fn
        .or_else(|| args.named("$fn").and_then(Value::as_num))
        .or_else(|| env.get("$fn").and_then(|v| v.as_num()))
        .unwrap_or(0.0);
    if fn_value > 0.0 {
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
    }
}

struct EndProfile {
    chamfer1: Option<f64>,
    chamfer2: Option<f64>,
    chamfang1: Option<f64>,
    chamfang2: Option<f64>,
    rounding1: Option<f64>,
    rounding2: Option<f64>,
    segments: f64,
    noscale: bool,
    arc_fn: Option<f64>,
}

struct EndCall<'a> {
    env: &'a Env,
    args: &'a EArgs,
    pos: Pos,
    name: &'a str,
}

fn end_value(args: &EArgs, key: &str, name: &str, pos: Pos) -> Result<Option<f64>, Diag> {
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
            Ok(Some(n))
        }
    }
}

fn refuse_end_pairs(
    pos: Pos,
    name: &str,
    pairs: &[(&str, Option<f64>, &str, Option<f64>)],
) -> Result<(), Diag> {
    for (first, first_value, second, second_value) in pairs {
        if first_value.is_some() && second_value.is_some() {
            return Err(Diag::eval(
                pos,
                format!("{name}(): give either `{first}` or `{second}`, not both"),
            ));
        }
    }
    Ok(())
}

fn end_profile(
    call: &EndCall,
    r1: f64,
    r2: f64,
    length: f64,
    profile: &EndProfile,
) -> Result<Vec<[f64; 2]>, Diag> {
    let EndCall {
        env,
        args,
        pos,
        name,
    } = *call;
    let scale = (PI / profile.segments).cos();
    let vang = (scale * (r1 - r2)).atan2(length).to_degrees();
    let chamf1 = profile.chamfer1.unwrap_or(0.0);
    let chamf2 = profile.chamfer2.unwrap_or(0.0);
    let chang1 = profile
        .chamfang1
        .unwrap_or(45.0 + open_scad_sign(chamf1) * vang / 2.0);
    let chang2 = profile
        .chamfang2
        .unwrap_or(45.0 - open_scad_sign(chamf2) * vang / 2.0);
    let round1 = profile.rounding1.unwrap_or(0.0);
    let round2 = profile.rounding2.unwrap_or(0.0);
    let limit1 = 90.0 + open_scad_sign(chamf1) * vang;
    let limit2 = 90.0 - open_scad_sign(chamf2) * vang;
    if !(chang1 > 0.0 && chang1 < limit1) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): `chamfang1` is {chang1}; BOSL2 reads a chamfer angle on this end as \
                 more than 0 and less than {limit1} degrees"
            ),
        ));
    }
    if !(chang2 > 0.0 && chang2 < limit2) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): `chamfang2` is {chang2}; BOSL2 reads a chamfer angle on this end as \
                 more than 0 and less than {limit2} degrees"
            ),
        ));
    }
    let unscale = if profile.noscale { scale } else { 1.0 };
    let chamf1r = if is_zero(chamf1) {
        0.0
    } else {
        unscale * chamf1
    };
    let chamf2r = if is_zero(chamf2) {
        0.0
    } else {
        unscale * chamf2
    };
    let chamf1l = if is_zero(chamf1) {
        0.0
    } else {
        law_of_sines(
            chamf1,
            180.0 - chang1 - (90.0 - open_scad_sign(chamf1) * vang),
            chang1,
        )
        .abs()
    };
    let chamf2l = if is_zero(chamf2) {
        0.0
    } else {
        law_of_sines(
            chamf2,
            180.0 - chang2 - (90.0 + open_scad_sign(chamf2) * vang),
            chang2,
        )
        .abs()
    };
    let facelen = length / vang.abs().to_radians().cos();
    let roundlen1 = if round1 >= 0.0 {
        round1 / (45.0 - vang / 2.0).to_radians().tan()
    } else {
        round1 / (45.0 + vang / 2.0).to_radians().tan()
    };
    let roundlen2 = if round2 >= 0.0 {
        round2 / (45.0 + vang / 2.0).to_radians().tan()
    } else {
        round2 / (45.0 - vang / 2.0).to_radians().tan()
    };
    let reach1 = if !is_zero(chamf1) {
        chamf1l.abs()
    } else if !is_zero(round1) {
        roundlen1.abs()
    } else {
        0.0
    };
    let reach2 = if !is_zero(chamf2) {
        chamf2l.abs()
    } else if !is_zero(round2) {
        roundlen2.abs()
    } else {
        0.0
    };
    if exceeds(chamf1r / scale, r1) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): a `chamfer1` of {chamf1} does not fit the radius {r1} it has to cut"
            ),
        ));
    }
    if exceeds(chamf2r / scale, r2) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): a `chamfer2` of {chamf2} does not fit the radius {r2} it has to cut"
            ),
        ));
    }
    if exceeds(roundlen1 * unscale / scale, r1) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): a `rounding1` of {round1} does not fit the radius {r1} it has to cut"
            ),
        ));
    }
    if exceeds(roundlen2 * unscale / scale, r2) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): a `rounding2` of {round2} does not fit the radius {r2} it has to cut"
            ),
        ));
    }
    if exceeds(reach1 + reach2, facelen) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): the chamfer or rounding on the two ends needs {:.4} of the {length} \
                 length; it does not fit the cylinder face",
                reach1 + reach2
            ),
        ));
    }
    let mut points = Vec::new();
    if !is_zero(chamf1r) {
        points.push([r1 - chamf1r / scale, -length / 2.0]);
        let tip = polar(chamf1l, 90.0 + vang);
        points.push([r1 + tip[0] / scale, -length / 2.0 + tip[1]]);
    } else if !is_zero(round1) {
        let corner = [
            [r1 * scale - 2.0 * roundlen1, -length / 2.0],
            [r1 * scale, -length / 2.0],
            [r2 * scale, length / 2.0],
        ];
        for point in corner_arc(env, args, (round1 * unscale).abs(), corner, profile.arc_fn) {
            points.push([point[0] / scale, point[1]]);
        }
    } else {
        points.push([r1, -length / 2.0]);
    }
    if !is_zero(chamf2r) {
        let tip = polar(chamf2l, 270.0 + vang);
        points.push([r2 + tip[0] / scale, length / 2.0 + tip[1]]);
        points.push([r2 - chamf2r / scale, length / 2.0]);
    } else if !is_zero(round2) {
        let corner = [
            [r1 * scale, -length / 2.0],
            [r2 * scale, length / 2.0],
            [r2 * scale - 2.0 * roundlen2, length / 2.0],
        ];
        for point in corner_arc(env, args, (round2 * unscale).abs(), corner, profile.arc_fn) {
            points.push([point[0] / scale, point[1]]);
        }
    } else {
        points.push([r2, length / 2.0]);
    }
    Ok(points)
}

fn corner_arc(
    env: &Env,
    args: &EArgs,
    radius: f64,
    corner: [[f64; 2]; 3],
    arc_fn: Option<f64>,
) -> Vec<[f64; 2]> {
    let first = unit2(sub2(corner[0], corner[1]));
    let second = unit2(sub2(corner[2], corner[1]));
    let middle = unit2(scale2(add2(first, second), 0.5));
    let angle = vector_angle(first, second);
    let hypotenuse = radius / (angle / 2.0).to_radians().sin();
    let center = add2(corner[1], scale2(middle, hypotenuse));
    let reach = hypotenuse * (angle / 2.0).to_radians().cos();
    let tangent1 = add2(corner[1], scale2(first, reach));
    let tangent2 = add2(corner[1], scale2(second, reach));
    let counterclockwise = det2(sub2(corner[1], corner[0]), sub2(corner[2], corner[1])) > 0.0;
    let (start_point, end_point) = if counterclockwise {
        (tangent1, tangent2)
    } else {
        (tangent2, tangent1)
    };
    let start = angle_of(sub2(start_point, center));
    let end = angle_of(sub2(end_point, center));
    let sweep = posmod(end - start, 360.0);
    let (from, turn) = if counterclockwise {
        (start, sweep)
    } else {
        (start + sweep, -sweep)
    };
    let steps = (segment_count(env, args, radius, arc_fn) * turn.abs() / 360.0)
        .ceil()
        .max(3.0) as usize;
    (0..steps)
        .map(|i| {
            let theta = from + i as f64 * turn / (steps as f64 - 1.0);
            add2(center, polar(radius, theta))
        })
        .collect()
}

fn revolved_profile(points: Vec<[f64; 2]>, length: f64, bottom: f64) -> Vec<[f64; 2]> {
    let shift = bottom + length / 2.0;
    let mut closed = Vec::with_capacity(points.len() + 2);
    closed.push([0.0, bottom]);
    for point in points {
        closed.push([point[0], point[1] + shift]);
    }
    closed.push([0.0, bottom + length]);
    dedup(closed)
}

fn cutter_profile(points: Vec<[f64; 2]>, length: f64) -> Vec<[f64; 2]> {
    let bottom = -length / 2.0 - 1.0;
    let mut closed = vec![[0.0, bottom]];
    if let Some(first) = points.first() {
        closed.push([first[0], first[1] - 1.0]);
    }
    closed.extend(points.iter().copied());
    if let Some(last) = points.last() {
        closed.push([last[0], last[1] + 1.0]);
    }
    closed.push([0.0, bottom + length + 2.0]);
    dedup(closed)
}

fn dedup(points: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for point in points {
        if out
            .last()
            .is_some_and(|last| same(last[0], point[0]) && same(last[1], point[1]))
        {
            continue;
        }
        out.push(point);
    }
    out
}

fn is_zero(x: f64) -> bool {
    x.abs() <= 1e-9
}

fn exceeds(value: f64, limit: f64) -> bool {
    value - limit > 1e-9
}

fn open_scad_sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

fn law_of_sines(a: f64, a_angle: f64, b_angle: f64) -> f64 {
    a / a_angle.to_radians().sin() * b_angle.to_radians().sin()
}

fn polar(radius: f64, theta: f64) -> [f64; 2] {
    let radians = theta.to_radians();
    [radius * radians.cos(), radius * radians.sin()]
}

fn posmod(x: f64, modulus: f64) -> f64 {
    ((x % modulus) + modulus) % modulus
}

fn angle_of(v: [f64; 2]) -> f64 {
    v[1].atan2(v[0]).to_degrees()
}

fn vector_angle(a: [f64; 2], b: [f64; 2]) -> f64 {
    let denominator = norm2(a) * norm2(b);
    (dot2(a, b) / denominator)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn unit2(v: [f64; 2]) -> [f64; 2] {
    scale2(v, 1.0 / norm2(v))
}

fn add2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub2(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn scale2(v: [f64; 2], k: f64) -> [f64; 2] {
    [v[0] * k, v[1] * k]
}

fn dot2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn norm2(v: [f64; 2]) -> f64 {
    dot2(v, v).sqrt()
}

fn det2(u: [f64; 2], v: [f64; 2]) -> f64 {
    u[0] * v[1] - u[1] * v[0]
}

pub(crate) fn place(
    body: Shape,
    center_shift: [f64; 3],
    anchor_pos: [f64; 3],
    spin: f64,
    orient: [f64; 3],
) -> Shape {
    let offset = shape::sub(center_shift, anchor_pos);
    let placed = body.translate(offset).rotate([0.0, 0.0, spin]);
    orient_shape(placed, orient)
}

pub(crate) fn orient_shape(s: Shape, orient: [f64; 3]) -> Shape {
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

pub(crate) fn anchor_arg(
    args: &EArgs,
    pos: Pos,
    name: &str,
    center: Option<bool>,
    uncentered: [f64; 3],
    dflt: [f64; 3],
    kind: attachments::AnchorKind,
) -> Result<[f64; 3], Diag> {
    if let Some(anchor) = attachments::anchor_override(
        kind,
        spin_arg(args, pos, name)?,
        orient_arg(args, pos, name)?,
        pos,
        name,
    )? {
        return Ok(anchor);
    }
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

pub(crate) fn spin_arg(args: &EArgs, pos: Pos, name: &str) -> Result<f64, Diag> {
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

pub(crate) fn orient_arg(args: &EArgs, pos: Pos, name: &str) -> Result<[f64; 3], Diag> {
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

pub(crate) fn center_arg(args: &EArgs, index: usize) -> Option<bool> {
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
