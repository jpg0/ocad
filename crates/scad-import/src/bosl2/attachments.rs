use std::cell::RefCell;
use std::f64::consts::PI;

use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

const EPSILON: f64 = 1e-9;

const UP: [f64; 3] = [0.0, 0.0, 1.0];
const DOWN: [f64; 3] = [0.0, 0.0, -1.0];
const BACK: [f64; 3] = [0.0, 1.0, 0.0];
const RIGHT: [f64; 3] = [1.0, 0.0, 0.0];
const CENTER: [f64; 3] = [0.0, 0.0, 0.0];

const IDENTITY: [f64; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

const ATTACH_ARGS: &[&str] = &[
    "parent", "child", "overlap", "align", "spin", "norot", "inset", "shiftout", "inside", "from",
    "to",
];

const POSITION_ARGS: &[&str] = &["at", "from"];

const ALIGN_ARGS: &[&str] = &["anchor", "align", "inside", "inset", "shiftout", "overlap"];

const ATTACHABLE_ARGS: &[&str] = &[
    "anchor",
    "spin",
    "orient",
    "size",
    "size2",
    "shift",
    "r",
    "r1",
    "r2",
    "d",
    "d1",
    "d2",
    "l",
    "h",
    "vnf",
    "path",
    "region",
    "extent",
    "cp",
    "offset",
    "anchors",
    "two_d",
    "axis",
    "override",
    "geom",
    "parts",
    "expose_tags",
    "keep_color",
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Geom {
    Prismoid {
        size: [f64; 3],
    },
    Conoid {
        r1: [f64; 2],
        r2: [f64; 2],
        length: f64,
    },
    Trapezoid {
        size: [f64; 2],
    },
    Ellipse {
        r: [f64; 2],
    },
    Spheroid {
        r: f64,
    },
}

impl Geom {
    fn two_d(&self) -> bool {
        matches!(self, Geom::Trapezoid { .. } | Geom::Ellipse { .. })
    }
}

pub(crate) fn prismoid(size: [f64; 3]) -> Geom {
    Geom::Prismoid { size }
}

pub(crate) fn conoid(r1: f64, r2: f64, length: f64) -> Geom {
    Geom::Conoid {
        r1: [r1, r1],
        r2: [r2, r2],
        length,
    }
}

pub(crate) fn trapezoid(size: [f64; 2]) -> Geom {
    Geom::Trapezoid { size }
}

pub(crate) fn conoid_anchor_position(
    r1: f64,
    r2: f64,
    length: f64,
    anchor: [f64; 3],
) -> Result<[f64; 3], String> {
    anchor_position(&conoid(r1, r2, length), anchor)
}

pub(crate) fn ellipse(r: [f64; 2]) -> Geom {
    Geom::Ellipse { r }
}

pub(crate) fn spheroid(r: f64) -> Geom {
    Geom::Spheroid { r }
}

pub(crate) fn anchor_position(geom: &Geom, anchor: [f64; 3]) -> Result<[f64; 3], String> {
    Ok(find_anchor(geom, anchor)?.pos)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Parent {
    Measured(Geom),
    Unmeasurable(&'static str),
}

#[derive(Clone)]
struct Scope {
    parent: Option<Parent>,
    alignment: Option<[f64; 3]>,
    alignment2: Option<[f64; 2]>,
}

impl Scope {
    fn empty() -> Scope {
        Scope {
            parent: None,
            alignment: None,
            alignment2: None,
        }
    }

    fn with_parent(mut self, parent: Parent) -> Self {
        self.parent = Some(parent);
        self
    }

    fn with_alignment(mut self, alignment: [f64; 3]) -> Self {
        self.alignment = Some(alignment);
        self.alignment2 = None;
        self
    }

    fn with_alignment2(mut self, alignment2: [f64; 2]) -> Self {
        self.alignment = None;
        self.alignment2 = Some(alignment2);
        self
    }
}

thread_local! {
    static SCOPES: RefCell<Vec<Scope>> = RefCell::new(vec![Scope::empty()]);
}

fn current() -> Scope {
    SCOPES.with(|scopes| scopes.borrow().last().cloned().unwrap_or_else(Scope::empty))
}

fn within<T>(scope: Scope, body: impl FnOnce() -> T) -> T {
    SCOPES.with(|scopes| scopes.borrow_mut().push(scope));
    let out = body();
    SCOPES.with(|scopes| {
        scopes.borrow_mut().pop();
    });
    out
}

pub(crate) fn publishing<T>(geom: Geom, body: impl FnOnce() -> T) -> T {
    publishing_parent(Parent::Measured(geom), body)
}

pub(crate) fn publishing_parent<T>(parent: Parent, body: impl FnOnce() -> T) -> T {
    within(
        Scope::empty().with_parent(parent),
        || super::tags::for_attached_children(body),
    )
}

#[derive(Clone, Copy)]
pub(crate) enum AnchorKind {
    Prismoid,
    Conoid,
    Spheroid,
}

pub(crate) fn anchor_override(
    kind: AnchorKind,
    spin: f64,
    orient: [f64; 3],
    pos: Pos,
    name: &str,
) -> Result<Option<[f64; 3]>, Diag> {
    let Some(alignment) = current().alignment else {
        return Ok(None);
    };
    let rotated = apply(
        mat_mul(rot_by_axis(UP, -spin), rot_from_to(orient, UP)),
        alignment,
    );
    let legal = match kind {
        AnchorKind::Prismoid => [
            quantize(rotated[0]),
            quantize(rotated[1]),
            quantize(rotated[2]),
        ],
        AnchorKind::Conoid => [rotated[0], rotated[1], quantize(rotated[2])],
        AnchorKind::Spheroid => return Ok(Some(rotated)),
    };
    if !legal.iter().all(|c| is_anchor_component(*c)) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): `align()` gives this child an anchor of {legal:?} through BOSL2's \
                 `$attach_alignment`, which a `{name}` cannot be placed by: a spin or orient that is \
                 not a multiple of 90 degrees leaves an anchor the importer cannot express, so it \
                 refuses rather than place the child at an anchor it cannot name"
            ),
        ));
    }
    Ok(Some(legal))
}

