use anyhow::{anyhow, bail, Context, Result};
use opencascade_sys as ffi;
use std::collections::HashMap;

use crate::geometry::{Mesh, NodeId, Op, Profile2D, Tessellation, Tree};
use crate::kernel::{Degradation, Evaluation, Fidelity, Kernel};

mod affine;
mod edge_blend;
mod extrude;
mod hull;
mod loft;
mod offset;
mod polyhedron;
mod projection;
mod resize;
mod revolve;
mod sketch;
mod step;
mod sweep;
pub(crate) mod text;
#[cfg(test)]
mod text_bridge_tests;

pub(crate) type Shape = cxx::UniquePtr<ffi::topo_ds::TopoDS_Shape>;

#[derive(Default)]
struct Eval {
    memo: HashMap<NodeId, Shape>,
    parts: HashMap<NodeId, Option<SolidParts>>,
    degradations: Vec<Degradation>,
}

pub struct Occt;

static INIT_PARALLEL: std::sync::Once = std::sync::Once::new();

impl Kernel for Occt {
    fn realize(&self, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation> {
        INIT_PARALLEL.call_once(|| {
            ffi::bop_algo::BOPAlgo_Options_SetParallelMode(true);
        });
        let mut state = Eval::default();
        let shape = eval(tree, tree.root, &mut state)?;
        let mesh = mesh_shape(&shape, tessellation.deg)?;
        Ok(Evaluation {
            mesh,
            fidelity: Fidelity::Analytic,
            why_not_brep: None,
            degradations: state.degradations,
        })
    }
}

pub(crate) fn clone_shape(shape: &ffi::topo_ds::TopoDS_Shape) -> Shape {
    ffi::topo_ds::TopoDS_Shape_to_owned(shape)
}

fn eval(tree: &Tree, id: NodeId, state: &mut Eval) -> Result<Shape> {
    if let Some(shape) = state.memo.get(&id) {
        return Ok(clone_shape(shape));
    }
    let op = tree
        .nodes
        .get(&id)
        .with_context(|| format!("node {id} is referenced but not defined"))?;

    let shape = match op {
        Op::Cube { size } => cube(*size),
        Op::Cylinder { radius, height, .. } => cylinder(*radius, *height),
        Op::Sphere { radius, .. } => sphere(*radius),
        Op::Cone {
            radius_bottom,
            radius_top,
            height,
            ..
        } => cone(*radius_bottom, *radius_top, *height),
        Op::Torus {
            major_radius,
            minor_radius,
            ..
        } => torus(*major_radius, *minor_radius),
        Op::Union { left, right } => boolean(tree, id, *left, *right, Bool::Union, state)?,
        Op::Difference { .. } => difference_chain(tree, id, state)?,
        Op::Intersection { left, right } => {
            boolean(tree, id, *left, *right, Bool::Intersection, state)?
        }
        Op::Translate { child, offset } => {
            let inner = eval(tree, *child, state)?;
            translated(&inner, *offset)
        }
        Op::Rotate { child, angles } => {
            let inner = eval(tree, *child, state)?;
            rotated(&inner, *angles)
        }
        Op::Scale { child, factor } => {
            let inner = eval(tree, *child, state)?;
            scaled(&inner, *factor)
        }
        Op::Mirror {
            child,
            plane_origin,
            plane_normal,
        } => {
            let inner = eval(tree, *child, state)?;
            mirrored(&inner, *plane_origin, *plane_normal)?
        }
        Op::Square { size, center } => sketch::square(*size, *center)?,
        Op::Circle { radius, segments } => sketch::circle(*radius, *segments)?,
        Op::Polygon { points } => sketch::polygon(points)?,
        Op::Text2D {
            origin,
            x_dir,
            y_dir,
            text: label,
            font,
            height,
            letter_spacing,
            line_spacing,
            alignment,
            vertical_alignment,
        } => text::text_2d(
            text::Frame {
                origin: *origin,
                x_dir: *x_dir,
                y_dir: *y_dir,
            },
            label,
            font,
            *height,
            text::Layout {
                letter_spacing: *letter_spacing,
                line_spacing: *line_spacing,
                horizontal: *alignment,
                vertical: *vertical_alignment,
            },
        )?,
        Op::LinearExtrude {
            child,
            height,
            center,
            twist,
            scale,
            slices,
        } => {
            let inner = eval(tree, *child, state)?;
            extrude::linear_extrude(&inner, *height, *center, *twist, *scale, *slices)?
        }
        Op::RotateExtrude {
            child,
            angle,
            segments,
        } => {
            let inner = eval(tree, *child, state)?;
            revolve::rotate_extrude(&inner, *angle, *segments)?
        }
        Op::Offset {
            child,
            delta,
            segments,
            join,
        } => {
            let inner = eval(tree, *child, state)?;
            offset::offset_2d(&inner, *delta, *segments, *join)?
        }
        Op::Resize { child, size, auto } => {
            let inner = eval(tree, *child, state)?;
            resize::resize(&inner, *size, *auto)?
        }
        Op::Projection { child, cut } => {
            let inner = eval(tree, *child, state)?;
            projection::projection(&inner, *cut)?
        }
        Op::Hull { child } => {
            let inner = eval(tree, *child, state)?;
            hull::hull(&inner)?
        }
        Op::EdgeBlend {
            child,
            treatments,
            trimcorners,
        } => {
            let inner = eval(tree, *child, state)?;
            edge_blend::edge_blend(&inner, treatments, *trimcorners)?
        }
        Op::Affine { child, matrix } => {
            let inner = eval(tree, *child, state)?;
            affine::affine(&inner, *matrix)?
        }
        Op::Sweep {
            profile,
            spine,
            closed,
            caps,
        } => {
            let profile_shape = match profile {
                Profile2D::Points(_) => None,
                Profile2D::Node(child) => Some(eval(tree, *child, state)?),
            };
            sweep::sweep(profile, profile_shape.as_deref(), spine, *closed, *caps)?
        }
        Op::Loft {
            profile,
            layers,
            join,
            caps,
            smooth,
            bottom,
            top,
        } => {
            let profile_shape = match profile {
                Profile2D::Points(_) => None,
                Profile2D::Node(child) => Some(eval(tree, *child, state)?),
            };
            loft::loft(
                profile,
                profile_shape.as_deref(),
                layers,
                *join,
                *caps,
                *smooth,
                *bottom,
                *top,
            )?
        }
        Op::Polyhedron { points, faces } => polyhedron::polyhedron(points, faces)?,
        Op::StepImport { path } => step::read_step(path)?,
    };
    state.memo.insert(id, clone_shape(&shape));
    Ok(shape)
}

#[derive(Clone, Copy)]
enum Bool {
    Union,
    Difference,
    Intersection,
}

impl Bool {
    fn name(self) -> &'static str {
        match self {
            Bool::Union => "union",
            Bool::Difference => "difference",
            Bool::Intersection => "intersection",
        }
    }
}

