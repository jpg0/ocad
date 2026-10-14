use crate::ast::Pos;
use crate::diag::Diag;
use crate::eval::EArgs;
use crate::shape::Shape;
use crate::value::Value;

const KNOWN_ARGS: &[&str] = &["points", "faces", "convexity"];

pub(crate) fn polyhedron(args: &EArgs, pos: Pos) -> Result<Option<Shape>, Diag> {
    reject_unknown_args(args, pos)?;
    let points = read_points(args, pos)?;
    let faces = read_faces(args, pos, points.len())?;
    read_convexity(args, pos)?;
    Ok(Some(Shape::Polyhedron { points, faces }))
}

fn reject_unknown_args(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    let mut unknown: Vec<&str> = args
        .named
        .keys()
        .map(String::as_str)
        .filter(|name| !name.starts_with('$') && !KNOWN_ARGS.contains(name))
        .collect();
    if unknown.is_empty() {
        return Ok(());
    }
    unknown.sort_unstable();
    if unknown.contains(&"triangles") {
        return Err(Diag::eval(
            pos,
            "polyhedron() `triangles=` is the pre-2014.03 spelling of `faces=`, which OpenSCAD \
             deprecates and no longer honours; the OpenSCAD importer refuses it by name rather than \
             guess whether it means a face list or the legacy `triangles=true` hint — use `faces=`",
        ));
    }
    Err(Diag::eval(
        pos,
        format!(
            "polyhedron(): `{}` is not an argument of polyhedron(), and the importer refuses \
             arguments it cannot honour",
            unknown.join("`, `")
        ),
    ))
}

fn read_points(args: &EArgs, pos: Pos) -> Result<Vec<[f64; 3]>, Diag> {
    let value = match args.get("points", 0) {
        Some(value) if !value.is_undef() => value,
        _ => return Err(Diag::eval(pos, "polyhedron() needs `points`")),
    };
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            "polyhedron(): `points` must be a list of [x, y, z] triples",
        )
    })?;
    if items.is_empty() {
        return Err(Diag::eval(pos, "polyhedron() needs at least one point"));
    }
    let mut points = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        points.push(
            item.as_vec3(false)
                .map_err(|e| Diag::eval(pos, format!("polyhedron(): point {index}: {e}")))?,
        );
    }
    Ok(points)
}

fn read_faces(args: &EArgs, pos: Pos, points: usize) -> Result<Vec<Vec<u32>>, Diag> {
    let value = match args.get("faces", 1) {
        Some(value) if !value.is_undef() => value,
        _ => return Err(Diag::eval(pos, "polyhedron() needs `faces`")),
    };
    let items = value.as_list().ok_or_else(|| {
        Diag::eval(
            pos,
            "polyhedron(): `faces` must be a list of index lists, one per face",
        )
    })?;
    if items.is_empty() {
        return Err(Diag::eval(pos, "polyhedron() needs at least one face"));
    }
    let mut faces = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let indices = item.as_list().ok_or_else(|| {
            Diag::eval(
                pos,
                format!("polyhedron(): face {index} must be a list of point indices"),
            )
        })?;
        let mut face = Vec::with_capacity(indices.len());
        for (at, value) in indices.iter().enumerate() {
            face.push(read_index(value, points, index, at, pos)?);
        }
        while face.len() > 3 && face.first() == face.last() {
            face.pop();
        }
        if face.len() < 3 {
            return Err(Diag::eval(
                pos,
                format!(
                    "polyhedron(): face {index} has {} indices; a face needs at least three",
                    face.len()
                ),
            ));
        }
        faces.push(face);
    }
    Ok(faces)
}

fn read_index(value: &Value, points: usize, face: usize, at: usize, pos: Pos) -> Result<u32, Diag> {
    let index = value.strict_num().ok_or_else(|| {
        Diag::eval(
            pos,
            format!(
                "polyhedron(): face {face} index {at} is {}; a point index must be a number",
                value.type_name()
            ),
        )
    })?;
    if !index.is_finite() || index.fract() != 0.0 {
        return Err(Diag::eval(
            pos,
            format!(
                "polyhedron(): face {face} index {at} is {index}, which is not a whole number; \
                 OpenSCAD would silently round it onto a different point"
            ),
        ));
    }
    if index < 0.0 || index >= points as f64 {
        return Err(Diag::eval(
            pos,
            format!(
                "polyhedron(): face {face} index {at} is {index}, which is out of range for the \
                 {} points given",
                points
            ),
        ));
    }
    Ok(index as u32)
}

fn read_convexity(args: &EArgs, pos: Pos) -> Result<(), Diag> {
    let value = match args.get("convexity", 2) {
        Some(value) if !value.is_undef() => value,
        _ => return Ok(()),
    };
    if value.strict_num().is_none() {
        return Err(Diag::eval(
            pos,
            "polyhedron(): `convexity` must be a number; in OpenSCAD it is only a preview hint, so \
             the importer accepts it but does not let it change the geometry",
        ));
    }
    Ok(())
}