pub(crate) fn anchor_override_2d(
    spin: f64,
    pos: Pos,
    name: &str,
) -> Result<Option<[f64; 2]>, Diag> {
    let Some(alignment) = current().alignment2 else {
        return Ok(None);
    };
    let rotated = rotate2(alignment, -spin);
    if !rotated.iter().all(|c| is_anchor_component(*c)) {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): `align()` gives this child an anchor of {rotated:?} through BOSL2's \
                 `$attach_alignment`, which the importer cannot express as a 2D anchor of -1, 0 and \
                 1; it refuses rather than place the child at an anchor it cannot name"
            ),
        ));
    }
    Ok(Some(rotated))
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
        "attach" => attach(ev, args, children, pos, env),
        "position" => position(ev, args, children, pos, env),
        "align" => align(ev, args, children, pos, env),
        "attachable" => attachable(ev, args, children, pos, env),
        other => Err(Diag::eval(
            pos,
            format!("`{other}()` is not a BOSL2 attachment the importer handles"),
        )),
    }
}

struct Anchor {
    pos: [f64; 3],
    dir: [f64; 3],
    spin: f64,
}

fn parent_geom(pos: Pos, name: &str) -> Result<Geom, Diag> {
    match current().parent {
        Some(Parent::Measured(geom)) => Ok(geom),
        Some(Parent::Unmeasurable(why)) => Err(Diag::eval(
            pos,
            format!(
                "`{name}()` needs the parent shape, and the parent here is one the importer cannot \
                 measure: {why}. It refuses `{name}()` rather than place the child against a size it \
                 does not know"
            ),
        )),
        None => Err(Diag::eval(
            pos,
            format!(
                "`{name}()` is BOSL2's parent-relative placement: it reads the parent's size and \
                 anchors from `$parent_geom`, which a BOSL2 shape publishes to its own children. \
                 There is no such parent here, so the importer refuses `{name}()` rather than invent \
                 a parent to place the child against"
            ),
        )),
    }
}

pub(crate) fn parent_prismoid(pos: Pos, name: &str) -> Result<[f64; 3], Diag> {
    match parent_geom(pos, name)? {
        Geom::Prismoid { size } => Ok(size),
        _ => Err(Diag::eval(
            pos,
            format!(
                "`{name}()` places a mask on the edges of a prismoid parent (a `cuboid()`, `cube()` \
                 or `attachable(size=)`), and this parent is a curved or two-dimensional shape; the \
                 importer refuses it rather than mask edges it cannot locate"
            ),
        )),
    }
}

fn check_named(args: &EArgs, name: &str, allowed: &[&str], pos: Pos) -> Result<(), Diag> {
    for key in args.named.keys() {
        if key.starts_with('$') || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!("{name}(): `{key}` is not an argument of BOSL2's {name}()"),
        ));
    }
    Ok(())
}

fn check_positional(args: &EArgs, name: &str, max: usize, pos: Pos) -> Result<(), Diag> {
    if args.positional.len() > max {
        return Err(Diag::eval(
            pos,
            format!(
                "{name}(): got {} positional arguments; the importer reads at most {max} and refuses \
                 the rest rather than ignore them",
                args.positional.len()
            ),
        ));
    }
    Ok(())
}

fn number(value: &Value, pos: Pos, ctx: &str, name: &str) -> Result<f64, Diag> {
    value.as_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` must be a number, got {}",
                value.type_name()
            ),
        )
    })
}

fn finite(value: Option<&Value>, pos: Pos, ctx: &str, name: &str) -> Result<Option<f64>, Diag> {
    match value {
        None => Ok(None),
        Some(v) if v.is_undef() => Ok(None),
        Some(v) => {
            let n = number(v, pos, ctx, name)?;
            if n.is_finite() {
                Ok(Some(n))
            } else {
                Err(Diag::eval(
                    pos,
                    format!("{ctx}: `{name}` must be a finite number"),
                ))
            }
        }
    }
}

fn string_anchor(pos: Pos, ctx: &str, name: &str) -> Diag {
    Diag::eval(
        pos,
        format!(
            "{ctx}: `{name}` names a BOSL2 anchor by string, and the importer resolves anchors as \
             the direction vectors BOSL2's constants are (TOP, BOTTOM, LEFT, …); it refuses a named \
             anchor rather than guess which vector it is"
        ),
    )
}

fn anchor_vectors(
    value: &Value,
    two_d: bool,
    pos: Pos,
    ctx: &str,
    name: &str,
) -> Result<Vec<[f64; 3]>, Diag> {
    if value.is_undef() {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` is `undef`; the importer cannot tell which anchor it names (a \
                 variable may be misspelled or not defined), so it refuses rather than place the \
                 child somewhere else"
            ),
        ));
    }
    if value.as_str().is_some() {
        return Err(string_anchor(pos, ctx, name));
    }
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` must be an anchor vector, or a list of them, got {}",
                value.type_name()
            ),
        )
    })?;
    if items.is_empty() {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: `{name}` is an empty list, so there is no anchor to place against"),
        ));
    }
    if items.iter().all(|item| item.as_num().is_some()) {
        return Ok(vec![one_anchor(&items, two_d, pos, ctx, name)?]);
    }
    let mut out = Vec::with_capacity(items.len());
    for item in &items {
        out.push(list_anchor(item, two_d, pos, ctx, name)?);
    }
    Ok(out)
}

fn list_anchor(
    item: &Value,
    two_d: bool,
    pos: Pos,
    ctx: &str,
    name: &str,
) -> Result<[f64; 3], Diag> {
    if item.as_str().is_some() {
        return Err(string_anchor(pos, ctx, name));
    }
    let components = item.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` is a list, so every entry must be an anchor vector, got {}",
                item.type_name()
            ),
        )
    })?;
    one_anchor(&components, two_d, pos, ctx, name)
}

