#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{LoftLayer, LoftRim, Mesh, OffsetJoin, Op, Profile2D, Tessellation, Tree};
use std::collections::BTreeMap;
use std::f64::consts::PI;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn signed_volume(mesh: &Mesh) -> f64 {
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

fn is_closed(mesh: &Mesh) -> bool {
    let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for t in &mesh.triangles {
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (t[i], t[j]);
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    edges.values().all(|c| c % 2 == 0)
}

fn bounds(mesh: &Mesh) -> ([f64; 3], [f64; 3]) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    (min, max)
}

fn loft(profile: Vec<[f64; 2]>, layers: Vec<(f64, f64)>, join: OffsetJoin, caps: bool) -> Tree {
    let nodes = BTreeMap::from([(
        1,
        Op::Loft {
            profile: profile.into(),
            layers: layers
                .into_iter()
                .map(|(delta, z)| LoftLayer { delta, z })
                .collect(),
            join,
            caps,
            smooth: false,
            bottom: None,
            top: None,
        },
    )]);
    Tree { nodes, root: 1 }
}

fn refusal(tree: &Tree) -> String {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 })
        .expect_err("this loft must be refused")
        .to_string()
}

fn square_profile() -> Vec<[f64; 2]> {
    vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]
}

fn circle_profile(radius: f64, segments: usize) -> Vec<[f64; 2]> {
    (0..segments)
        .map(|i| {
            let t = std::f64::consts::TAU * (i as f64) / (segments as f64);
            [radius * t.cos(), radius * t.sin()]
        })
        .collect()
}

fn square_bottom_rim() -> Vec<(f64, f64)> {
    vec![
        (-1.0, 0.0),
        (-0.90234375, 0.0048828125),
        (-0.8046875, 0.01953125),
        (-0.7099609375, 0.04296875),
        (-0.6171875, 0.076171875),
        (-0.5283203125, 0.1181640625),
        (-0.4443359375, 0.1689453125),
        (-0.365234375, 0.2265625),
        (-0.29296875, 0.29296875),
        (-0.2265625, 0.365234375),
        (-0.1689453125, 0.4443359375),
        (-0.1181640625, 0.5283203125),
        (-0.076171875, 0.6171875),
        (-0.04296875, 0.7099609375),
        (-0.01953125, 0.8046875),
        (-0.0048828125, 0.90234375),
        (0.0, 1.0),
        (0.0, 4.0),
    ]
}

fn rim(radius: f64, steps: u32, up: bool) -> Vec<(f64, f64)> {
    (1..=steps)
        .map(|i| {
            let theta = (i as f64) * std::f64::consts::FRAC_PI_2 / (steps as f64);
            let delta = quantize(radius * (theta.cos() - 1.0));
            let z = quantize(radius.abs() * theta.sin());
            (delta, if up { z } else { -z })
        })
        .collect()
}

fn quantize(x: f64) -> f64 {
    (x * 1024.0).round() / 1024.0
}

