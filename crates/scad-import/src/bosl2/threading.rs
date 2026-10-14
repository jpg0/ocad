use crate::ast::{Pos, Stmt};
use crate::diag::Diag;
use crate::eval::{EArgs, Evaluator};
use crate::shape::{self, Shape};
use crate::value::{Env, Value};

const EPSILON: f64 = 1e-9;

type Mesh = (Vec<[f64; 3]>, Vec<Vec<u32>>);

const SHARED_ARGS: &[&str] = &[
    "d",
    "l",
    "pitch",
    "left_handed",
    "bevel",
    "bevel1",
    "bevel2",
    "starts",
    "internal",
    "d1",
    "d2",
    "length",
    "h",
    "height",
    "blunt_start",
    "blunt_start1",
    "blunt_start2",
    "lead_in",
    "lead_in1",
    "lead_in2",
    "lead_in_ang",
    "lead_in_ang1",
    "lead_in_ang2",
    "end_len",
    "end_len1",
    "end_len2",
    "lead_in_shape",
    "teardrop",
    "anchor",
    "spin",
    "orient",
];

const TRAPEZOID_ARGS: &[&str] = &["thread_angle", "thread_depth", "flank_angle"];

pub(crate) fn call(
    ev: &mut Evaluator,
    name: &str,
    args: &EArgs,
    children: &[Stmt],
    pos: Pos,
    env: &Env,
) -> Result<Option<Shape>, Diag> {
    let ctx = format!("{name}()");
    match name {
        "trapezoidal_threaded_rod" | "threaded_rod" => {}
        "thread_helix" => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx} sweeps a thread profile along a helix with BOSL2's `spiral_sweep()`, \
                     whose vertex array the importer does not build; `trapezoidal_threaded_rod()` \
                     and `threaded_rod()` are the threading modules it does build"
                ),
            ))
        }
        other => {
            return Err(Diag::eval(
                pos,
                format!("`{other}()` is not a threading module the importer handles"),
            ))
        }
    }

    let allowed: Vec<&str> = if name == "trapezoidal_threaded_rod" {
        SHARED_ARGS.iter().chain(TRAPEZOID_ARGS).copied().collect()
    } else {
        SHARED_ARGS.to_vec()
    };
    for key in args.named.keys() {
        if key.starts_with('$') || allowed.contains(&key.as_str()) {
            continue;
        }
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `{key}` is not an argument of {ctx}, and the importer refuses arguments it \
                 cannot honour"
            ),
        ));
    }
    if !args.positional.is_empty() {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: the importer takes every argument by name, not positionally, because \
                 BOSL2's positional order differs between the threading modules and a mis-mapped \
                 argument would silently cut the wrong thread; name `d`, `l` and `pitch`"
            ),
        ));
    }
    refuse_unsupported(args, &ctx, pos)?;

    let pitch = positive(args, "pitch", &ctx, pos)?;
    let len = length(args, &ctx, pos)?;
    let internal = flag(args, "internal", false);
    let left_handed = flag(args, "left_handed", false);
    if args.named("d").is_some() && (args.named("d1").is_some() || args.named("d2").is_some()) {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: give `d`, or `d1` and `d2` for a tapered thread, not both"),
        ));
    }
    let r1 = radius(args, "d1", &ctx, pos)?;
    let r2 = radius(args, "d2", &ctx, pos)?;
    let profile = profile(args, name, pitch, &ctx, pos)?;
    let profile = if internal {
        cut_for_internal(profile)
    } else {
        profile
    };
    let ys: Vec<f64> = profile.iter().map(|p| p[1]).collect();
    let profmin = pitch * ys.iter().copied().fold(f64::INFINITY, f64::min);
    let bevel1 = bevel(
        pick(args, "bevel1", "bevel"),
        r1,
        profmin,
        internal,
        &ctx,
        pos,
    )?;
    let bevel2 = bevel(
        pick(args, "bevel2", "bevel"),
        r2,
        profmin,
        internal,
        &ctx,
        pos,
    )?;
    let end_len = args.named("end_len").and_then(Value::as_num);
    let end_len1 = args
        .named("end_len1")
        .and_then(Value::as_num)
        .or(end_len)
        .unwrap_or(0.0);
    let end_len2 = args
        .named("end_len2")
        .and_then(Value::as_num)
        .or(end_len)
        .unwrap_or(0.0);
    let lead_in = args.named("lead_in").and_then(Value::as_num);
    let lead_in1 = args.named("lead_in1").and_then(Value::as_num).or(lead_in);
    let lead_in2 = args.named("lead_in2").and_then(Value::as_num).or(lead_in);
    let lead_in_ang = args.named("lead_in_ang").and_then(Value::as_num);
    let lead_in_ang1 = args
        .named("lead_in_ang1")
        .and_then(Value::as_num)
        .or(lead_in_ang);
    let lead_in_ang2 = args
        .named("lead_in_ang2")
        .and_then(Value::as_num)
        .or(lead_in_ang);
    if (lead_in1.is_some() && lead_in_ang1.is_some())
        || (lead_in2.is_some() && lead_in_ang2.is_some())
    {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `lead_in` gives the lead-in as a length and `lead_in_ang` as an angle, and \
                 BOSL2 refuses both at once; give one of them"
            ),
        ));
    }

    let slop = if internal {
        2.0 * special(args, env, "$slop", 0.0)
    } else {
        0.0
    };
    let sides = segs(args, env, r1.max(r2)).ceil();
    let rsc = if internal {
        1.0 / (std::f64::consts::PI / sides).cos()
    } else {
        1.0
    };

    let thread = Thread {
        sides,
        r1adj: r1 * rsc + slop,
        r2adj: r2 * rsc + slop,
        len,
        pitch,
        profile,
        internal,
        left_handed,
        bevel1,
        bevel2,
        end_len1,
        end_len2,
        lead_in1,
        lead_in2,
        lead_in_ang1,
        lead_in_ang2,
    };
    let (points, faces) = thread
        .mesh()
        .map_err(|why| Diag::eval(pos, format!("{ctx}: {why}")))?;

    let mut rod = Shape::Polyhedron { points, faces };
    if let Some(child) = shape::union_all(ev.child_shapes(children, env)?) {
        rod = rod.union(child);
    }
    Ok(Some(rod.translate(anchor_shift(args, len, &ctx, pos)?)))
}