fn one_anchor(
    components: &[Value],
    two_d: bool,
    pos: Pos,
    ctx: &str,
    name: &str,
) -> Result<[f64; 3], Diag> {
    let mut numbers = Vec::with_capacity(components.len());
    for component in components {
        numbers.push(number(component, pos, ctx, name)?);
    }
    let vector: [f64; 3] = match numbers.len() {
        3 => [numbers[0], numbers[1], numbers[2]],
        2 if two_d => [numbers[0], numbers[1], 0.0],
        2 => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `{name}` is a 2-vector, but the parent is a 3D shape; give three \
                     components"
                ),
            ))
        }
        n => {
            return Err(Diag::eval(
                pos,
                format!("{ctx}: `{name}` has {n} components; an anchor vector has 2 or 3"),
            ))
        }
    };
    Ok(if two_d {
        let flat = force_anchor_2d(vector, pos, ctx, name)?;
        [flat[0], flat[1], 0.0]
    } else {
        vector
    })
}

fn force_anchor_2d(vector: [f64; 3], pos: Pos, ctx: &str, name: &str) -> Result<[f64; 2], Diag> {
    if vector[1] == 0.0 {
        return Ok([vector[0], vector[2]]);
    }
    if vector[2] == 0.0 {
        return Ok([vector[0], vector[1]]);
    }
    Err(Diag::eval(
        pos,
        format!(
            "{ctx}: `{name}` is {vector:?}, which BOSL2 reads as a 2D anchor only when its Y or Z \
             component is zero; the importer refuses it rather than drop a component"
        ),
    ))
}

fn children_of(
    ev: &mut Evaluator,
    children: &[Stmt],
    env: &Env,
    pos: Pos,
    name: &str,
) -> Result<Option<Shape>, Diag> {
    if children.is_empty() {
        return Err(Diag::eval(
            pos,
            format!("{name}() needs children to place; it was given none"),
        ));
    }
    Ok(shape::union_all(ev.child_shapes(children, env)?))
}

fn position(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "position", POSITION_ARGS, pos)?;
    check_positional(args, "position", 1, pos)?;
    if args.named("at").is_some() && args.named("from").is_some() {
        return Err(Diag::eval(
            pos,
            "position(): give `at` or its deprecated alias `from`, not both",
        ));
    }
    let at = args
        .named("at")
        .or_else(|| args.named("from"))
        .or_else(|| args.pos(0))
        .ok_or_else(|| {
            Diag::eval(
                pos,
                "position() needs `at`, the parent anchor to translate the children to",
            )
        })?;
    let geom = parent_geom(pos, "position")?;
    let anchors = anchor_vectors(at, geom.two_d(), pos, "position()", "at")?;
    let mut out: Option<Shape> = None;
    for anchor in anchors {
        let info = find_anchor(&geom, anchor).map_err(|e| Diag::eval(pos, e))?;
        if let Some(child) = children_of(ev, children, env, pos, "position")? {
            let placed = child.translate(info.pos);
            out = Some(match out {
                Some(previous) => previous.union(placed),
                None => placed,
            });
        }
    }
    Ok(out)
}