type BBox = ([f64; 3], [f64; 3]);
type SolidParts = Vec<(Shape, BBox)>;

fn boxes_overlap(a: BBox, b: BBox) -> bool {
    const MARGIN: f64 = 1e-4;
    a.0[0] - MARGIN <= b.1[0]
        && b.0[0] - MARGIN <= a.1[0]
        && a.0[1] - MARGIN <= b.1[1]
        && b.0[1] - MARGIN <= a.1[1]
        && a.0[2] - MARGIN <= b.1[2]
        && b.0[2] - MARGIN <= a.1[2]
}

fn has_solid(shape: &ffi::topo_ds::TopoDS_Shape) -> bool {
    ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_SOLID).More()
}

fn solids_of(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<Shape> {
    let mut solids = Vec::new();
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_SOLID);
    while explorer.More() {
        solids.push(clone_shape(explorer.Current()));
        explorer.pin_mut().Next();
    }
    solids
}

fn solid_parts(shape: &ffi::topo_ds::TopoDS_Shape) -> Option<SolidParts> {
    let solids = solids_of(shape);
    if solids.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(solids.len());
    for solid in solids {
        let bbox = bounding_box(&solid)?;
        parts.push((solid, bbox));
    }
    Some(parts)
}

fn clone_parts(parts: &Option<SolidParts>) -> Option<SolidParts> {
    parts.as_ref().map(|list| {
        list.iter()
            .map(|(solid, bbox)| (clone_shape(solid), *bbox))
            .collect()
    })
}

fn node_parts(
    id: NodeId,
    shape: &ffi::topo_ds::TopoDS_Shape,
    state: &mut Eval,
) -> Option<SolidParts> {
    if let Some(cached) = state.parts.get(&id) {
        return clone_parts(cached);
    }
    let computed = solid_parts(shape);
    state.parts.insert(id, clone_parts(&computed));
    computed
}

fn compound_of(shapes: &[Shape]) -> Shape {
    if shapes.len() == 1 {
        return clone_shape(&shapes[0]);
    }
    let builder = ffi::b_rep::BRep_Builder_new();
    let builder = ffi::b_rep::BRep_Builder_upcast_to_topods_builder(&builder);
    let mut compound = ffi::topo_ds::TopoDS_Compound_new();
    builder.MakeCompound(compound.pin_mut());
    let mut compound = ffi::topo_ds::TopoDS_Compound_as_shape(compound);
    for shape in shapes {
        builder.Add(compound.pin_mut(), shape);
    }
    compound
}