fn refuse_unsupported(args: &EArgs, ctx: &str, pos: Pos) -> Result<(), Diag> {
    if args
        .named("teardrop")
        .is_some_and(|v| !v.is_undef() && !matches!(v, Value::Bool(false)))
    {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `teardrop` adds a printable teardrop void to the thread, which the \
                 importer does not build; give `teardrop=false` (BOSL2's default)"
            ),
        ));
    }
    for key in ["blunt_start", "blunt_start1", "blunt_start2"] {
        if args
            .named(key)
            .is_some_and(|v| !v.is_undef() && !v.truthy())
        {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `{key}=false` cuts the thread off with a bevelled clipping solid, which \
                     the importer does not build; leave it at BOSL2's default `true`"
                ),
            ));
        }
    }
    if let Some(v) = args.named("lead_in_shape").filter(|v| !v.is_undef()) {
        match v.as_str() {
            Some("default") | Some("sqrt") => {}
            other => {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "{ctx}: `lead_in_shape` must be \"default\" (BOSL2's default, also \
                         spelled \"sqrt\"), got {}; the importer builds only that lead-in curve",
                        other.unwrap_or(v.type_name())
                    ),
                ))
            }
        }
    }
    if let Some(v) = args.named("starts").filter(|v| !v.is_undef()) {
        if v.as_num() != Some(1.0) {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `starts` must be 1 (BOSL2's default), got {}; a multi-start thread is \
                     several rotated copies of the thread surface, which the importer does not \
                     build",
                    v.as_num()
                        .map_or_else(|| v.type_name().to_string(), |n| n.to_string())
                ),
            ));
        }
    }
    if let Some(v) = args.named("spin").filter(|v| !v.is_undef()) {
        if v.as_num() != Some(0.0) {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `spin` must be 0 (BOSL2's default), got {}; another spin turns the \
                     finished rod about its axis, so wrap it in `rotate()` instead",
                    v.as_num()
                        .map_or_else(|| v.type_name().to_string(), |n| n.to_string())
                ),
            ));
        }
    }
    if let Some(v) = args.named("orient").filter(|v| !v.is_undef()) {
        if v.as_vec3(false).ok() != Some([0.0, 0.0, 1.0]) {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `orient` must be UP, BOSL2's default, got {}; another orientation turns \
                     the finished rod, so wrap it in `rotate()` instead",
                    v.type_name()
                ),
            ));
        }
    }
    Ok(())
}

