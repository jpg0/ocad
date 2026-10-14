use anyhow::{bail, Context, Result};
use opencascade_sys as ffi;

use crate::geometry::{EdgeKind, EdgeSet, EdgeTreatment};

use super::{bounding_box, clone_shape, Shape};

pub(crate) fn edge_blend(
    shape: &ffi::topo_ds::TopoDS_Shape,
    treatments: &[EdgeTreatment],
    trimcorners: bool,
) -> Result<Shape> {
    if treatments.is_empty() {
        bail!("edge_blend() was given no edge treatments");
    }
    for treatment in treatments {
        if !treatment.size.is_finite() || treatment.size <= 0.0 {
            bail!("edge_blend() needs a finite positive size for every treatment");
        }
    }
    if !trimcorners {
        bail!(
            "edge_blend() cannot leave the corners square: the tree asks for `trimcorners=false`, \
             and OCCT always builds a corner patch where two blends meet"
        );
    }
    if let [treatment] = treatments {
        if treatment.edges.is_all() {
            return blend_every_edge(shape, treatment.size, treatment.kind);
        }
    }
    blend_selected(shape, treatments)
}

fn blend_every_edge(
    shape: &ffi::topo_ds::TopoDS_Shape,
    size: f64,
    kind: EdgeKind,
) -> Result<Shape> {
    let edges = edges(shape);
    if edges.is_empty() {
        bail!("edge_blend() found no edges to blend");
    }
    let mut maker = Maker::new(shape, kind);
    for edge in &edges {
        maker.add(size, edge);
    }
    maker.build(match kind {
        EdgeKind::Chamfer => format!("OCCT could not chamfer every edge at distance {size}"),
        EdgeKind::Fillet => format!("OCCT could not fillet every edge at radius {size}"),
    })
}

enum Maker {
    Fillet(cxx::UniquePtr<ffi::b_rep_fillet_api::BRepFilletAPI_MakeFillet>),
    Chamfer(cxx::UniquePtr<ffi::b_rep_fillet_api::BRepFilletAPI_MakeChamfer>),
}

impl Maker {
    fn new(shape: &ffi::topo_ds::TopoDS_Shape, kind: EdgeKind) -> Maker {
        match kind {
            EdgeKind::Fillet => {
                Maker::Fillet(ffi::b_rep_fillet_api::BRepFilletAPI_MakeFillet_new(shape))
            }
            EdgeKind::Chamfer => {
                Maker::Chamfer(ffi::b_rep_fillet_api::BRepFilletAPI_MakeChamfer_new(shape))
            }
        }
    }

    fn add(&mut self, size: f64, edge: &ffi::topo_ds::TopoDS_Edge) {
        match self {
            Maker::Fillet(maker) => maker.pin_mut().add_edge(size, edge),
            Maker::Chamfer(maker) => maker.pin_mut().add_edge(size, edge),
        }
    }

    fn build(self, failure: String) -> Result<Shape> {
        let progress = ffi::message::Message_ProgressRange_new();
        let blended = match self {
            Maker::Fillet(mut maker) => {
                maker.pin_mut().Build(&progress);
                if !maker.IsDone() {
                    bail!("{failure}");
                }
                clone_shape(maker.pin_mut().Shape())
            }
            Maker::Chamfer(mut maker) => {
                maker.pin_mut().Build(&progress);
                if !maker.IsDone() {
                    bail!("{failure}");
                }
                clone_shape(maker.pin_mut().Shape())
            }
        };
        if blended.IsNull() {
            bail!("OCCT produced an empty shape while blending edges");
        }
        Ok(blended)
    }
}

struct Frame {
    min: [f64; 3],
    max: [f64; 3],
}

impl Frame {
    fn of(shape: &ffi::topo_ds::TopoDS_Shape) -> Result<Frame> {
        let (min, max) =
            bounding_box(shape).context("edge_blend() could not measure the shape it blends")?;
        Ok(Frame { min, max })
    }