fn difference_chain(tree: &Tree, id: NodeId, state: &mut Eval) -> Result<Shape> {
    let mut tools = Vec::new();
    let mut curr = id;
    while let Some(Op::Difference { left, right }) = tree.nodes.get(&curr) {
        tools.push((curr, *left, *right));
        if state.memo.contains_key(left) {
            curr = *left;
            break;
        }
        curr = *left;
    }
    tools.reverse();
    let mut current = eval(tree, curr, state)?;
    let mut current_parts = node_parts(curr, &current, state);
    let mut index = 0;
    while index < tools.len() {
        let (_node_id, left, right) = tools[index];
        let tool = eval(tree, right, state)?;
        if let Some(first_parts) = node_parts(right, &tool, state) {
            let mut batch_parts = first_parts;
            let mut end = index + 1;
            while end < tools.len() {
                let next_right = tools[end].2;
                let next_tool = eval(tree, next_right, state)?;
                let Some(next_parts) = node_parts(next_right, &next_tool, state) else {
                    break;
                };
                let disjoint = next_parts.iter().all(|(_, nb)| {
                    batch_parts
                        .iter()
                        .all(|(_, eb)| !boxes_overlap(*nb, *eb))
                });
                if !disjoint {
                    break;
                }
                batch_parts.extend(next_parts);
                end += 1;
            }
            let batch_shapes: Vec<Shape> =
                batch_parts.iter().map(|(s, _)| clone_shape(s)).collect();
            let combined_tool = compound_of(&batch_shapes);
            let (next_shape, next_parts) = boolean_shapes(
                &current,
                current_parts,
                &combined_tool,
                Some(batch_parts),
                Bool::Difference,
                left,
                tools[end - 1].2,
                state,
            )?;
            current = next_shape;
            current_parts = next_parts;
            index = end;
        } else {
            let (next_shape, next_parts) = boolean_shapes(
                &current,
                current_parts,
                &tool,
                None,
                Bool::Difference,
                left,
                right,
                state,
            )?;
            current = next_shape;
            current_parts = next_parts;
            index += 1;
        }
    }
    state.parts.insert(id, current_parts);
    Ok(current)
}

fn boolean(
    tree: &Tree,
    id: NodeId,
    left: NodeId,
    right: NodeId,
    op: Bool,
    state: &mut Eval,
) -> Result<Shape> {
    let a = eval(tree, left, state)?;
    let a_parts = node_parts(left, &a, state);
    let b = eval(tree, right, state)?;
    let b_parts = node_parts(right, &b, state);
    let (shape, parts) = boolean_shapes(&a, a_parts, &b, b_parts, op, left, right, state)?;
    state.parts.insert(id, parts);
    Ok(shape)
}

#[allow(clippy::too_many_arguments)]
fn boolean_shapes(
    a: &ffi::topo_ds::TopoDS_Shape,
    a_parts: Option<SolidParts>,
    b: &ffi::topo_ds::TopoDS_Shape,
    b_parts: Option<SolidParts>,
    op: Bool,
    left: NodeId,
    right: NodeId,
    state: &mut Eval,
) -> Result<(Shape, Option<SolidParts>)> {
    if let (Some(a_parts), Some(b_parts)) = (a_parts, b_parts) {
        let mut a_active = Vec::new();
        let mut a_disjoint = Vec::new();
        for (solid, box_a) in &a_parts {
            if b_parts
                .iter()
                .any(|(_, box_b)| boxes_overlap(*box_a, *box_b))
            {
                a_active.push(clone_shape(solid));
            } else {
                a_disjoint.push((clone_shape(solid), *box_a));
            }
        }
        let mut b_active = Vec::new();
        let mut b_disjoint = Vec::new();
        for (solid, box_b) in &b_parts {
            if a_parts
                .iter()
                .any(|(_, box_a)| boxes_overlap(*box_a, *box_b))
            {
                b_active.push(clone_shape(solid));
            } else {
                b_disjoint.push((clone_shape(solid), *box_b));
            }
        }
        if a_active.is_empty() {
            return match op {
                Bool::Union => {
                    let mut all_parts = a_disjoint;
                    all_parts.extend(b_disjoint);
                    let shapes: Vec<Shape> =
                        all_parts.iter().map(|(s, _)| clone_shape(s)).collect();
                    Ok((compound_of(&shapes), Some(all_parts)))
                }
                Bool::Difference => Ok((clone_shape(a), Some(a_disjoint))),
                Bool::Intersection => {
                    let name = op.name();
                    state.degradations.push(Degradation {
                        op: name.to_string(),
                        node: Some(format!("{left}/{right}")),
                        kind: "empty-boolean".to_string(),
                        wrong_geometry: false,
                        message: format!(
                            "OCCT {name} of nodes {left} and {right} produced an empty shape with no faces: \
                             the operands do not overlap there, so it contributes nothing to the Model"
                        ),
                    });
                    Ok((compound_of(&[]), None))
                }
            };
        }
        if !a_disjoint.is_empty() || !b_disjoint.is_empty() {
            let a_sub = compound_of(&a_active);
            let b_sub = compound_of(&b_active);
            let active = raw_boolean(&a_sub, &b_sub, op, left, right, state)?;
            let active_parts = solid_parts(&active).unwrap_or_default();
            return match op {
                Bool::Union => {
                    let mut all_parts = a_disjoint;
                    all_parts.extend(active_parts);
                    all_parts.extend(b_disjoint);
                    let shapes: Vec<Shape> =
                        all_parts.iter().map(|(s, _)| clone_shape(s)).collect();
                    Ok((compound_of(&shapes), Some(all_parts)))
                }
                Bool::Difference => {
                    let mut all_parts = a_disjoint;
                    all_parts.extend(active_parts);
                    let shapes: Vec<Shape> =
                        all_parts.iter().map(|(s, _)| clone_shape(s)).collect();
                    Ok((compound_of(&shapes), Some(all_parts)))
                }
                Bool::Intersection => Ok((active, Some(active_parts))),
            };
        }
    }
    let shape = raw_boolean(a, b, op, left, right, state)?;
    let parts = solid_parts(&shape);
    Ok((shape, parts))
}