struct Thread {
    sides: f64,
    r1adj: f64,
    r2adj: f64,
    len: f64,
    pitch: f64,
    profile: Vec<[f64; 2]>,
    internal: bool,
    left_handed: bool,
    bevel1: f64,
    bevel2: f64,
    end_len1: f64,
    end_len2: f64,
    lead_in1: Option<f64>,
    lead_in2: Option<f64>,
    lead_in_ang1: Option<f64>,
    lead_in_ang2: Option<f64>,
}

impl Thread {
    fn mesh(&self) -> Result<Mesh, String> {
        let pitch = self.pitch;
        let len = self.len;
        let ys: Vec<f64> = self.profile.iter().map(|p| p[1]).collect();
        let extreme = if self.internal {
            ys.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        } else {
            ys.iter().copied().fold(f64::INFINITY, f64::min)
        };
        let profmin = pitch * ys.iter().copied().fold(f64::INFINITY, f64::min);
        let pmax = pitch * ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if self.r1adj + profmin <= 0.0 || self.r2adj + profmin <= 0.0 {
            return Err(
                "the thread profile is deeper than the rod's radius, which BOSL2 refuses with \
                 \"Screw profile deeper than rod radius\""
                    .to_string(),
            );
        }
        if self.bevel1.abs() + self.bevel2.abs() >= len {
            return Err(format!(
                "the bevels total {} across a rod of length {len}, which BOSL2 refuses with \
                 \"Combined bevel size exceeds length of screw\"",
                self.bevel1.abs() + self.bevel2.abs()
            ));
        }

        let len1 = -len / 2.0;
        let len2 = len / 2.0;
        let turns1 = len1 / pitch - 1.0;
        let turns2 = len2 / pitch + 1.0;
        let end_len1 = grow(self.end_len1, self.bevel1);
        let end_len2 = grow(self.end_len2, self.bevel2);
        let margin1 = if self.profile[0][1] == extreme {
            self.profile[0][0]
        } else {
            -0.5
        };
        let last = self.profile[self.profile.len() - 1];
        let margin2 = if last[1] == extreme { last[0] } else { 0.5 };
        let lead_in_default = pmax - profmin;
        let step = 360.0 / self.sides;
        let la1 = quantup(
            lead_angle(
                self.lead_in_ang1,
                self.lead_in1,
                lead_in_default,
                self.r1adj,
            ),
            step,
        );
        let la2 = quantup(
            lead_angle(
                self.lead_in_ang2,
                self.lead_in2,
                lead_in_default,
                self.r2adj,
            ),
            step,
        );
        let cut_ang1 = quantup(
            360.0 * (len1 / pitch - margin1 + end_len1 / pitch) + la1 - 360.0 * turns1,
            step,
        ) + 360.0 * turns1;
        let cut_ang2 = quantdn(
            360.0 * (len2 / pitch - margin2 - end_len2 / pitch) - la2 - 360.0 * turns1,
            step,
        ) + 360.0 * turns1;
        if cut_ang1 >= cut_ang2 {
            return Err(
                "the lead-in sections overlap, which BOSL2 refuses with \"lead in length are too \
                 long for the amount of thread: they overlap\""
                    .to_string(),
            );
        }

        let rod_clip1 = (len1 + self.bevel1.abs()) / pitch;
        let rod_clip2 = (len2 - self.bevel2.abs()) / pitch;
        let dir = if self.left_handed { -1.0 } else { 1.0 };
        let slope = (self.r2adj - self.r1adj) / len;
        let middle = (self.r1adj + self.r2adj) / 2.0;
        let map = |p: [f64; 3]| {
            let scaled = [p[0] * pitch, p[1] * pitch, p[2] * pitch];
            let moved = [scaled[1], scaled[2], scaled[0]];
            [middle + moved[0] + slope * moved[2], moved[1], moved[2]]
        };

        let steps = (turns2 - turns1).floor() as i64;
        let mut rows: Vec<Vec<[f64; 3]>> = Vec::with_capacity(self.sides as usize + 1);
        for index in 0..=(self.sides as i64) {
            let ang = 360.0 * index as f64 / self.sides;
            let dz = index as f64 / self.sides;
            let rot = |p: [f64; 3]| zrot(map(p), ang * dir);
            let mut column: Vec<[f64; 3]> = vec![[0.0, 0.0, len1]];
            if self.bevel1 != 0.0 {
                column.push(rot([len1 / pitch, extreme - self.bevel1 / pitch, 0.0]));
            }
            for i in 0..=steps {
                let turns = turns1 + i as f64;
                let tang = turns * 360.0 + ang;
                let hsc = if tang < cut_ang1 {
                    lead_in_sqrt(-EPSILON + 1.0 - (cut_ang1 - tang) / la1)
                } else if tang > cut_ang2 {
                    lead_in_sqrt(-EPSILON + 1.0 - (tang - cut_ang2) / la2)
                } else {
                    [1.0, 1.0]
                };
                for point in &self.profile {
                    let x = point[0] * hsc[0] + dz + turns;
                    let y = point[1] * hsc[1] + (1.0 - hsc[1]) * extreme;
                    column.push(rot([x.clamp(rod_clip1, rod_clip2), y, 0.0]));
                }
            }
            if self.bevel2 != 0.0 {
                column.push(rot([len2 / pitch, extreme - self.bevel2 / pitch, 0.0]));
            }
            column.push([0.0, 0.0, len2]);
            rows.push(column);
        }

        let style = if self.internal {
            Style::Concave
        } else {
            Style::Convex
        };
        Ok(vertex_array(&rows, self.left_handed, style))
    }
}