fn align(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "align", ALIGN_ARGS, pos)?;
    check_positional(args, "align", 2, pos)?;
    let anchor = args
        .named("anchor")
        .or_else(|| args.pos(0))
        .ok_or_else(|| {
            Diag::eval(
                pos,
                "align() needs `anchor`, the parent face to place the children on",
            )
        })?;
    let align_value = args.named("align").or_else(|| args.pos(1));
    let geom = parent_geom(pos, "align")?;
    let two_d = geom.two_d();
    let faces = anchor_vectors(anchor, two_d, pos, "align()", "anchor")?;
    let edges = match align_value {
        None => vec![[0.0, 0.0, 0.0]],
        Some(v) => anchor_vectors(v, two_d, pos, "align()", "align")?,
    };
    if args.named("inside").is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            "align(): `inside=true` places the child inside the parent and gives it BOSL2's \
             `remove` tag so a `diff()` around it subtracts rather than unions it. The importer \
             tracks no tags and refuses `diff()`, so it refuses `inside=true` rather than place a \
             child the model expects to subtract",
        ));
    }
    let inset = finite(args.named("inset"), pos, "align()", "inset")?.unwrap_or(0.0);
    let shiftout = finite(args.named("shiftout"), pos, "align()", "shiftout")?.unwrap_or(0.0);
    let overlap = match finite(args.named("overlap"), pos, "align()", "overlap")? {
        Some(n) => n,
        None => overlap_default(env, pos, "align()")?,
    };
    let factor = 1.0;
    let mut out: Option<Shape> = None;
    for face in faces {
        for edge in &edges {
            let edge = *edge;
            if !same(dot3(edge, face), 0.0) {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "align(): the alignment {edge:?} has a component parallel to the parent \
                         anchor {face:?}; BOSL2 asserts that an alignment direction cannot include \
                         a component parallel to the anchor it is aligned on"
                    ),
                ));
            }
            let face_anchor = find_anchor(&geom, face).map_err(|e| Diag::eval(pos, e))?;
            let inset_dir = if two_d {
                [-face[0], -face[1], 0.0]
            } else {
                let mut sum = [0.0; 3];
                for axis in 0..3 {
                    if edge[axis] == 0.0 {
                        continue;
                    }
                    let mut offset = face;
                    offset[axis] = edge[axis];
                    let moved = find_anchor(&geom, offset).map_err(|e| Diag::eval(pos, e))?;
                    let step = unit3(sub3(face_anchor.pos, moved.pos), CENTER);
                    sum = add3(sum, step);
                }
                sum
            };
            let corner = find_anchor(&geom, add3(face, edge)).map_err(|e| Diag::eval(pos, e))?;
            let offset = add3(
                add3(corner.pos, scale3(inset_dir, inset)),
                add3(
                    scale3(sub3(face_anchor.dir, inset_dir), shiftout),
                    scale3(face_anchor.dir, -overlap),
                ),
            );
            let alignment = sub3(edge, scale3(face, factor));
            let scope = if two_d {
                current().with_alignment2([alignment[0], alignment[1]])
            } else {
                current().with_alignment(alignment)
            };
            let placed = within(scope, || children_of(ev, children, env, pos, "align"))?;
            if let Some(child) = placed {
                let placed = child.translate(offset);
                out = Some(match out {
                    Some(previous) => previous.union(placed),
                    None => placed,
                });
            }
        }
    }
    Ok(out)
}

fn overlap_default(env: &Env, pos: Pos, ctx: &str) -> Result<f64, Diag> {
    match env.get("$overlap") {
        None => Ok(0.0),
        Some(v) if v.is_undef() => Ok(0.0),
        Some(v) => number(&v, pos, ctx, "$overlap"),
    }
}

fn attach(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "attach", ATTACH_ARGS, pos)?;
    check_positional(args, "attach", 2, pos)?;
    if args.named("parent").is_some() && args.named("from").is_some() {
        return Err(Diag::eval(
            pos,
            "attach(): give `parent` or its deprecated alias `from`, not both",
        ));
    }
    let child = args
        .named("child")
        .or_else(|| args.named("to"))
        .or_else(|| args.pos(1))
        .filter(|v| !v.is_undef());
    if child.is_some() {
        return Err(Diag::eval(
            pos,
            "attach(): the two-anchor form `attach(parent, child)` connects the child's own anchor \
             to the parent's, which replaces the child's `anchor=`, `orient=` and `spin=` with a \
             transform built from a child geometry BOSL2 declares as a 2x2x2 box. The importer \
             builds each shape from its own arguments and cannot re-anchor one it has already \
             placed, so it refuses the two-anchor form rather than place the child at an anchor it \
             cannot honour",
        ));
    }
    let parent = args
        .named("parent")
        .or_else(|| args.named("from"))
        .or_else(|| args.pos(0))
        .ok_or_else(|| {
            Diag::eval(
                pos,
                "attach() needs `parent`, the parent anchor to attach the children to",
            )
        })?;
    if args.named("norot").is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            "attach(): `norot=true` is BOSL2's deprecated \"do not rotate the child\" flag, which \
             `position()` replaces; the importer refuses it rather than rotate a child the model \
             asked to leave alone",
        ));
    }
    if args.named("align").is_some_and(|v| !v.is_undef()) {
        return Err(Diag::eval(
            pos,
            "attach(): `align=` aligns the child to an edge or corner of the attached face, which \
             needs the child anchor BOSL2 reads from `$attach_to`; BOSL2 allows it only with the \
             two-anchor form `attach(parent, child)`, which the importer refuses",
        ));
    }
    if args.named("inside").is_some_and(Value::truthy) {
        return Err(Diag::eval(
            pos,
            "attach(): `inside=true` attaches the child inside the parent for `diff()` to subtract, \
             which needs BOSL2's `remove` tag and the child anchor `$attach_to` carries; BOSL2 allows \
             it only with the two-anchor form `attach(parent, child)`, which the importer refuses",
        ));
    }
    for key in ["inset", "shiftout"] {
        if finite(args.named(key), pos, "attach()", key)?.is_some_and(|n| n != 0.0) {
            return Err(Diag::eval(
                pos,
                format!(
                    "attach(): `{key}=` shifts an aligned or inside child, which needs the child \
                     anchor BOSL2 reads from `$attach_to`; BOSL2 allows it only with the two-anchor \
                     form `attach(parent, child)`, which the importer refuses"
                ),
            ));
        }
    }
    let spin = match args.named("spin") {
        None => 0.0,
        Some(v) if v.is_undef() => 0.0,
        Some(v) if v.as_str().is_some() => return Err(Diag::eval(
            pos,
            "attach(): `spin=\"align\"` spins the child so its BACK points at the aligned edge, \
                 which needs `align=`, and the importer refuses `align=` with attach()",
        )),
        Some(v) => number(v, pos, "attach()", "spin")?,
    };
    if !spin.is_finite() {
        return Err(Diag::eval(
            pos,
            "attach(): `spin` must be a finite number of degrees",
        ));
    }
    let overlap = match finite(args.named("overlap"), pos, "attach()", "overlap")? {
        Some(n) => n,
        None => overlap_default(env, pos, "attach()")?,
    };
    let geom = parent_geom(pos, "attach")?;
    let two_d = geom.two_d();
    let anchors = anchor_vectors(parent, two_d, pos, "attach()", "parent")?;
    let reference = if two_d { BACK } else { UP };
    let mut out: Option<Shape> = None;
    for anchor in anchors {
        let info = find_anchor(&geom, anchor).map_err(|e| Diag::eval(pos, e))?;
        let spinaxis = if two_d { UP } else { info.dir };
        let rotation = mat_mul(
            mat_mul(
                rot_by_axis(spinaxis, spin),
                rot_from_to(reference, info.dir),
            ),
            rot_by_axis(reference, info.spin),
        );
        let olap = scale3(reference, -overlap);
        if let Some(child) = children_of(ev, children, env, pos, "attach")? {
            let placed = child
                .translate(olap)
                .rotate(shape::vcad_euler_from_matrix(rotation))
                .translate(info.pos);
            out = Some(match out {
                Some(previous) => previous.union(placed),
                None => placed,
            });
        }
    }
    Ok(out)
}

