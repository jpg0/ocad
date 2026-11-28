use kernel_host::geometry::{
    EdgeKind, EdgeSet, LoftRim, OffsetJoin, SpineCurve, SweepCap, SweepSpine, TextAlignment,
    VerticalAlignment,
};

use crate::shape::{Profile, Shape};

pub fn to_dsl(shape: &Shape) -> String {
    let mut out = String::new();
    emit(shape, &mut out);
    out
}

fn emit(s: &Shape, out: &mut String) {
    match s {
        Shape::Cube(size) => {
            out.push_str("(cube ~size:");
            tuple3(size, out);
            out.push_str(" ~anchor:(dir [bottom; left; front]) ())");
        }
        Shape::Sphere(r) => {
            out.push_str("(sphere ~radius:");
            num(*r, out);
            out.push_str(" ())");
        }
        Shape::Cylinder { radius, height } => {
            out.push_str("(cylinder ~radius:");
            num(*radius, out);
            out.push_str(" ~height:");
            num(*height, out);
            out.push_str(" ~anchor:bottom ())");
        }
        Shape::Cone {
            radius_bottom,
            radius_top,
            height,
        } => {
            if *radius_bottom > 0.0 {
                out.push_str("(cone ~radius_bottom:");
                num(*radius_bottom, out);
                out.push_str(" ~radius_top:");
                num(*radius_top, out);
                out.push_str(" ~height:");
                num(*height, out);
                out.push_str(" ~anchor:bottom ())");
            } else {
                out.push_str("(translate ~by:(v 0. 0. ");
                num(*height, out);
                out.push_str(") (rotate ~angles:(v 180. 0. 0.) (cone ~radius_bottom:");
                num(*radius_top, out);
                out.push_str(" ~radius_top:0. ~height:");
                num(*height, out);
                out.push_str(" ~anchor:bottom ())))");
            }
        }
        Shape::Torus {
            major_radius,
            minor_radius,
        } => {
            out.push_str("(torus ~major_radius:");
            num(*major_radius, out);
            out.push_str(" ~minor_radius:");
            num(*minor_radius, out);
            out.push_str(" ())");
        }
        Shape::Union(a, c) => {
            out.push('(');
            emit(a, out);
            out.push_str(" ++ ");
            emit(c, out);
            out.push(')');
        }
        Shape::Difference(a, c) => {
            out.push('(');
            emit(a, out);
            out.push_str(" -- ");
            emit(c, out);
            out.push(')');
        }
        Shape::Intersection(a, c) => {
            out.push_str("(intersect ");
            emit(a, out);
            out.push(' ');
            emit(c, out);
            out.push(')');
        }
        Shape::Translate(by, c) => {
            out.push_str("(translate ~by:");
            tuple3(by, out);
            out.push(' ');
            emit(c, out);
            out.push(')');
        }
        Shape::Rotate(angles, c) => {
            out.push_str("(rotate ~angles:");
            tuple3(angles, out);
            out.push(' ');
            emit(c, out);
            out.push(')');
        }
        Shape::Scale(by, c) => {
            out.push_str("(scale ~by:");
            tuple3(by, out);
            out.push(' ');
            emit(c, out);
            out.push(')');
        }
        Shape::Mirror {
            origin,
            normal,
            child,
        } => {
            out.push_str("(mirror ~origin:");
            tuple3(origin, out);
            out.push_str(" ~normal:");
            tuple3(normal, out);
            out.push(' ');
            emit(child, out);
            out.push(')');
        }
        Shape::Square { size, center } => {
            out.push_str("(square ~size:");
            tuple2(size, out);
            if !*center {
                out.push_str(" ~anchor:(dir [left; front])");
            }
            out.push_str(" ())");
        }
        Shape::Circle { radius, segments } => {
            out.push_str("(circle ~radius:");
            num(*radius, out);
            out.push_str(&format!(" ~segments:{segments} ())"));
        }
        Shape::Polygon(points) => {
            out.push_str("(polygon ");
            list2(points, out);
            out.push(')');
        }
        Shape::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            if *twist == 0.0 && *scale == [1.0, 1.0] && *slices == 0 {
                if let Shape::Text2D {
                    text,
                    font,
                    size,
                    alignment,
                    vertical_alignment,
                } = child.as_ref()
                {
                    if *alignment == TextAlignment::Left
                        && *vertical_alignment == VerticalAlignment::Bottom
                    {
                        text3d(text, font, *size, *height, *center, out);
                        return;
                    }
                }
            }
            out.push_str("(linear_extrude ~height:");
            num(*height, out);
            out.push_str(&format!(" ~center:{center} ~twist:"));
            num(*twist, out);
            out.push_str(" ~scale:");
            tuple2(scale, out);
            out.push_str(&format!(" ~slices:{slices} "));
            emit(child, out);
            out.push(')');
        }
        Shape::Text2D {
            text,
            font,
            size,
            alignment,
            vertical_alignment,
        } => {
            if *alignment != TextAlignment::Left {
                let halign = match alignment {
                    TextAlignment::Center => "center",
                    TextAlignment::Right => "right",
                    TextAlignment::Left => "left",
                };
                let message = format!(
                    "the Modelling DSL lays text out left-aligned only, so it cannot express \
                     halign \"{halign}\" here; the Geometry tree keeps it, so render this document \
                     as a tree rather than as a Model"
                );
                out.push_str("(failwith ");
                str_lit(&message, out);
                out.push(')');
                return;
            }
            if *vertical_alignment != VerticalAlignment::Bottom {
                let valign = match vertical_alignment {
                    VerticalAlignment::Center => "center",
                    VerticalAlignment::Top => "top",
                    VerticalAlignment::TopFirstLine => "baseline",
                    VerticalAlignment::Bottom => "bottom",
                };
                let message = format!(
                    "the Modelling DSL places text on one vertical frame only, so it cannot express \
                     valign \"{valign}\" here; the Geometry tree keeps it, so render this document \
                     as a tree rather than as a Model"
                );
                out.push_str("(failwith ");
                str_lit(&message, out);
                out.push(')');
                return;
            }
            text2d(text, font, *size, out);
        }
        Shape::EdgeBlend {
            child,
            treatments,
            trimcorners,
        } => {
            out.push_str(&format!(
                "(edge_blend ~trimcorners:{trimcorners} ~treatments:["
            ));
            for (i, treatment) in treatments.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                out.push('(');
                out.push_str(match treatment.kind {
                    EdgeKind::Fillet => "fillet",
                    EdgeKind::Chamfer => "chamfer",
                });
                out.push_str(" ~size:");
                num(treatment.size, out);
                out.push(' ');
                edge_set(treatment.edges, out);
                out.push(')');
            }
            out.push_str("] ");
            emit(child, out);
            out.push(')');
        }
        Shape::Hull(child) => {
            out.push_str("(hull ");
            emit(child, out);
            out.push(')');
        }
        Shape::Offset {
            child,
            delta,
            segments,
            join,
        } => {
            out.push_str("(offset ~delta:");
            num(*delta, out);
            out.push_str(&format!(
                " ~segments:{segments} ~join:{} ",
                match join {
                    OffsetJoin::Round => "Round",
                    OffsetJoin::Sharp => "Sharp",
                    OffsetJoin::Chamfer => "Chamfer",
                }
            ));
            emit(child, out);
            out.push(')');
        }
        Shape::RotateExtrude {
            child,
            angle,
            segments,
        } => {
            out.push_str("(rotate_extrude ~angle:");
            num(*angle, out);
            out.push_str(&format!(" ~segments:{segments} "));
            emit(child, out);
            out.push(')');
        }
        Shape::Projection { child, cut } => {
            out.push_str(&format!("(projection ~cut:{cut} "));
            emit(child, out);
            out.push(')');
        }
        Shape::Resize { child, size, auto } => {
            out.push_str("(resize ~size:");
            tuple3(size, out);
            out.push_str(&format!(" ~auto:({}, {}, {}) ", auto[0], auto[1], auto[2]));
            emit(child, out);
            out.push(')');
        }
        Shape::Affine { child, matrix } => {
            out.push_str("(multmatrix [");
            for (i, value) in matrix.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                num(*value, out);
            }
            out.push_str("] ");
            emit(child, out);
            out.push(')');
        }
        Shape::Polyhedron { points, faces } => {
            out.push_str("(polyhedron ~points:[");
            for (i, point) in points.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                tuple3(point, out);
            }
            out.push_str("] ~faces:[");
            for (i, face) in faces.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                let indices: Vec<String> = face.iter().map(u32::to_string).collect();
                out.push_str(&format!("[{}]", indices.join("; ")));
            }
            out.push_str("] ())");
        }
        Shape::Sweep {
            profile,
            spine,
            closed,
            caps,
        } => {
            out.push_str("(sweep ~profile:");
            emit_profile(profile, out);
            out.push_str(" ~spine:");
            match spine {
                SweepSpine::Points(points) => {
                    out.push_str("(Spine_points [");
                    for (i, point) in points.iter().enumerate() {
                        if i > 0 {
                            out.push_str("; ");
                        }
                        tuple3(point, out);
                    }
                    out.push_str("])");
                }
                SweepSpine::Curve(SpineCurve::Polyline { points }) => {
                    out.push_str("(Spine_polyline [");
                    for (i, point) in points.iter().enumerate() {
                        if i > 0 {
                            out.push_str("; ");
                        }
                        tuple3(point, out);
                    }
                    out.push_str("])");
                }
                SweepSpine::Curve(SpineCurve::BSpline { points }) => {
                    out.push_str("(Spine_bspline [");
                    for (i, point) in points.iter().enumerate() {
                        if i > 0 {
                            out.push_str("; ");
                        }
                        tuple3(point, out);
                    }
                    out.push_str("])");
                }
                SweepSpine::Curve(SpineCurve::Arc { start, mid, end }) => {
                    out.push_str("(Spine_arc { start = ");
                    tuple3(start, out);
                    out.push_str("; mid = ");
                    tuple3(mid, out);
                    out.push_str("; end_ = ");
                    tuple3(end, out);
                    out.push_str(" })");
                }
                SweepSpine::Curve(SpineCurve::Circle {
                    center,
                    normal,
                    radius,
                }) => {
                    out.push_str("(Spine_circle { center = ");
                    tuple3(center, out);
                    out.push_str("; normal = ");
                    tuple3(normal, out);
                    out.push_str("; radius = ");
                    num(*radius, out);
                    out.push_str(" })");
                }
            }
            out.push_str(&format!(" ~closed:{closed} ~caps:"));
            match caps {
                SweepCap::None => out.push_str("No_caps"),
                SweepCap::Flat => out.push_str("Flat_caps"),
                SweepCap::Rounded(radius) => {
                    out.push_str("(Rounded_caps ");
                    num(*radius, out);
                    out.push(')');
                }
            }
            out.push_str(" ())");
        }
        Shape::Loft {
            profile,
            layers,
            join,
            caps,
            smooth,
            bottom,
            top,
        } => {
            out.push_str("(loft ");
            if *smooth {
                out.push_str("~smooth:true ");
            }
            if let Some(rim) = bottom {
                out.push_str("~bottom:");
                emit_rim(*rim, out);
                out.push(' ');
            }
            if let Some(rim) = top {
                out.push_str("~top:");
                emit_rim(*rim, out);
                out.push(' ');
            }
            out.push_str("~profile:");
            emit_profile(profile, out);
            out.push_str(" ~layers:[");
            for (i, layer) in layers.iter().enumerate() {
                if i > 0 {
                    out.push_str("; ");
                }
                tuple2(&[layer.delta, layer.z], out);
            }
            out.push_str(&format!(
                "] ~join:{} ~caps:{caps} ())",
                match join {
                    OffsetJoin::Round => "Round",
                    OffsetJoin::Sharp => "Sharp",
                    OffsetJoin::Chamfer => "Chamfer",
                }
            ));
        }
    }
}