    fn slot_of(&self, edge: &ffi::topo_ds::TopoDS_Edge) -> Option<(usize, usize)> {
        let curve = ffi::b_rep_adaptor::BRepAdaptor_Curve_new(edge);
        if curve.GetType() != ffi::geom_abs::GeomAbs_CurveType::GeomAbs_Line {
            return None;
        }
        let first = curve.FirstParameter();
        let last = curve.LastParameter();
        if !first.is_finite() || !last.is_finite() || last <= first {
            return None;
        }
        let start = ffi::b_rep_adaptor::BRepAdaptor_Curve_value(&curve, first);
        let end = ffi::b_rep_adaptor::BRepAdaptor_Curve_value(&curve, last);
        let direction = [
            end.X() - start.X(),
            end.Y() - start.Y(),
            end.Z() - start.Z(),
        ];
        let length = direction[0].hypot(direction[1]).hypot(direction[2]);
        if !length.is_finite() || length <= 0.0 {
            return None;
        }
        let unit = [
            direction[0] / length,
            direction[1] / length,
            direction[2] / length,
        ];
        let axis = (0..3)
            .max_by(|a, b| {
                unit[*a]
                    .abs()
                    .partial_cmp(&unit[*b].abs())
                    .expect("a direction component is a number")
            })
            .expect("three axes");
        let (first_perpendicular, second_perpendicular) = perpendicular(axis);
        if unit[axis].abs() < 0.999
            || unit[first_perpendicular].abs() > 1e-3
            || unit[second_perpendicular].abs() > 1e-3
        {
            return None;
        }
        let middle = ffi::b_rep_adaptor::BRepAdaptor_Curve_value(&curve, (first + last) / 2.0);
        let point = [middle.X(), middle.Y(), middle.Z()];
        let mut index = 0;
        for (position, other) in [first_perpendicular, second_perpendicular]
            .iter()
            .enumerate()
        {
            if !self.at_extreme(*other, point[*other]) {
                return None;
            }
            let center = (self.min[*other] + self.max[*other]) / 2.0;
            if point[*other] > center {
                index |= 1 << position;
            }
        }
        Some((axis, index))
    }

    fn at_extreme(&self, axis: usize, value: f64) -> bool {
        let extent = (self.max[axis] - self.min[axis]).abs();
        let tolerance = 1e-9 + 1e-6 * extent;
        (value - self.min[axis]).abs() <= tolerance || (value - self.max[axis]).abs() <= tolerance
    }
}

