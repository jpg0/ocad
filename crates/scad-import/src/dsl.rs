use crate::shape::Shape;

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
        Shape::Square { .. }
        | Shape::Circle { .. }
        | Shape::Polygon(_)
        | Shape::LinearExtrude { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express 2D shapes or extrusion; export this document as a Geometry tree instead\")",
            );
        }
        Shape::EdgeBlend { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express an edge blend, whether it rounds \
                 every edge or a chosen set of them; export this document as a Geometry tree \
                 instead\")",
            );
        }
        Shape::Hull(_)
        | Shape::Offset { .. }
        | Shape::RotateExtrude { .. }
        | Shape::Projection { .. }
        | Shape::Resize { .. }
        | Shape::Affine { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express hull, offset, revolve, projection, resize or a general transform; export this document as a Geometry tree instead\")",
            );
        }
        Shape::Polyhedron { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express a polyhedron; export this document as a Geometry tree instead\")",
            );
        }
        Shape::Sweep { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express a sweep; export this document as a Geometry tree instead\")",
            );
        }
        Shape::Loft { .. } => {
            out.push_str(
                "(failwith \"the Modelling DSL cannot express a loft between offset layers of a \
                 profile; export this document as a Geometry tree instead\")",
            );
        }
    }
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

fn num(x: f64, out: &mut String) {
    use std::fmt::Write;
    let x = if x == 0.0 { 0.0 } else { x };
    if x < 0.0 {
        let _ = write!(out, "({x:?})");
    } else {
        let _ = write!(out, "{x:?}");
    }
}