fn attachable(
    ev: &mut Evaluator,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    check_named(args, "attachable", ATTACHABLE_ARGS, pos)?;
    check_positional(args, "attachable", 3, pos)?;
    if children.len() != 2 {
        return Err(Diag::eval(
            pos,
            format!(
                "attachable(): BOSL2 gives it exactly two children, the shape to manage and the \
                 union of its attachment candidates; this call has {}. The importer refuses it \
                 rather than guess which child is the shape",
                children.len()
            ),
        ));
    }
    for (key, why) in [
        ("vnf", "a VNF mesh"),
        ("path", "a path of points"),
        ("region", "a region"),
        ("anchors", "extra named anchors"),
        ("override", "an anchor override function"),
        ("geom", "a ready-made geometry description"),
        ("parts", "named attachable parts"),
    ] {
        if args.named(key).is_some_and(|v| !v.is_undef()) {
            return Err(Diag::eval(
                pos,
                format!(
                    "attachable(): `{key}=` declares the parent's geometry as {why}, and the \
                     importer measures a parent only from `size=`, `r=`/`d=` with `l=`/`h=`. It \
                     refuses `{key}=` rather than publish a geometry it cannot read"
                ),
            ));
        }
    }
    for (key, allowed) in [("size2", 0.0), ("shift", 0.0)] {
        if args.named(key).is_some_and(|v| !v.is_undef()) {
            return Err(Diag::eval(
                pos,
                format!(
                    "attachable(): `{key}=` makes the parent a prismoid whose top differs from its \
                     bottom, and the importer anchors only the prismoid BOSL2 builds when `{key}` is \
                     its default ({allowed}); it refuses `{key}=` rather than place children against \
                     a sloped anchor"
                ),
            ));
        }
    }
    if let Some(axis) = args.named("axis").filter(|v| !v.is_undef()) {
        let axis = axis
            .as_vec3(false)
            .map_err(|e| Diag::eval(pos, format!("attachable(): `axis` {e}")))?;
        if !approx3(axis, UP) {
            return Err(Diag::eval(
                pos,
                format!(
                    "attachable(): `axis={axis:?}` tilts the parent's axis away from UP, and the \
                     importer measures only an upright parent; it refuses `axis=` rather than place \
                     children against anchors measured along a different axis"
                ),
            ));
        }
    }
    if args.named("cp").is_some_and(|v| {
        !v.is_undef()
            && v.as_vec3(false)
                .map(|c| !approx3(c, CENTER))
                .unwrap_or(true)
    }) {
        return Err(Diag::eval(
            pos,
            "attachable(): `cp=` moves the parent's centrepoint, which every anchor is measured \
             from; the importer refuses `cp=` rather than measure anchors from the origin",
        ));
    }
    if args.named("offset").is_some_and(|v| {
        !v.is_undef()
            && v.as_vec3(false)
                .map(|c| !approx3(c, CENTER))
                .unwrap_or(true)
    }) {
        return Err(Diag::eval(
            pos,
            "attachable(): `offset=` shifts every anchor of the parent, and the importer refuses it \
             rather than place children against unshifted anchors",
        ));
    }
    let declared_two_d = args.named("two_d").is_some_and(Value::truthy);
    let geom = attachable_geom(args, declared_two_d, pos)?;
    let two_d = geom.two_d();
    let anchor = match args.named("anchor").or_else(|| args.pos(0)) {
        None => CENTER,
        Some(v) if v.is_undef() => CENTER,
        Some(v) => anchor_vectors(v, two_d, pos, "attachable()", "anchor")?
            .first()
            .copied()
            .ok_or_else(|| Diag::eval(pos, "attachable(): `anchor` names no anchor"))?,
    };
    let spin = finite(
        args.named("spin").or_else(|| args.pos(1)),
        pos,
        "attachable()",
        "spin",
    )?
    .unwrap_or(0.0);
    let orient = match args.named("orient").or_else(|| args.pos(2)) {
        None => UP,
        Some(v) if v.is_undef() => UP,
        Some(v) => {
            let o = v
                .as_vec3(false)
                .map_err(|e| Diag::eval(pos, format!("attachable(): `orient` {e}")))?;
            if same(norm3(o), 0.0) {
                return Err(Diag::eval(
                    pos,
                    "attachable(): `orient` must be a non-zero direction",
                ));
            }
            o
        }
    };
    let info = find_anchor(&geom, anchor).map_err(|e| Diag::eval(pos, e))?;
    let children = publishing(geom, || ev.child_shapes(children, env))?;
    let Some(child) = shape::union_all(children) else {
        return Ok(None);
    };
    let mut placed = child.translate(neg3(info.pos));
    if spin != 0.0 {
        placed = placed.rotate([0.0, 0.0, spin]);
    }
    if !two_d {
        placed = super::shapes3d::orient_shape(placed, orient);
    }
    Ok(Some(placed))
}