fn vertex_array(rows: &[Vec<[f64; 3]>], reverse: bool, style: Style) -> Mesh {
    let points: Vec<[f64; 3]> = rows.iter().flatten().copied().collect();
    let cols = rows[0].len();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for r in 0..rows.len() - 1 {
        for c in 0..cols - 1 {
            let i1 = r * cols + c;
            let i2 = (r + 1) * cols + c;
            let i3 = (r + 1) * cols + c + 1;
            let i4 = r * cols + c + 1;
            let mut normal = cross(sub(points[i2], points[i1]), sub(points[i3], points[i1]));
            if reverse {
                normal = neg(normal);
            }
            let above = dot(normal, points[i4]) > dot(normal, points[i1]);
            let first = match style {
                Style::Convex => above,
                Style::Concave => !above,
            };
            let quad = if first {
                [[i1, i4, i2], [i2, i4, i3]]
            } else {
                [[i1, i3, i2], [i1, i4, i3]]
            };
            for face in quad {
                let area = norm(cross(
                    sub(points[face[1]], points[face[0]]),
                    sub(points[face[2]], points[face[0]]),
                ));
                if area <= EPSILON {
                    continue;
                }
                let face: Vec<u32> = face.iter().map(|i| *i as u32).collect();
                faces.push(if reverse {
                    vec![face[2], face[1], face[0]]
                } else {
                    face
                });
            }
        }
    }
    (points, faces)
}

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Convex,
    Concave,
}