fn perpendicular(axis: usize) -> (usize, usize) {
    match axis {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

type Chosen = [[Option<(EdgeKind, f64)>; 4]; 3];

fn slot_table(treatments: &[EdgeTreatment]) -> Result<Chosen> {
    let mut chosen: Chosen = [[None; 4]; 3];
    for treatment in treatments {
        for (axis, row) in treatment.edges.rows().iter().enumerate() {
            for (index, selected) in row.iter().enumerate() {
                if !selected {
                    continue;
                }
                if let Some((kind, size)) = chosen[axis][index] {
                    bail!(
                        "edge_blend() was given two treatments for the {} edge: a {} of {size} and \
                         a {} of {}; the tree must name each edge once",
                        edge_name(axis, index),
                        kind_name(kind),
                        kind_name(treatment.kind),
                        treatment.size
                    );
                }
                chosen[axis][index] = Some((treatment.kind, treatment.size));
            }
        }
    }
    refuse_mixed_corners(&chosen)?;
    Ok(chosen)
}

fn refuse_mixed_corners(chosen: &Chosen) -> Result<()> {
    let mut fillets = EdgeSet::NONE;
    let mut chamfers = EdgeSet::NONE;
    for (axis, row) in chosen.iter().enumerate() {
        for (index, slot) in row.iter().enumerate() {
            match slot {
                Some((EdgeKind::Fillet, _)) => fillets = fillets.with(axis, index),
                Some((EdgeKind::Chamfer, _)) => chamfers = chamfers.with(axis, index),
                None => {}
            }
        }
    }
    for corner in 0..8 {
        let signs = [corner & 1, (corner >> 1) & 1, (corner >> 2) & 1];
        if touches_corner(fillets, signs) && touches_corner(chamfers, signs) {
            bail!(
                "edge_blend() cannot mix a fillet and a chamfer that meet at the {} corner: OCCT \
                 builds each kind in its own pass and the second pass cannot terminate on the \
                 first one's corner patch; give every edge at that corner the same treatment",
                corner_name(signs)
            );
        }
    }
    Ok(())
}

fn touches_corner(set: EdgeSet, corner: [usize; 3]) -> bool {
    let [x, y, z] = corner;
    set.get(0, y + 2 * z) || set.get(1, x + 2 * z) || set.get(2, x + 2 * y)
}

fn corner_name(corner: [usize; 3]) -> String {
    let sides = [["LEFT", "RIGHT"], ["FRONT", "BACK"], ["BOTTOM", "TOP"]];
    format!(
        "{}+{}+{}",
        sides[0][corner[0]], sides[1][corner[1]], sides[2][corner[2]]
    )
}

struct Selection {
    items: Vec<(f64, cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>)>,
    matched: EdgeSet,
}

fn select(
    shape: &ffi::topo_ds::TopoDS_Shape,
    frame: &Frame,
    chosen: &Chosen,
    kind: EdgeKind,
) -> Selection {
    let mut items = Vec::new();
    let mut matched = EdgeSet::NONE;
    for edge in edges(shape) {
        let Some((axis, index)) = frame.slot_of(&edge) else {
            continue;
        };
        let Some((chosen_kind, size)) = chosen[axis][index] else {
            continue;
        };
        if chosen_kind != kind {
            continue;
        }
        matched = matched.with(axis, index);
        items.push((size, edge));
    }
    Selection { items, matched }
}

fn ensure_matched(selection: &Selection, chosen: &Chosen, kind: EdgeKind) -> Result<()> {
    for (axis, row) in chosen.iter().enumerate() {
        for (index, slot) in row.iter().enumerate() {
            if let Some((chosen_kind, _)) = slot {
                if *chosen_kind == kind && !selection.matched.get(axis, index) {
                    bail!(
                        "edge_blend() found no {} edge to {}; the edge selection names an edge the \
                         shape does not have",
                        edge_name(axis, index),
                        kind_name(kind)
                    );
                }
            }
        }
    }
    Ok(())
}

fn blend_selected(
    shape: &ffi::topo_ds::TopoDS_Shape,
    treatments: &[EdgeTreatment],
) -> Result<Shape> {
    let frame = Frame::of(shape)?;
    let chosen = slot_table(treatments)?;
    let fillets = select(shape, &frame, &chosen, EdgeKind::Fillet);
    ensure_matched(&fillets, &chosen, EdgeKind::Fillet)?;
    let mut current = clone_shape(shape);
    if !fillets.items.is_empty() {
        current = pass(&current, &fillets.items, EdgeKind::Fillet)?;
    }
    let chamfers = select(&current, &frame, &chosen, EdgeKind::Chamfer);
    ensure_matched(&chamfers, &chosen, EdgeKind::Chamfer)?;
    if !chamfers.items.is_empty() {
        current = pass(&current, &chamfers.items, EdgeKind::Chamfer)?;
    }
    if fillets.items.is_empty() && chamfers.items.is_empty() {
        bail!("edge_blend() found no edges to blend");
    }
    Ok(current)
}

fn pass(
    shape: &ffi::topo_ds::TopoDS_Shape,
    items: &[(f64, cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>)],
    kind: EdgeKind,
) -> Result<Shape> {
    let mut maker = Maker::new(shape, kind);
    for (size, edge) in items {
        maker.add(*size, edge);
    }
    maker.build(format!(
        "OCCT could not {} the edges the tree selected",
        kind_name(kind)
    ))
}

fn kind_name(kind: EdgeKind) -> &'static str {
    match kind {
        EdgeKind::Fillet => "fillet",
        EdgeKind::Chamfer => "chamfer",
    }
}

fn edge_name(axis: usize, index: usize) -> String {
    let along = ["X", "Y", "Z"][axis];
    let sides = [["LEFT", "RIGHT"], ["FRONT", "BACK"], ["BOTTOM", "TOP"]];
    let (first_perpendicular, second_perpendicular) = perpendicular(axis);
    format!(
        "{along}-aligned {}+{}",
        sides[first_perpendicular][(index & 1 == 1) as usize],
        sides[second_perpendicular][((index & 2) == 2) as usize]
    )
}

fn edges(shape: &ffi::topo_ds::TopoDS_Shape) -> Vec<cxx::UniquePtr<ffi::topo_ds::TopoDS_Edge>> {
    let mut explorer =
        ffi::top_exp::TopExp_Explorer_new(shape, ffi::top_abs::TopAbs_ShapeEnum::TopAbs_EDGE);
    let mut found = Vec::new();
    while explorer.More() {
        found.push(ffi::topo_ds::TopoDS_Edge_to_owned(
            ffi::topo_ds::TopoDS::Edge(explorer.Current()),
        ));
        explorer.pin_mut().Next();
    }
    found
}