fn emit_profile(profile: &Profile, out: &mut String) {
    match profile {
        Profile::Points(points) => {
            out.push_str("(Profile_points ");
            list2(points, out);
            out.push(')');
        }
        Profile::Shape(shape) => {
            out.push_str("(Profile_shape ");
            emit(shape, out);
            out.push(')');
        }
    }
}

fn emit_rim(rim: LoftRim, out: &mut String) {
    match rim {
        LoftRim::Fillet { radius } => {
            out.push_str("(Loft_fillet ");
            num(radius, out);
            out.push(')');
        }
        LoftRim::Chamfer { width, height } => {
            out.push_str("(Loft_chamfer { width = ");
            num(width, out);
            out.push_str("; height = ");
            num(height, out);
            out.push_str(" })");
        }
    }
}

fn edge_set(edges: EdgeSet, out: &mut String) {
    if edges.is_all() {
        out.push_str("all_edges");
        return;
    }
    out.push_str("(edges_of_list [");
    let mut first = true;
    for axis in 0..3 {
        for index in 0..4 {
            if edges.get(axis, index) {
                if !first {
                    out.push_str("; ");
                }
                first = false;
                out.push_str(&format!("({axis}, {index})"));
            }
        }
    }
    out.push_str("])");
}

fn list2(points: &[[f64; 2]], out: &mut String) {
    out.push('[');
    for (i, point) in points.iter().enumerate() {
        if i > 0 {
            out.push_str("; ");
        }
        tuple2(point, out);
    }
    out.push(']');
}