fn lead_in_sqrt(x: f64) -> [f64; 2] {
    let end = 0.05;
    if x > 1.0 {
        [1.0, 1.0]
    } else if x < 0.0 {
        [lerp(end, 1.0, 0.25), 0.0]
    } else {
        let s = (x + end * end * (1.0 - x)).sqrt();
        [lerp(s, 1.0, 0.25), s]
    }
}

fn lead_angle(user_ang: Option<f64>, lead_in: Option<f64>, dflt: f64, r: f64) -> f64 {
    match user_ang {
        Some(ang) => ang,
        None => lead_in.unwrap_or(dflt) * 360.0 / (2.0 * std::f64::consts::PI * r),
    }
}

fn grow(end_len: f64, bevel: f64) -> f64 {
    if bevel.abs() > 0.0 {
        end_len.max(bevel.abs())
    } else {
        end_len
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn quantup(x: f64, y: f64) -> f64 {
    (x / y).ceil() * y
}

fn quantdn(x: f64, y: f64) -> f64 {
    (x / y).floor() * y
}

fn profile(
    args: &EArgs,
    name: &str,
    pitch: f64,
    ctx: &str,
    pos: Pos,
) -> Result<Vec<[f64; 2]>, Diag> {
    let diameter = args.named("d").filter(|v| !v.is_undef());
    if name == "trapezoidal_threaded_rod" {
        let thread_angle = args.named("thread_angle").and_then(Value::as_num);
        let flank_angle = args.named("flank_angle").and_then(Value::as_num);
        if thread_angle.is_some() && flank_angle.is_some() {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `thread_angle` is twice `flank_angle`, and BOSL2 refuses both at once; \
                     give one of them"
                ),
            ));
        }
        let thread_angle = thread_angle
            .or(flank_angle.map(|f| 2.0 * f))
            .unwrap_or(30.0);
        if !(0.0..180.0).contains(&thread_angle) {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: `thread_angle` must be at least 0 and under 180 degrees, got \
                     {thread_angle}"
                ),
            ));
        }
        let thread_depth = match args.named("thread_depth") {
            Some(v) if !v.is_undef() => Some(v.as_num().ok_or_else(|| {
                Diag::eval(
                    pos,
                    format!(
                        "{ctx}: `thread_depth` must be a number, got {}",
                        v.type_name()
                    ),
                )
            })?),
            _ => None,
        };
        if thread_angle > 90.0 && !thread_depth.is_some_and(|d| d > 0.0) {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: a `thread_angle` over 90 degrees needs an explicit positive \
                     `thread_depth`, which BOSL2 requires too"
                ),
            ));
        }
        let depth = thread_depth.unwrap_or(pitch / 2.0);
        let pa_delta = 0.5 * depth * (thread_angle / 2.0).to_radians().tan() / pitch;
        if pa_delta > 1.0 / 4.0 {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: this `thread_angle` and `thread_depth` widen the thread root to \
                     {pa_delta} of a pitch, past the 1/4 a trapezoid allows, which BOSL2 refuses \
                     with \"Specified thread geometry is impossible\""
                ),
            ));
        }
        let rr1 = -depth / pitch;
        let z1 = 1.0 / 4.0 - pa_delta;
        let z2 = 1.0 / 4.0 + pa_delta;
        return Ok(vec![[-z2, rr1], [-z1, 0.0], [z1, 0.0], [z2, rr1]]);
    }

    let (depth, crestwidth) = match diameter {
        Some(Value::List(_)) => {
            let d = diameter
                .and_then(|v| v.as_vec3(false).ok())
                .ok_or_else(|| {
                    Diag::eval(
                        pos,
                        format!(
                            "{ctx}: `d` as a list must be a 3-vector of `[root, pitch, crest]` \
                             diameters"
                        ),
                    )
                })?;
            let crestwidth = 1.0 / 2.0 - (d[2] - d[1]) / 3.0f64.sqrt() / pitch;
            if crestwidth <= 0.0 {
                return Err(Diag::eval(
                    pos,
                    format!(
                        "{ctx}: `d=[{}, {}, {}]` at `pitch={pitch}` leaves the thread a crest \
                         {crestwidth} of a pitch wide, and BOSL2's profile then crosses itself; the \
                         importer refuses a thread whose mesh is not a manifold, so give a scalar \
                         `d` or a crest wider than the pitch diameter by less than {}",
                        d[0],
                        d[1],
                        d[2],
                        3.0f64.sqrt() / 2.0 * pitch
                    ),
                ));
            }
            ((d[2] - d[0]) / 2.0 / pitch, crestwidth)
        }
        _ => ((30.0f64.to_radians().cos()) * 5.0 / 8.0, 1.0 / 8.0),
    };
    let flank = depth / 3.0f64.sqrt() + crestwidth / 2.0;
    Ok(vec![
        [-flank, -depth],
        [-crestwidth / 2.0, 0.0],
        [crestwidth / 2.0, 0.0],
        [flank, -depth],
    ])
}