fn attachable_geom(args: &EArgs, two_d: bool, pos: Pos) -> Result<Geom, Diag> {
    if let Some(size) = args.named("size").filter(|v| !v.is_undef()) {
        if two_d {
            let size = size
                .as_vec2(true)
                .map_err(|e| Diag::eval(pos, format!("attachable(): `size` {e}")))?;
            if size.iter().any(|c| !c.is_finite() || *c <= 0.0) {
                return Err(Diag::eval(
                    pos,
                    "attachable(): every component of a 2D `size` must be positive",
                ));
            }
            return Ok(trapezoid(size));
        }
        let size = size
            .as_vec3(true)
            .map_err(|e| Diag::eval(pos, format!("attachable(): `size` {e}")))?;
        if size.iter().any(|c| !c.is_finite() || *c <= 0.0) {
            return Err(Diag::eval(
                pos,
                "attachable(): every component of `size` must be positive; BOSL2 reads a zero \
                 component as a degenerate parent whose anchors are not the ones the importer \
                 measures",
            ));
        }
        return Ok(prismoid(size));
    }
    let r1 = radius_of(args, &["r1", "d1", "r", "d"], pos)?;
    if let Some(r1) = r1 {
        let length = finite(args.named("l"), pos, "attachable()", "l")?.or(finite(
            args.named("h"),
            pos,
            "attachable()",
            "h",
        )?);
        return match length {
            Some(length) => {
                let r2 = radius_of(args, &["r2", "d2", "r", "d"], pos)?.unwrap_or(r1);
                Ok(conoid(r1, r2, length))
            }
            None if two_d => Ok(ellipse([r1, r1])),
            None => Err(Diag::eval(
                pos,
                "attachable(): `r=` without `l=`/`h=` declares a sphere, whose anchors lie on the \
                 sphere rather than on a box the importer measures; give `l=`/`h=` for a cylinder",
            )),
        };
    }
    Err(Diag::eval(
        pos,
        "attachable() declares the parent's geometry, and this call declares none the importer can \
         read: give `size=`, or `r=`/`d=` with `l=`/`h=`",
    ))
}

fn radius_of(args: &EArgs, names: &[&str], pos: Pos) -> Result<Option<f64>, Diag> {
    for name in names {
        if let Some(value) = finite(args.named(name), pos, "attachable()", name)? {
            let radius = if name.starts_with('d') {
                value / 2.0
            } else {
                value
            };
            return Ok(Some(radius));
        }
    }
    Ok(None)
}

fn find_anchor(geom: &Geom, anchor: [f64; 3]) -> Result<Anchor, String> {
    match geom {
        Geom::Prismoid { size } => prismoid_anchor(*size, anchor),
        Geom::Conoid { r1, r2, length } => conoid_anchor(*r1, *r2, *length, anchor),
        Geom::Trapezoid { size } => trapezoid_anchor(*size, anchor),
        Geom::Ellipse { r } => ellipse_anchor(*r, anchor),
        Geom::Spheroid { r } => Ok(spheroid_anchor(*r, anchor)),
    }
}

fn prismoid_anchor(size: [f64; 3], anchor: [f64; 3]) -> Result<Anchor, String> {
    if !anchor.iter().all(|c| is_anchor_component(*c)) {
        return Err(format!(
            "a prismoid anchor has three components, each -1, 0 or 1; {anchor:?} has a component \
             BOSL2 asserts against"
        ));
    }
    let pos = [
        size[0] / 2.0 * anchor[0],
        size[1] / 2.0 * anchor[1],
        size[2] / 2.0 * anchor[2],
    ];
    let mut faces = Vec::new();
    for axis in 0..3 {
        if anchor[axis] != 0.0 {
            let mut face = [0.0; 3];
            face[axis] = anchor[axis];
            faces.push(face);
        }
    }
    let dir = match faces.len() {
        0 => UP,
        1 => unit3(faces[0], UP),
        2 => vector_bisect(faces[0], faces[1]).ok_or_else(|| {
            format!("the two faces of the edge anchor {anchor:?} are directly opposed")
        })?,
        _ => unit3(add3(add3(faces[0], faces[1]), faces[2]), UP),
    };
    let spin = if faces.len() == 2 {
        let edgedir = unit3(cross3(faces[0], faces[1]), UP);
        if same(edgedir[2], 0.0) {
            let out = unit3(cross3(UP, edgedir), UP);
            let wanted = scale3([dir[0], dir[1], 0.0], anchor[2]);
            compute_spin(
                dir,
                scale3(edgedir, if approx3(out, wanted) { 1.0 } else { -1.0 }),
            )
        } else {
            compute_spin(
                dir,
                scale3(edgedir, if dot3(edgedir, UP) > 0.0 { 1.0 } else { -1.0 }),
            )
        }
    } else {
        compute_spin(
            dir,
            if approx3(dir, DOWN) || approx3(dir, UP) {
                BACK
            } else {
                UP
            },
        )
    };
    Ok(Anchor { pos, dir, spin })
}