fn tuple2(v: &[f64; 2], out: &mut String) {
    out.push('(');
    num(v[0], out);
    out.push_str(", ");
    num(v[1], out);
    out.push(')');
}

fn tuple3(v: &[f64; 3], out: &mut String) {
    out.push_str("(v ");
    num(v[0], out);
    out.push(' ');
    num(v[1], out);
    out.push(' ');
    num(v[2], out);
    out.push(')');
}

fn text2d(text: &str, font: &str, size: f64, out: &mut String) {
    out.push_str("(text ~font:");
    str_lit(font, out);
    out.push_str(" ~text:");
    str_lit(text, out);
    out.push_str(" ~anchor:(dir [left; front]) ~size:");
    num(size, out);
    out.push_str(" ())");
}

fn text3d(text: &str, font: &str, size: f64, height: f64, center: bool, out: &mut String) {
    out.push_str("(text3d ~font:");
    str_lit(font, out);
    out.push_str(" ~text:");
    str_lit(text, out);
    out.push_str(&format!(" ~center:{center} ~anchor:"));
    if center {
        out.push_str("(dir [left; front])");
    } else {
        out.push_str("(dir [left; front; bottom])");
    }
    out.push_str(" ~size:");
    num(size, out);
    out.push_str(" ~height:");
    num(height, out);
    out.push_str(" ())");
}

fn str_lit(s: &str, out: &mut String) {
    use std::fmt::Write;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(out, "\\{:03}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn num(x: f64, out: &mut String) {
    use std::fmt::Write;
    let x = if x == 0.0 { 0.0 } else { x };
    if x < 0.0 {
        let _ = write!(out, "({x:?})");
    } else {
        let _ = write!(out, "{x:?}");
    }
}