fn cut_for_internal(profile: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    let extreme = profile
        .iter()
        .map(|p| p[1])
        .fold(f64::NEG_INFINITY, f64::max);
    let crests: Vec<usize> = (0..profile.len())
        .filter(|i| profile[*i][1] == extreme)
        .collect();
    let cutpt = if crests.len() == 1 {
        profile[crests[0]][0]
    } else {
        (profile[crests[0]][0] + profile[crests[1]][0]) / 2.0
    };
    let mut out: Vec<[f64; 2]> = profile
        .iter()
        .filter(|p| p[0] >= cutpt)
        .map(|p| [p[0] - cutpt - 0.5, p[1]])
        .collect();
    out.extend(
        profile
            .iter()
            .filter(|p| p[0] < cutpt)
            .map(|p| [p[0] - cutpt + 0.5, p[1]]),
    );
    out
}

fn bevel(
    value: Option<&Value>,
    r: f64,
    profmin: f64,
    internal: bool,
    ctx: &str,
    pos: Pos,
) -> Result<f64, Diag> {
    let Some(value) = value else {
        return Ok(0.0);
    };
    let sign = if internal { -1.0 } else { 1.0 };
    let reverse = matches!(value, Value::Str(s) if &**s == "reverse");
    let size = match value {
        Value::Num(n) => *n,
        Value::Bool(false) => 0.0,
        Value::Str(s) if &**s == "reverse" => default_bevel(r, profmin, internal),
        Value::Bool(true) => default_bevel(r, profmin, internal),
        other => {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: a bevel must be a height, `true`, `false` or \"reverse\", got {}",
                    other.type_name()
                ),
            ))
        }
    };
    Ok(if reverse { -sign * size } else { sign * size })
}

fn default_bevel(r: f64, profmin: f64, internal: bool) -> f64 {
    if internal {
        r / 6.0
    } else {
        (r + profmin) / 6.0
    }
}

fn radius(args: &EArgs, name: &str, ctx: &str, pos: Pos) -> Result<f64, Diag> {
    let value = match args.named(name) {
        Some(v) if !v.is_undef() => v,
        _ => match args.named("d") {
            Some(v) if !v.is_undef() => v,
            _ => {
                return Err(Diag::eval(
                    pos,
                    format!("{ctx} needs `d`, the rod's diameter, or `d1` and `d2` for a taper"),
                ))
            }
        },
    };
    let diameter = match value {
        Value::List(_) => value.as_vec3(false).map_err(|e| {
            Diag::eval(
                pos,
                format!("{ctx}: `d` as a 3-vector is `[root, pitch, crest]` diameters: {e}"),
            )
        })?[2],
        other => other.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!(
                    "{ctx}: `{name}` must be a number, got {}",
                    other.type_name()
                ),
            )
        })?,
    };
    if !diameter.is_finite() || diameter <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: `{name}` must be a positive diameter, got {diameter}"),
        ));
    }
    Ok(diameter / 2.0)
}