fn conoid_anchor(
    r1: [f64; 2],
    r2: [f64; 2],
    length: f64,
    anchor: [f64; 3],
) -> Result<Anchor, String> {
    if !same(anchor[2], anchor[2].signum()) && anchor[2] != 0.0 {
        return Err(format!(
            "the Z component of a cylinder/cone anchor must be -1, 0 or 1; {anchor:?} has {}",
            anchor[2]
        ));
    }
    let u = (anchor[2] + 1.0) / 2.0;
    let (bot_point, bot_tangent) = solve_ellipse(r1, [anchor[0], anchor[1]]);
    let (top_point, top_tangent) = solve_ellipse(r2, [anchor[0], anchor[1]]);
    let bot = [bot_point[0], bot_point[1], -length / 2.0];
    let top = [top_point[0], top_point[1], length / 2.0];
    let pos = lerp3(bot, top, u);
    let tangent = lerp2(bot_tangent, top_tangent, u);
    let normal = [-tangent[1], tangent[0]];
    let on_center = approx2([anchor[0], anchor[1]], [0.0, 0.0]);
    let sidevec = apply(
        rot_from_to(
            UP,
            if approx3(top, bot) {
                UP
            } else {
                sub3(top, bot)
            },
        ),
        [normal[0], normal[1], 0.0],
    );
    let vvec = if on_center {
        UP
    } else {
        unit3([0.0, 0.0, anchor[2]], UP)
    };
    let dir = if on_center {
        unit3(anchor, UP)
    } else if same(anchor[2], 0.0) {
        sidevec
    } else {
        unit3(scale3(add3(sidevec, vvec), 0.5), UP)
    };
    let spin = if !same(anchor[2], 0.0) && (!same(anchor[0], 0.0) || !same(anchor[1], 0.0)) {
        compute_spin(
            dir,
            apply(
                rot_from_to(UP, UP),
                scale3([tangent[0], tangent[1], 0.0], anchor[2]),
            ),
        )
    } else if same(anchor[2], 0.0) && norm3(anchor) > EPSILON {
        compute_spin(
            dir,
            if approx3(dir, DOWN) || approx3(dir, UP) {
                BACK
            } else {
                UP
            },
        )
    } else {
        let flat = [anchor[0], anchor[1]];
        if approx2(flat, [0.0, 0.0]) {
            0.0
        } else {
            flat[1].atan2(flat[0]).to_degrees() + 90.0
        }
    };
    Ok(Anchor { pos, dir, spin })
}