fn raw_boolean(
    a: &ffi::topo_ds::TopoDS_Shape,
    b: &ffi::topo_ds::TopoDS_Shape,
    op: Bool,
    left: NodeId,
    right: NodeId,
    state: &mut Eval,
) -> Result<Shape> {
    let name = op.name();
    let shape = match op {
        Bool::Union => {
            let mut fused = ffi::b_rep_algo_api::BRepAlgoAPI_Fuse_new(a, b);
            if !fused.IsDone() {
                bail!("OCCT {name} of nodes {left} and {right} failed");
            }
            clone_shape(fused.pin_mut().Shape())
        }
        Bool::Difference => {
            let mut cut = ffi::b_rep_algo_api::BRepAlgoAPI_Cut_new(a, b);
            if !cut.IsDone() {
                bail!("OCCT {name} of nodes {left} and {right} failed");
            }
            clone_shape(cut.pin_mut().Shape())
        }
        Bool::Intersection => {
            let mut common = ffi::b_rep_algo_api::BRepAlgoAPI_Common_new(a, b);
            if !common.IsDone() {
                bail!("OCCT {name} of nodes {left} and {right} failed");
            }
            clone_shape(common.pin_mut().Shape())
        }
    };
    if face_count(&shape) == 0 {
        if !matches!(op, Bool::Intersection) {
            bail!("OCCT {name} of nodes {left} and {right} produced an empty shape with no faces");
        }
        state.degradations.push(Degradation {
            op: name.to_string(),
            node: Some(format!("{left}/{right}")),
            kind: "empty-boolean".to_string(),
            wrong_geometry: false,
            message: format!(
                "OCCT {name} of nodes {left} and {right} produced an empty shape with no faces: \
                 the operands do not overlap there, so it contributes nothing to the Model"
            ),
        });
    }
    validate_union_result(op, a, b, &shape, name, left, right)?;
    Ok(unify_coplanar_result(shape))
}

fn validate_union_result(
    op: Bool,
    a: &ffi::topo_ds::TopoDS_Shape,
    b: &ffi::topo_ds::TopoDS_Shape,
    shape: &ffi::topo_ds::TopoDS_Shape,
    name: &str,
    left: NodeId,
    right: NodeId,
) -> Result<()> {
    if !matches!(op, Bool::Union) {
        return Ok(());
    }
    let (open, edges) = open_edges(shape);
    if open == 0 && has_solid(shape) {
        return Ok(());
    }
    if !has_volume(shape) {
        if !has_volume(a) || !has_volume(b) {
            return Ok(());
        }
        bail!(
            "OCCT {name} of nodes {left} and {right} lost the solid: both operands enclose a volume, \
             so their union has to as well, but the result encloses none. It is a shell of {faces} \
             faces that bounds nothing, so it is refused rather than meshed into a wrong region.",
            faces = face_count(shape)
        );
    }
    if open == 0 {
        return Ok(());
    }
    let mut common =
        ffi::b_rep_algo_api::BRepAlgoAPI_Common_new(&deep_copied_shape(a), &deep_copied_shape(b));
    if !common.IsDone() {
        return Ok(());
    }
    let common = clone_shape(common.pin_mut().Shape());
    let fused = enclosed_volume(shape);
    let shared = enclosed_volume(&common);
    let operands = enclosed_volume(a) + enclosed_volume(b);
    let dropped = operands - fused - shared;
    if dropped.abs() <= UNION_VOLUME_TOLERANCE * operands.abs().max(1.0) {
        return Ok(());
    }
    bail!(
        "OCCT {name} of nodes {left} and {right} dropped an operand: the result encloses {fused} \
         and the operands share {shared}, but the operands enclose {operands}, so {dropped} went \
         missing. The result is not a closed shell either - {open} of its {edges} edges are not \
         shared by exactly two faces - so it is refused rather than meshed into a solid with a \
         hole in it."
    );
}

const UNION_VOLUME_TOLERANCE: f64 = 1e-4;

fn deep_copied_shape(shape: &ffi::topo_ds::TopoDS_Shape) -> Shape {
    apply_transform(shape, &ffi::gp::new_transform())
}

fn enclosed_volume(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::VolumeProperties(shape, props.pin_mut(), false, false, false);
    props.Mass()
}

#[cfg(test)]
pub(crate) fn shape_count(
    shape: &ffi::topo_ds::TopoDS_Shape,
    kind: ffi::top_abs::TopAbs_ShapeEnum,
) -> usize {
    let mut map = ffi::top_tools::new_indexed_map_of_shape();
    ffi::top_exp::TopExp::MapShapes(shape, kind, map.pin_mut());
    map.Extent() as usize
}