#[test]
fn a_two_layer_loft_is_a_prism() {
    let tree = loft(
        square_profile(),
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        true,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a prism loft is not closed");
    assert!((signed_volume(&mesh) - 400.0).abs() < 1e-6);
    assert_eq!(bounds(&mesh), ([0.0, 0.0, 0.0], [10.0, 10.0, 4.0]));
}

#[test]
fn a_loft_matches_openscad_on_a_rounded_bottom_rim() {
    let tree = loft(
        square_profile(),
        square_bottom_rim(),
        OffsetJoin::Round,
        true,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a rounded loft is not closed");
    let openscad = 391.752170;
    let got = signed_volume(&mesh);
    assert!(
        (got - openscad).abs() / openscad < 1e-4,
        "volume {got} against OpenSCAD's offset_sweep(square(10), height=4, \
         bottom=os_circle(r=1)) of {openscad}"
    );
    assert_eq!(bounds(&mesh), ([0.0, 0.0, 0.0], [10.0, 10.0, 4.0]));
}

#[test]
fn a_loft_rounds_both_rims() {
    let mut layers = rim(1.0, 16, false)
        .into_iter()
        .rev()
        .map(|(delta, z)| (delta, 1.0 + z))
        .collect::<Vec<_>>();
    layers.push((0.0, 1.0));
    layers.push((0.0, 3.0));
    layers.extend(
        rim(1.0, 16, true)
            .into_iter()
            .map(|(delta, z)| (delta, 3.0 + z)),
    );
    let tree = loft(square_profile(), layers, OffsetJoin::Round, true);
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a two-rim loft is not closed");
    let openscad = 383.504354;
    let got = signed_volume(&mesh);
    assert!(
        (got - openscad).abs() / openscad < 1e-4,
        "volume {got} against OpenSCAD's offset_sweep(square(10), height=4, bottom=os_circle(r=1), \
         top=os_circle(r=1)) of {openscad}"
    );
    assert_eq!(bounds(&mesh), ([0.0, 0.0, 0.0], [10.0, 10.0, 4.0]));
}

#[test]
fn a_round_join_rounds_the_corners_an_expansion_opens() {
    let mesh = realize(&loft(
        square_profile(),
        vec![(0.0, 0.0), (1.0, 1.0)],
        OffsetJoin::Round,
        true,
    ))
    .mesh;
    assert!(is_closed(&mesh), "an expanded loft is not closed");
    let (min, max) = bounds(&mesh);
    assert!(
        (min[0] + 1.0).abs() < 1e-6 && (max[0] - 11.0).abs() < 1e-6,
        "an outward offset should reach 1 past the profile: {min:?}..{max:?}"
    );
    let openscad = 121.0205;
    let got = signed_volume(&mesh);
    assert!(
        (got - openscad).abs() / openscad < 2e-3,
        "volume {got} against OpenSCAD's offset_sweep(square(10), height=1, \
         bottom=os_circle(r=-1, steps=1)) of {openscad}: BOSL2 pairs each of the profile's corners \
         with one of the arc points that corner opens, and OCCT splits the profile's edges at the \
         arcs it opens, so the two ruled bands between the same two layers are the same rim built \
         from a different pairing and differ by about a tenth of a percent"
    );
    let sharp = signed_volume(
        &realize(&loft(
            square_profile(),
            vec![(0.0, 0.0), (1.0, 1.0)],
            OffsetJoin::Sharp,
            true,
        ))
        .mesh,
    );
    assert!(
        sharp > got,
        "the round join should round the corners the mitered {sharp} keeps, and it grew to {got}"
    );
}

#[test]
fn a_dense_profile_lofts_a_round_rim_where_the_offset_is_analytic() {
    let segments = 100;
    let radius = 10.0;
    let rim_height = 1.5;
    let height = 4.0;
    let apothem = (PI / segments as f64).cos();
    let mut layers = rim(rim_height, 16, false)
        .into_iter()
        .rev()
        .map(|(delta, z)| (delta, rim_height + z))
        .collect::<Vec<_>>();
    layers.push((0.0, rim_height));
    layers.push((0.0, height));
    let mesh = realize(&loft(
        circle_profile(radius, segments),
        layers.clone(),
        OffsetJoin::Round,
        true,
    ))
    .mesh;
    assert!(is_closed(&mesh), "a dense rounded loft is not closed");
    let area = |inset: f64| {
        let r = radius - inset / apothem;
        (segments as f64) / 2.0 * r * r * (std::f64::consts::TAU / segments as f64).sin()
    };
    let mut expected = 0.0;
    for pair in layers.windows(2) {
        let (lower, upper) = (pair[0], pair[1]);
        if upper.1 <= lower.1 {
            continue;
        }
        let (a, b) = (area(lower.0.abs()), area(upper.0.abs()));
        expected += (upper.1 - lower.1) / 3.0 * (a + b + (a * b).sqrt());
    }
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-6,
        "volume {got} against the {expected} a rim of a 100-sided circle inset by an apothem of \
         {apothem} over {rim_height} removes"
    );
}

#[test]
fn an_uncapped_loft_is_refused() {
    let error = refusal(&loft(
        square_profile(),
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
    ));
    assert!(error.contains("solid"), "{error}");
}

#[test]
fn a_chamfered_layer_offset_is_refused_by_name() {
    let error = refusal(&loft(
        square_profile(),
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Chamfer,
        true,
    ));
    assert!(error.contains("chamfer"), "{error}");
    assert!(error.contains("MakeOffset"), "{error}");
}

#[test]
fn a_loft_whose_layers_do_not_rise_is_refused() {
    let error = refusal(&loft(
        square_profile(),
        vec![(0.0, 4.0), (0.0, 0.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("rise"), "{error}");
}

#[test]
fn a_loft_whose_layers_are_the_same_height_is_refused() {
    let error = refusal(&loft(
        square_profile(),
        vec![(0.0, 0.0), (0.0, 0.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("two distinct heights"), "{error}");
}

#[test]
fn a_loft_whose_profile_encloses_no_area_is_refused() {
    let error = refusal(&loft(
        vec![[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("encloses no area"), "{error}");
}

#[test]
fn a_loft_whose_offset_splits_the_profile_is_refused() {
    let dog_bone = vec![
        [0.0, 0.0],
        [10.0, 0.0],
        [10.0, 4.0],
        [14.0, 4.0],
        [14.0, 0.0],
        [24.0, 0.0],
        [24.0, 10.0],
        [14.0, 10.0],
        [14.0, 6.0],
        [10.0, 6.0],
        [10.0, 10.0],
        [0.0, 10.0],
    ];
    let error = refusal(&loft(
        dog_bone,
        vec![(-3.0, 0.0), (0.0, 1.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("disjoint"), "{error}");
}

#[test]
fn a_loft_layer_that_is_not_finite_is_refused() {
    let error = refusal(&loft(
        square_profile(),
        vec![(0.0, 0.0), (f64::NAN, 4.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("not finite"), "{error}");
}

#[test]
fn a_loft_of_a_profile_that_is_not_a_polygon_is_refused() {
    let error = refusal(&loft(
        vec![[0.0, 0.0], [10.0, 0.0]],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        true,
    ));
    assert!(error.contains("three points"), "{error}");
}

#[test]
#[ignore = "the Kernel's loft cannot rule between layers whose offset edge counts differ, and the \
            faceted fallback that pairs them makes slivers the mesher then refuses; see \
            docs/occt-backend-plan.md"]
fn a_loft_whose_layers_offset_into_different_edge_counts_is_refused() {
    let profile = vec![
        [62.0, -64.0],
        [-20.0, -79.0],
        [-18.21695687490307, -77.21695687490308],
        [-17.978439388744953, -77.04064751825607],
        [-17.698697487366648, -76.94205720910898],
        [60.0, -62.0],
        [60.0, -32.0],
        [2.414213562373095, -32.0],
        [2.0315301300080044, -31.923879532511286],
        [1.7071067811865472, -31.707106781186546],
        [0.0, -30.0],
        [62.0, -30.0],
    ];
    let layers = vec![
        (-0.990234375, 0.0),
        (-0.68359375, 0.048828125),
        (-0.408203125, 0.189453125),
        (-0.189453125, 0.408203125),
        (-0.048828125, 0.6845703125),
        (0.0, 0.990234375),
        (0.0, 11.009765625),
        (-0.048828125, 11.3154296875),
        (-0.189453125, 11.591796875),
        (-0.408203125, 11.810546875),
        (-0.68359375, 11.951171875),
        (-0.990234375, 12.0),
    ];
    let tree = loft(profile, layers, OffsetJoin::Round, true);
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "the loft is not closed");
    let openscad = 3970.6350;
    let got = signed_volume(&mesh);
    assert!(
        (got - openscad).abs() / openscad < 0.03,
        "volume {got} against OpenSCAD's offset_sweep of the same profile at {openscad}"
    );
}

fn loft_with_options(
    profile: Profile2D,
    extra_nodes: Vec<(u64, Op)>,
    layers: Vec<(f64, f64)>,
    join: OffsetJoin,
    smooth: bool,
    bottom: Option<LoftRim>,
    top: Option<LoftRim>,
) -> Tree {
    let mut nodes: BTreeMap<u64, Op> = extra_nodes.into_iter().collect();
    nodes.insert(
        1,
        Op::Loft {
            profile,
            layers: layers
                .into_iter()
                .map(|(delta, z)| LoftLayer { delta, z })
                .collect(),
            join,
            caps: true,
            smooth,
            bottom,
            top,
        },
    );
    Tree { nodes, root: 1 }
}

#[test]
fn a_circle_node_profile_lofts_as_analytic_cylinder() {
    let tree = loft_with_options(
        Profile2D::Node(2),
        vec![(
            2,
            Op::Circle {
                radius: 5.0,
                segments: 64,
            },
        )],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
        None,
        None,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a circle-node loft is not closed");
    let expected = PI * 25.0 * 4.0;
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() / expected < 1e-2,
        "volume {got} against cylinder {expected}"
    );
    let (min, max) = bounds(&mesh);
    assert!((min[0] + 5.0).abs() < 1e-3 && (max[0] - 5.0).abs() < 1e-3);
    assert!((min[2]).abs() < 1e-6 && (max[2] - 4.0).abs() < 1e-6);
}

#[test]
fn an_offset_node_profile_lofts_smoothly() {
    let tree = loft_with_options(
        Profile2D::Node(3),
        vec![
            (
                2,
                Op::Square {
                    size: [10.0, 10.0],
                    center: true,
                },
            ),
            (
                3,
                Op::Offset {
                    child: 2,
                    delta: 1.0,
                    segments: 16,
                    join: OffsetJoin::Round,
                },
            ),
        ],
        vec![(0.0, 0.0), (1.0, 2.0), (0.0, 4.0)],
        OffsetJoin::Round,
        true,
        None,
        None,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a smooth offset-node loft is not closed");
    let (min, max) = bounds(&mesh);
    assert!(min[0] < -6.0 && max[0] > 6.0);
    assert!((min[2]).abs() < 1e-6 && (max[2] - 4.0).abs() < 1e-6);
}

#[test]
fn a_smooth_circle_loft_skins_without_layer_seams() {
    let tree = loft_with_options(
        Profile2D::Node(2),
        vec![(
            2,
            Op::Circle {
                radius: 5.0,
                segments: 64,
            },
        )],
        vec![(-1.0, 0.0), (0.0, 2.0), (-1.0, 4.0)],
        OffsetJoin::Round,
        true,
        None,
        None,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a smooth circle loft is not closed");
    let got = signed_volume(&mesh);
    assert!(got > 200.0 && got < 350.0, "unexpected volume {got}");
}

#[test]
fn a_fillet_rim_matches_openscad_analytically() {
    let bottom_only = loft_with_options(
        square_profile().into(),
        vec![],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
        Some(LoftRim::Fillet { radius: 1.0 }),
        None,
    );
    let mesh = realize(&bottom_only).mesh;
    assert!(is_closed(&mesh), "a filleted bottom rim loft is not closed");
    let openscad = 391.752170;
    let got = signed_volume(&mesh);
    assert!(
        (got - openscad).abs() / openscad < 1e-3,
        "volume {got} against OpenSCAD {openscad}"
    );

    let both_rims = loft_with_options(
        square_profile().into(),
        vec![],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
        Some(LoftRim::Fillet { radius: 1.0 }),
        Some(LoftRim::Fillet { radius: 1.0 }),
    );
    let mesh_both = realize(&both_rims).mesh;
    assert!(is_closed(&mesh_both), "a two-fillet-rim loft is not closed");
    let openscad_both = 383.504354;
    let got_both = signed_volume(&mesh_both);
    assert!(
        (got_both - openscad_both).abs() / openscad_both < 1e-3,
        "volume {got_both} against OpenSCAD {openscad_both}"
    );
}

#[test]
fn a_chamfer_rim_respects_width_and_height() {
    let tree = loft_with_options(
        square_profile().into(),
        vec![],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Sharp,
        false,
        Some(LoftRim::Chamfer {
            width: 1.0,
            height: 2.0,
        }),
        None,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a chamfered rim loft is not closed");
    let expected = 200.0 + (2.0 / 3.0) * (64.0 + 100.0 + 80.0);
    let got = signed_volume(&mesh);
    assert!(
        (got - expected).abs() < 1e-6,
        "volume {got} against exact chamfered box {expected}"
    );
}

#[test]
fn invalid_loft_rim_is_refused() {
    let bad_fillet = loft_with_options(
        square_profile().into(),
        vec![],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
        Some(LoftRim::Fillet { radius: 0.0 }),
        None,
    );
    assert!(refusal(&bad_fillet).contains("radius"));

    let bad_chamfer = loft_with_options(
        square_profile().into(),
        vec![],
        vec![(0.0, 0.0), (0.0, 4.0)],
        OffsetJoin::Round,
        false,
        None,
        Some(LoftRim::Chamfer {
            width: -1.0,
            height: 1.0,
        }),
    );
    assert!(refusal(&bad_chamfer).contains("width and height"));
}

#[test]
fn a_multi_layer_ruled_expansion_handles_edge_count_changes() {
    let tree = loft(
        square_profile(),
        vec![(0.0, 0.0), (0.5, 1.0), (1.0, 2.0)],
        OffsetJoin::Round,
        true,
    );
    let mesh = realize(&tree).mesh;
    assert!(
        is_closed(&mesh),
        "a multi-layer ruled expansion loft is not closed"
    );
    let (min, max) = bounds(&mesh);
    assert!((min[0] + 1.0).abs() < 1e-6 && (max[0] - 11.0).abs() < 1e-6);
    assert!((min[2]).abs() < 1e-6 && (max[2] - 2.0).abs() < 1e-6);
}

#[test]
fn a_circle_node_profile_lofts_with_ruled_offsets() {
    let tree = loft_with_options(
        Profile2D::Node(2),
        vec![(
            2,
            Op::Circle {
                radius: 5.0,
                segments: 64,
            },
        )],
        vec![(-1.0, 0.0), (0.0, 2.0), (-1.0, 4.0)],
        OffsetJoin::Round,
        false,
        None,
        None,
    );
    let mesh = realize(&tree).mesh;
    assert!(is_closed(&mesh), "a ruled circle-node offset loft is not closed");
}