fn solve_ellipse(r: [f64; 2], dir: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    if approx2(dir, [0.0, 0.0]) {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let denominator = (dir[0] * dir[0] * r[1] * r[1] + dir[1] * dir[1] * r[0] * r[0]).sqrt();
    let x = r[0] * dir[0] * r[1] / denominator;
    let y = r[0] * dir[1] * r[1] / denominator;
    (
        [x, y],
        unit2([y * r[0] * r[0], -x * r[1] * r[1]], [0.0, 0.0]),
    )
}

fn trapezoid_anchor(size: [f64; 2], anchor: [f64; 3]) -> Result<Anchor, String> {
    let flat = force_anchor_2d(anchor, Pos::default(), "align()", "anchor")
        .map_err(|_| format!("{anchor:?} is not a 2D anchor"))?;
    let u = (flat[1] + 1.0) / 2.0;
    let front = [size[0] / 2.0 * flat[0], -size[1] / 2.0];
    let back = [size[0] / 2.0 * flat[0], size[1] / 2.0];
    let pos = lerp2(front, back, u);
    let side = if approx2(back, front) {
        [flat[0], 0.0, 0.0]
    } else {
        let normal = unit2([back[1] - front[1], front[0] - back[0]], [0.0, 0.0]);
        [normal[0] * flat[0], normal[1] * flat[0], 0.0]
    };
    let dir = if same(flat[1], 0.0) {
        if same(flat[0], 0.0) {
            BACK
        } else {
            side
        }
    } else if same(flat[0], 0.0) {
        [0.0, flat[1], 0.0]
    } else {
        unit3(
            scale3(add3(side, [0.0, flat[1], 0.0]), 0.5),
            [0.0, flat[1], 0.0],
        )
    };
    Ok(Anchor {
        pos: [pos[0], pos[1], 0.0],
        dir,
        spin: 0.0,
    })
}

fn ellipse_anchor(r: [f64; 2], anchor: [f64; 3]) -> Result<Anchor, String> {
    let flat = force_anchor_2d(anchor, Pos::default(), "align()", "anchor")
        .map_err(|_| format!("{anchor:?} is not a 2D anchor"))?;
    let flat = unit2(flat, [0.0, 0.0]);
    let pos = if same(flat[0], 0.0) {
        [0.0, sign_of(flat[1]) * r[1]]
    } else {
        let slope = flat[1] / flat[0];
        let x = if same(r[0].min(r[1]), 0.0) {
            0.0
        } else {
            sign_of(flat[0]) / (1.0 / (r[0] * r[0]) + slope * slope / (r[1] * r[1])).sqrt()
        };
        [x, slope * x]
    };
    let dir = if same(r[0].min(r[1]), 0.0) {
        if same(norm2(flat), 0.0) {
            BACK
        } else {
            [flat[0], flat[1], 0.0]
        }
    } else {
        unit3([r[1] / r[0] * pos[0], r[0] / r[1] * pos[1], 0.0], BACK)
    };
    Ok(Anchor {
        pos: [pos[0], pos[1], 0.0],
        dir,
        spin: 0.0,
    })
}

fn spheroid_anchor(r: f64, anchor: [f64; 3]) -> Anchor {
    let direction = unit3(anchor, CENTER);
    let pos = [r * direction[0], r * direction[1], r * direction[2]];
    Anchor {
        pos,
        dir: unit3(pos, UP),
        spin: if approx2([anchor[0], anchor[1]], [0.0, 0.0]) {
            0.0
        } else {
            anchor[1].atan2(anchor[0]).to_degrees() + 90.0
        },
    }
}

fn compute_spin(anchor_dir: [f64; 3], spin_dir: [f64; 3]) -> f64 {
    let native = apply(rot_from_to(UP, anchor_dir), BACK);
    let projected = sub3(spin_dir, scale3(anchor_dir, dot3(spin_dir, anchor_dir)));
    if norm3(projected) < EPSILON {
        return 0.0;
    }
    let angle = vector_angle(native, projected);
    let sign = if dot3(cross3(native, projected), anchor_dir) < 0.0 {
        -1.0
    } else {
        1.0
    };
    sign * angle
}

fn vector_axis(v1: [f64; 3], v2: [f64; 3]) -> [f64; 3] {
    let w1 = unit3(v1, RIGHT);
    let w2 = unit3(v2, RIGHT);
    let opposed = norm3(sub3(w1, w2)) <= 1e-6;
    let opposite = norm3(add3(w1, w2)) <= 1e-6;
    let w3 = if !opposed && !opposite {
        w2
    } else if norm3(sub3(abs3(w2), UP)) > 1e-6 {
        UP
    } else {
        RIGHT
    };
    unit3(cross3(w1, w3), RIGHT)
}

fn vector_angle(v1: [f64; 3], v2: [f64; 3]) -> f64 {
    let denominator = norm3(v1) * norm3(v2);
    if denominator < EPSILON {
        return 0.0;
    }
    (dot3(v1, v2) / denominator)
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees()
}

fn vector_bisect(v1: [f64; 3], v2: [f64; 3]) -> Option<[f64; 3]> {
    let first = unit3(v1, UP);
    let second = unit3(v2, UP);
    if approx3(first, scale3(second, -1.0)) {
        return None;
    }
    let axis = vector_axis(first, second);
    let angle = vector_angle(first, second);
    Some(unit3(apply(rot_by_axis(axis, angle / 2.0), first), UP))
}

fn rot_from_to(from: [f64; 3], to: [f64; 3]) -> [f64; 9] {
    let source = unit3(from, RIGHT);
    let target = unit3(to, RIGHT);
    if approx3(source, target) {
        return IDENTITY;
    }
    if same(source[2], 0.0) && same(target[2], 0.0) {
        return rot_by_axis(UP, theta2(target) - theta2(source));
    }
    shape::matrix_from_axis_angle(vector_axis(source, target), vector_angle(source, target))
}

fn rot_by_axis(axis: [f64; 3], angle: f64) -> [f64; 9] {
    shape::matrix_from_axis_angle(axis, angle)
}

fn apply(m: [f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

fn mat_mul(a: [f64; 9], b: [f64; 9]) -> [f64; 9] {
    let mut out = [0.0; 9];
    for row in 0..3 {
        for column in 0..3 {
            let mut total = 0.0;
            for k in 0..3 {
                total += a[row * 3 + k] * b[k * 3 + column];
            }
            out[row * 3 + column] = total;
        }
    }
    out
}

fn theta2(v: [f64; 3]) -> f64 {
    v[1].atan2(v[0]).to_degrees()
}

fn quantize(x: f64) -> f64 {
    if x.abs() < EPSILON {
        0.0
    } else {
        x.signum()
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

fn is_anchor_component(x: f64) -> bool {
    x.is_finite() && x.abs() <= 1.0 && (x - x.round()).abs() < 1e-9
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale3(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn neg3(a: [f64; 3]) -> [f64; 3] {
    [-a[0], -a[1], -a[2]]
}

fn abs3(a: [f64; 3]) -> [f64; 3] {
    [a[0].abs(), a[1].abs(), a[2].abs()]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm3(a: [f64; 3]) -> f64 {
    dot3(a, a).sqrt()
}

fn unit3(a: [f64; 3], fallback: [f64; 3]) -> [f64; 3] {
    let n = norm3(a);
    if n < EPSILON {
        fallback
    } else {
        scale3(a, 1.0 / n)
    }
}

fn lerp3(a: [f64; 3], b: [f64; 3], u: f64) -> [f64; 3] {
    add3(a, scale3(sub3(b, a), u))
}

fn lerp2(a: [f64; 2], b: [f64; 2], u: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]
}

fn norm2(a: [f64; 2]) -> f64 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

fn unit2(a: [f64; 2], fallback: [f64; 2]) -> [f64; 2] {
    let n = norm2(a);
    if n < EPSILON {
        fallback
    } else {
        [a[0] / n, a[1] / n]
    }
}

fn rotate2(a: [f64; 2], degrees: f64) -> [f64; 2] {
    let radians = degrees * PI / 180.0;
    let (sin, cos) = radians.sin_cos();
    [a[0] * cos - a[1] * sin, a[0] * sin + a[1] * cos]
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < EPSILON
}

fn approx2(a: [f64; 2], b: [f64; 2]) -> bool {
    same(a[0], b[0]) && same(a[1], b[1])
}

fn approx3(a: [f64; 3], b: [f64; 3]) -> bool {
    same(a[0], b[0]) && same(a[1], b[1]) && same(a[2], b[2])
}