pub(crate) fn open_edges(shape: &ffi::topo_ds::TopoDS_Shape) -> (usize, usize) {
    let mut map = ffi::top_tools::new_indexed_data_map_of_shape_list_of_shape();
    ffi::top_exp::TopExp::MapShapesAndAncestors(
        shape,
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE,
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE,
        map.pin_mut(),
    );
    let mut open = 0usize;
    for index in 1..=map.Extent() {
        if map.FindFromIndex(index).Size() != 2 {
            open += 1;
        }
    }
    (open, map.Extent() as usize)
}

fn unify_coplanar_result(shape: Shape) -> Shape {
    if !is_planar_region(&shape) {
        return shape;
    }
    let mut unify = ffi::shape_upgrade::UnifySameDomain_new(&shape, true, true, false);
    unify.pin_mut().build();
    let unified = unify.shape();
    if unified.IsNull() || face_count(unified) == 0 {
        return shape;
    }
    clone_shape(unified)
}

fn is_planar_region(shape: &ffi::topo_ds::TopoDS_Shape) -> bool {
    !has_solid(shape) && every_face_is_planar(shape) && !has_volume(shape)
}

fn has_volume(shape: &ffi::topo_ds::TopoDS_Shape) -> bool {
    let mut props = ffi::g_prop::GProps_new();
    ffi::b_rep_g_prop::BRepGProp::VolumeProperties(shape, props.pin_mut(), true, false, false);
    props.Mass() != 0.0
}

fn every_face_is_planar(shape: &ffi::topo_ds::TopoDS_Shape) -> bool {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    while explorer.More() {
        let face = ffi::topo_ds::TopoDS::Face(explorer.Current());
        let surface = ffi::b_rep::BRep_Tool_Surface(face);
        if surface.is_null() {
            return false;
        }
        if ffi::standard::type_name(ffi::geom::DynamicType(&surface)) != "Geom_Plane" {
            return false;
        }
        explorer.pin_mut().Next();
    }
    true
}

fn face_count(shape: &ffi::topo_ds::TopoDS_Shape) -> usize {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE);
    let mut faces = 0;
    while explorer.More() {
        faces += 1;
        explorer.pin_mut().Next();
    }
    faces
}

fn cube(size: [f64; 3]) -> Shape {
    let corner = ffi::gp::new_point(0.0, 0.0, 0.0);
    let mut maker =
        ffi::b_rep_prim_api::BRepPrimAPI_MakeBox_new(&corner, size[0], size[1], size[2]);
    clone_shape(maker.pin_mut().Shape())
}