fn length(args: &EArgs, ctx: &str, pos: Pos) -> Result<f64, Diag> {
    let mut found: Option<(&str, f64)> = None;
    for key in ["l", "length", "h", "height"] {
        let Some(v) = args.named(key) else { continue };
        if v.is_undef() {
            continue;
        }
        let value = v.as_num().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("{ctx}: `{key}` must be a number, got {}", v.type_name()),
            )
        })?;
        if let Some((first, _)) = found {
            return Err(Diag::eval(
                pos,
                format!(
                    "{ctx}: give the rod's length once; BOSL2 takes `l`, `length`, `h` or `height` \
                     and refuses more than one, and the importer reads both `{first}` and `{key}`"
                ),
            ));
        }
        found = Some((key, value));
    }
    let Some((key, value)) = found else {
        return Err(Diag::eval(
            pos,
            format!("{ctx} needs the rod's length as `l`, `length`, `h` or `height`"),
        ));
    };
    if !value.is_finite() || value <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: `{key}` must be a positive length, got {value}"),
        ));
    }
    Ok(value)
}

fn positive(args: &EArgs, name: &str, ctx: &str, pos: Pos) -> Result<f64, Diag> {
    let value = args
        .named(name)
        .filter(|v| !v.is_undef())
        .ok_or_else(|| Diag::eval(pos, format!("{ctx} needs `{name}`")))?;
    let number = value.as_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "{ctx}: `{name}` must be a number, got {}",
                value.type_name()
            ),
        )
    })?;
    if !number.is_finite() || number <= 0.0 {
        return Err(Diag::eval(
            pos,
            format!("{ctx}: `{name}` must be a positive number, got {number}"),
        ));
    }
    Ok(number)
}

fn flag(args: &EArgs, name: &str, dflt: bool) -> bool {
    match args.named(name) {
        Some(v) if !v.is_undef() => v.truthy(),
        _ => dflt,
    }
}

fn pick<'a>(args: &'a EArgs, name: &str, alias: &str) -> Option<&'a Value> {
    args.named(name)
        .filter(|v| !v.is_undef())
        .or_else(|| args.named(alias).filter(|v| !v.is_undef()))
}

fn anchor_shift(args: &EArgs, len: f64, ctx: &str, pos: Pos) -> Result<[f64; 3], Diag> {
    let Some(v) = args.named("anchor").filter(|v| !v.is_undef()) else {
        return Ok([0.0; 3]);
    };
    let anchor = v
        .as_vec3(false)
        .map_err(|e| Diag::eval(pos, format!("{ctx}: `anchor` {e}")))?;
    if anchor[0] != 0.0 || anchor[1] != 0.0 {
        return Err(Diag::eval(
            pos,
            format!(
                "{ctx}: `anchor` must be TOP, BOTTOM or CENTER, got {anchor:?}; another anchor \
                 moves the rod off its axis, so wrap it in `translate()` instead"
            ),
        ));
    }
    if anchor[2] == 0.0 {
        return Ok([0.0; 3]);
    }
    Ok([0.0, 0.0, -anchor[2] * len / 2.0])
}

fn segs(args: &EArgs, env: &Env, r: f64) -> f64 {
    let sides = special(args, env, "$fn", 0.0);
    if sides > 0.0 {
        return if sides > 3.0 { sides } else { 3.0 };
    }
    let radius = if r.is_finite() { r.abs() } else { 0.0 };
    (360.0 / special(args, env, "$fa", 12.0))
        .min(radius * 2.0 * std::f64::consts::PI / special(args, env, "$fs", 2.0))
        .max(5.0)
        .ceil()
}

fn special(args: &EArgs, env: &Env, name: &str, dflt: f64) -> f64 {
    args.named(name)
        .and_then(Value::as_num)
        .or_else(|| env.get(name).and_then(|v| v.as_num()))
        .unwrap_or(dflt)
}

fn zrot(p: [f64; 3], degrees: f64) -> [f64; 3] {
    let a = degrees.to_radians();
    let (s, c) = a.sin_cos();
    [p[0] * c - p[1] * s, p[0] * s + p[1] * c, p[2]]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn neg(a: [f64; 3]) -> [f64; 3] {
    [-a[0], -a[1], -a[2]]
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

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}