fn cylinder(radius: f64, height: f64) -> Shape {
    let axis = axis2([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeCylinder_new(&axis, radius, height);
    clone_shape(maker.pin_mut().Shape())
}

fn sphere(radius: f64) -> Shape {
    let axis = axis2([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let mut maker =
        ffi::b_rep_prim_api::BRepPrimAPI_MakeSphere_new(&axis, radius, std::f64::consts::TAU);
    clone_shape(maker.pin_mut().Shape())
}

fn cone(radius_bottom: f64, radius_top: f64, height: f64) -> Shape {
    let axis = axis2([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeCone_new(
        &axis,
        radius_bottom,
        radius_top,
        height,
        std::f64::consts::TAU,
    );
    clone_shape(maker.pin_mut().Shape())
}

fn torus(major_radius: f64, minor_radius: f64) -> Shape {
    let axis = axis2([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeTorus_new(
        &axis,
        major_radius,
        minor_radius,
        std::f64::consts::TAU,
        std::f64::consts::TAU,
        std::f64::consts::TAU,
    );
    clone_shape(maker.pin_mut().Shape())
}

pub(crate) fn axis1(origin: [f64; 3], direction: [f64; 3]) -> cxx::UniquePtr<ffi::gp::gp_Ax1> {
    let point = ffi::gp::new_point(origin[0], origin[1], origin[2]);
    let dir = ffi::gp::gp_Dir_new(direction[0], direction[1], direction[2]);
    ffi::gp::gp_Ax1_new(&point, &dir)
}

pub(crate) fn axis2(origin: [f64; 3], direction: [f64; 3]) -> cxx::UniquePtr<ffi::gp::gp_Ax2> {
    let point = ffi::gp::new_point(origin[0], origin[1], origin[2]);
    let dir = ffi::gp::gp_Dir_new(direction[0], direction[1], direction[2]);
    ffi::gp::gp_Ax2_new(&point, &dir)
}

pub(crate) fn apply_transform(
    shape: &ffi::topo_ds::TopoDS_Shape,
    transform: &ffi::gp::gp_Trsf,
) -> Shape {
    let mut builder = ffi::b_rep_builder_api::BRepBuilderAPI_Transform_new(shape, transform, true);
    clone_shape(builder.pin_mut().Shape())
}

pub(crate) fn apply_general_transform(
    shape: &ffi::topo_ds::TopoDS_Shape,
    transform: &ffi::gp::gp_GTrsf,
) -> Shape {
    let mut builder = ffi::b_rep_builder_api::BRepBuilderAPI_GTransform_new(shape, transform, true);
    clone_shape(builder.pin_mut().Shape())
}

pub(crate) fn translated(shape: &ffi::topo_ds::TopoDS_Shape, offset: [f64; 3]) -> Shape {
    let mut transform = ffi::gp::new_transform();
    let vector = ffi::gp::new_vec(offset[0], offset[1], offset[2]);
    transform.pin_mut().set_translation_vec(&vector);
    apply_transform(shape, &transform)
}

fn rotated(shape: &ffi::topo_ds::TopoDS_Shape, angles: [f64; 3]) -> Shape {
    let order = [
        ([0.0, 0.0, 1.0], angles[2]),
        ([0.0, 1.0, 0.0], angles[1]),
        ([1.0, 0.0, 0.0], angles[0]),
    ];
    let mut current = clone_shape(shape);
    for (axis, degrees) in order {
        let mut transform = ffi::gp::new_transform();
        let rotation_axis = axis1([0.0, 0.0, 0.0], axis);
        transform
            .pin_mut()
            .SetRotation(&rotation_axis, degrees.to_radians());
        current = apply_transform(&current, &transform);
    }
    current
}

fn scaled(shape: &ffi::topo_ds::TopoDS_Shape, factor: [f64; 3]) -> Shape {
    let mut transform = ffi::gp::new_gp_GTrsf();
    transform.pin_mut().SetValue(1, 1, factor[0]);
    transform.pin_mut().SetValue(2, 2, factor[1]);
    transform.pin_mut().SetValue(3, 3, factor[2]);
    apply_general_transform(shape, &transform)
}

fn mirrored(
    shape: &ffi::topo_ds::TopoDS_Shape,
    origin: [f64; 3],
    normal: [f64; 3],
) -> Result<Shape> {
    let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
    if !length.is_finite() || length <= 0.0 {
        bail!("OCCT mirror normal must be non-zero");
    }
    let n = [normal[0] / length, normal[1] / length, normal[2] / length];
    let shift = 2.0 * (origin[0] * n[0] + origin[1] * n[1] + origin[2] * n[2]);
    let mut transform = ffi::gp::new_gp_GTrsf();
    for row in 0..3usize {
        for column in 0..3usize {
            let identity = if row == column { 1.0 } else { 0.0 };
            let value = identity - 2.0 * n[row] * n[column];
            transform
                .pin_mut()
                .SetValue(row as i32 + 1, column as i32 + 1, value);
        }
        transform
            .pin_mut()
            .SetValue(row as i32 + 1, 4, shift * n[row]);
    }
    Ok(apply_general_transform(shape, &transform))
}

pub(crate) fn bounding_box(shape: &ffi::topo_ds::TopoDS_Shape) -> Option<([f64; 3], [f64; 3])> {
    let mut bbox = ffi::bnd::Bnd_Box_new();
    ffi::b_rep_bnd_lib::BRepBndLib::Add(shape, bbox.pin_mut(), true);
    if bbox.IsVoid() {
        return None;
    }
    let min = ffi::bnd::Bnd_Box_CornerMin(&bbox);
    let max = ffi::bnd::Bnd_Box_CornerMax(&bbox);
    Some(([min.X(), min.Y(), min.Z()], [max.X(), max.Y(), max.Z()]))
}

pub(crate) fn sample_points(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Vec<[f64; 3]>> {
    let mesh = mesh_shape(shape, 5.0)?;
    Ok(mesh.vertices)
}

fn mesh_shape(shape: &ffi::topo_ds::TopoDS_Shape, deg: f64) -> Result<Mesh> {
    let mesher = ffi::b_rep_mesh::IncrementalMesh_new_angle(
        shape,
        deflection(shape, deg),
        angular_deflection(deg),
        true,
    );
    if !mesher.IsDone() {
        bail!("OCCT failed to tessellate the shape");
    }
    let triangulated = clone_shape(mesher.Shape());

    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();

    let mut explorer = ffi::top_exp::TopExp_Explorer_new(
        &triangulated,
        ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE,
    );
    let mut face_index = 0usize;
    while explorer.More() {
        let face = ffi::topo_ds::TopoDS::Face(explorer.Current());
        let forward = matches!(
            ffi::topo_ds::cast_face_to_shape(face).Orientation(),
            ffi::top_abs::TopAbs_Orientation::TopAbs_FORWARD
        );

        let mut location = ffi::top_loc::Location_new();
        let handle = ffi::b_rep::BRep_Tool_Triangulation(face, location.pin_mut());
        if let Ok(triangulation) = ffi::poly::Handle_Poly_Triangulation_Get(&handle) {
            append_triangulation(triangulation, &location, forward, &mut vertices, &mut triangles);
        } else {
            let fixed = fallback_triangulate_face(face, deg).ok_or_else(|| {
                anyhow!("OCCT left a face untriangulated (face {face_index} of the shape)")
            })?;
            let mut sub_exp = ffi::top_exp::TopExp_Explorer_new(
                &fixed,
                ffi::top_abs::TopAbs_ShapeEnum::TopAbs_FACE,
            );
            let mut appended = false;
            while sub_exp.More() {
                let sub_face = ffi::topo_ds::TopoDS::Face(sub_exp.Current());
                let sub_forward = matches!(
                    ffi::topo_ds::cast_face_to_shape(sub_face).Orientation(),
                    ffi::top_abs::TopAbs_Orientation::TopAbs_FORWARD
                );
                let mut sub_loc = ffi::top_loc::Location_new();
                let sub_handle = ffi::b_rep::BRep_Tool_Triangulation(sub_face, sub_loc.pin_mut());
                if let Ok(triangulation) = ffi::poly::Handle_Poly_Triangulation_Get(&sub_handle) {
                    append_triangulation(
                        triangulation,
                        &sub_loc,
                        sub_forward,
                        &mut vertices,
                        &mut triangles,
                    );
                    appended = true;
                }
                sub_exp.pin_mut().Next();
            }
            if !appended {
                bail!("OCCT left a face untriangulated (face {face_index} of the shape)");
            }
        }
        explorer.pin_mut().Next();
        face_index += 1;
    }

    Ok(weld(Mesh {
        vertices,
        triangles,
    }))
}

fn append_triangulation(
    triangulation: &ffi::poly::Poly_Triangulation,
    location: &ffi::top_loc::TopLoc_Location,
    forward: bool,
    vertices: &mut Vec<[f64; 3]>,
    triangles: &mut Vec<[u32; 3]>,
) {
    let offset = vertices.len() as u32;
    for i in 1..=triangulation.NbNodes() {
        let mut point = ffi::poly::Poly_Triangulation_Node(triangulation, i);
        point
            .pin_mut()
            .Transform(&ffi::top_loc::TopLoc_Location_Transformation(location));
        vertices.push([point.X(), point.Y(), point.Z()]);
    }
    for i in 1..=triangulation.NbTriangles() {
        let triangle = triangulation.Triangle(i);
        let a = offset + triangle.Value(1) as u32 - 1;
        let b = offset + triangle.Value(2) as u32 - 1;
        let c = offset + triangle.Value(3) as u32 - 1;
        if forward {
            triangles.push([a, b, c]);
        } else {
            triangles.push([c, b, a]);
        }
    }
}

fn fallback_triangulate_face(face: &ffi::topo_ds::TopoDS_Face, deg: f64) -> Option<Shape> {
    let raw = clone_shape(ffi::topo_ds::cast_face_to_shape(face));
    ffi::shape_upgrade::BRepTools_clean(&raw);
    let fixed = ffi::shape_upgrade::ShapeFix_Shape_fix(&raw);
    ffi::shape_upgrade::BRepTools_clean(&fixed);
    let linear = (deflection(&fixed, deg) * 0.1).clamp(1e-5, 1e-3);
    let angular = angular_deflection(deg).min(0.05);
    let mesher = ffi::b_rep_mesh::IncrementalMesh_new_params(
        &fixed,
        linear,
        angular,
        false,
        1e-7,
        true,
        false,
    );
    if !mesher.IsDone() {
        return None;
    }
    Some(clone_shape(mesher.Shape()))
}

const WELD_TOLERANCE: f64 = 1e-6;

fn weld(mesh: Mesh) -> Mesh {
    let mut index: HashMap<[i64; 3], u32> = HashMap::new();
    let mut vertices: Vec<[f64; 3]> = Vec::new();
    let mut remap: Vec<u32> = Vec::with_capacity(mesh.vertices.len());
    for vertex in &mesh.vertices {
        let key = [
            quantize(vertex[0]),
            quantize(vertex[1]),
            quantize(vertex[2]),
        ];
        let next = vertices.len() as u32;
        let id = *index.entry(key).or_insert_with(|| {
            vertices.push(*vertex);
            next
        });
        remap.push(id);
    }
    let triangles = mesh
        .triangles
        .iter()
        .filter_map(|t| {
            let a = remap[t[0] as usize];
            let b = remap[t[1] as usize];
            let c = remap[t[2] as usize];
            if a == b || b == c || a == c {
                None
            } else {
                Some([a, b, c])
            }
        })
        .collect();
    Mesh {
        vertices,
        triangles,
    }
}

fn quantize(value: f64) -> i64 {
    (value / WELD_TOLERANCE).round() as i64
}

fn deflection(shape: &ffi::topo_ds::TopoDS_Shape, deg: f64) -> f64 {
    let diagonal = bounding_diagonal(shape);
    if deg <= 0.0 {
        return (diagonal * 1e-4).max(1e-4);
    }
    let half_angle = (deg * 0.5).to_radians();
    let sagitta = 1.0 - half_angle.cos();
    let tolerance = 0.5 * diagonal * sagitta;
    if tolerance > 0.0 {
        tolerance
    } else {
        1e-4
    }
}

fn angular_deflection(deg: f64) -> f64 {
    if deg <= 0.0 {
        1e-3
    } else {
        deg.to_radians()
    }
}

fn bounding_diagonal(shape: &ffi::topo_ds::TopoDS_Shape) -> f64 {
    match bounding_box(shape) {
        Some((min, max)) => {
            let dx = max[0] - min[0];
            let dy = max[1] - min[1];
            let dz = max[2] - min[2];
            (dx * dx + dy * dy + dz * dz).sqrt()
        }
        None => 0.0,
    }
}

#[cfg(test)]
mod coincident_face_tests {
    use super::*;
    use crate::geometry::{Op, Tree};
    use std::collections::BTreeMap;

    fn mesh_volume(mesh: &Mesh) -> f64 {
        mesh.triangles
            .iter()
            .map(|t| {
                let a = mesh.vertices[t[0] as usize];
                let b = mesh.vertices[t[1] as usize];
                let c = mesh.vertices[t[2] as usize];
                (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0
            })
            .sum()
    }

    fn realize(tree: &Tree, deg: f64) -> (f64, f64) {
        let mut state = Eval::default();
        let shape = eval(tree, tree.root, &mut state).expect("evaluate");
        let mesh = mesh_shape(&shape, deg).expect("mesh");
        (enclosed_volume(&shape), mesh_volume(&mesh))
    }

    fn tube(inner_radius: f64, outer_radius: f64, height: f64) -> BTreeMap<NodeId, Op> {
        BTreeMap::from([
            (
                1,
                Op::Cylinder {
                    radius: outer_radius,
                    height,
                    segments: 0,
                },
            ),
            (
                2,
                Op::Translate {
                    child: 1,
                    offset: [0.0, 0.0, -height / 2.0],
                },
            ),
            (
                3,
                Op::Cylinder {
                    radius: inner_radius,
                    height: height + 2.0,
                    segments: 0,
                },
            ),
            (
                4,
                Op::Translate {
                    child: 3,
                    offset: [0.0, 0.0, -height / 2.0 - 1.0],
                },
            ),
            (5, Op::Difference { left: 2, right: 4 }),
        ])
    }

    fn stacked_tubes() -> Tree {
        let mut nodes = tube(14.0, 15.0, 10.0);
        nodes.insert(
            6,
            Op::Translate {
                child: 5,
                offset: [0.0, 0.0, 10.0],
            },
        );
        nodes.insert(7, Op::Union { left: 5, right: 6 });
        Tree { nodes, root: 7 }
    }

    #[test]
    fn a_fuse_at_a_coincident_face_adds_no_material() {
        let tree = stacked_tubes();
        let mut state = Eval::default();
        let tube = eval(&tree, 5, &mut state).expect("the tube");
        let (fused, _) = realize(&tree, 1.0);
        let parts = 2.0 * enclosed_volume(&tube);

        assert!(
            (fused - parts).abs() <= parts * 1e-9,
            "the fused tube encloses {fused} and the two halves enclose {parts} between them. Two \
             solids that meet on a coincident face overlap in nothing, so a fuse must not enclose \
             any material the operands do not - an excess here is a boolean that added volume \
             rather than a meshing artifact."
        );
    }

    #[test]
    fn the_mesh_of_a_coincident_face_fuse_converges_on_its_brep() {
        let tree = stacked_tubes();
        let (brep, _) = realize(&tree, 15.0);
        let (_, fine) = realize(&tree, 1.0);

        assert!(
            (fine - brep).abs() <= brep * 1e-4,
            "at deg 1 the fused mesh encloses {fine}, not the {brep} its B-rep encloses. A fused \
             mesh is not the operands' meshes stuck together: the fuse merges the faces that share \
             a surface across the seam and re-tessellates the merged face, so the fused mesh's \
             volume answers to the request's `deg`. Whatever it reads at a coarse request, it has \
             to refine onto the B-rep's own volume - an error that survives refinement is geometry, \
             not tessellation."
        );
    }

    #[test]
    fn a_nearly_coincident_tilted_cylinder_and_hole_triangulates_all_faces() {
        let mut nodes = BTreeMap::new();
        nodes.insert(
            1,
            Op::Cube {
                size: [30.0, 20.0, 20.0],
            },
        );
        nodes.insert(
            2,
            Op::Translate {
                child: 1,
                offset: [-15.0, -10.0, -5.0],
            },
        );
        nodes.insert(
            3,
            Op::Circle {
                radius: 5.0,
                segments: 0,
            },
        );
        nodes.insert(
            4,
            Op::LinearExtrude {
                child: 3,
                height: 10.0,
                center: true,
                twist: 0.0,
                scale: [1.0, 1.0],
                slices: 0,
            },
        );
        nodes.insert(
            5,
            Op::Rotate {
                child: 4,
                angles: [90.0, 0.0, 0.0],
            },
        );
        nodes.insert(6, Op::Difference { left: 2, right: 5 });
        nodes.insert(
            7,
            Op::Cylinder {
                radius: 7.0,
                height: 15.0,
                segments: 0,
            },
        );
        nodes.insert(
            8,
            Op::Cylinder {
                radius: 5.0,
                height: 16.0,
                segments: 0,
            },
        );
        nodes.insert(9, Op::Difference { left: 7, right: 8 });
        nodes.insert(
            10,
            Op::Rotate {
                child: 9,
                angles: [95.0, 0.0, 0.0],
            },
        );
        nodes.insert(11, Op::Union { left: 6, right: 10 });
        let tree = Tree { nodes, root: 11 };
        let eval_result = Occt
            .realize(&tree, Tessellation::default())
            .expect("tilted cylinder union should tessellate cleanly");
        assert!(!eval_result.mesh.triangles.is_empty());
    }
}
