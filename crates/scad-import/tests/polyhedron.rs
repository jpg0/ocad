use kernel_host::geometry::Op;
use scad_import::{import, tree, Diag, Phase};

fn shape(src: &str) -> scad_import::Shape {
    import(src, ".")
        .unwrap_or_else(|e| panic!("import {src:?} failed: {e}"))
        .shape
}

fn root_op(src: &str) -> Op {
    let t = tree::to_tree(&shape(src));
    t.nodes
        .get(&t.root)
        .cloned()
        .unwrap_or_else(|| panic!("{src:?} produced no root op"))
}

fn polyhedron_op(src: &str) -> (Vec<[f64; 3]>, Vec<Vec<u32>>) {
    match root_op(src) {
        Op::Polyhedron { points, faces } => (points, faces),
        other => panic!("expected a Polyhedron, got {other:?}"),
    }
}

fn diag(src: &str) -> Diag {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e,
    }
}

const TETRAHEDRON: &str = "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
     faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,2]]);";

#[test]
fn named_arguments_lower_to_a_polyhedron_op() {
    let (points, faces) = polyhedron_op(TETRAHEDRON);
    assert_eq!(points.len(), 4);
    assert_eq!(points[2], [1.0, 0.0, 0.0]);
    assert_eq!(faces.len(), 4);
    assert_eq!(faces[0], vec![0, 2, 1]);
    assert_eq!(faces[3], vec![0, 3, 2]);
}

#[test]
fn positional_arguments_lower_to_a_polyhedron_op() {
    let (points, faces) = polyhedron_op(
        "polyhedron([[0,0,0],[0,1,0],[1,0,0],[0,0,1]], [[0,2,1],[0,1,3],[1,2,3],[0,3,2]], 10);",
    );
    assert_eq!(points.len(), 4);
    assert_eq!(faces.len(), 4);
}

#[test]
fn polygon_faces_are_carried_with_all_their_indices() {
    let (points, faces) = polyhedron_op(
        "polyhedron(points=[[0,0,0],[1,0,0],[1,1,0],[0,1,0],[0,0,1],[1,0,1],[1,1,1],[0,1,1]], \
         faces=[[0,1,2,3],[4,5,1,0],[7,6,5,4],[5,6,2,1],[6,7,3,2],[7,4,0,3]], convexity=10);",
    );
    assert_eq!(points.len(), 8);
    assert_eq!(faces.len(), 6);
    assert_eq!(faces[0], vec![0, 1, 2, 3]);
}

#[test]
fn a_face_that_repeats_its_first_index_is_closed_up() {
    let (_, faces) = polyhedron_op(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1,0],[0,1,3],[1,2,3],[0,3,2]]);",
    );
    assert_eq!(faces[0], vec![0, 2, 1]);
}

#[test]
fn convexity_does_not_reach_the_tree() {
    let with = polyhedron_op(&TETRAHEDRON.replace(");", ", convexity=10);"));
    let without = polyhedron_op(TETRAHEDRON);
    assert_eq!(with, without);
}

#[test]
fn list_comprehensions_build_the_points_and_faces() {
    let (points, faces) = polyhedron_op(
        "polyhedron(\
         points=concat([for (i = [0:3]) [i, i*i, 0]], [for (i = [0:3]) [i, i*i, 1]]), \
         faces=concat([[0,1,2,3]], [[7,6,5,4]], \
           [for (i = [0:3]) [i, (i+1) % 4, 4 + (i+1) % 4, 4 + i]]));",
    );
    assert_eq!(points.len(), 8);
    assert_eq!(points[3], [3.0, 9.0, 0.0]);
    assert_eq!(points[7], [3.0, 9.0, 1.0]);
    assert_eq!(faces.len(), 6);
    assert_eq!(faces[2], vec![0, 1, 5, 4]);
    assert_eq!(faces[5], vec![3, 0, 4, 7]);
}

#[test]
fn triangles_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,2]], triangles=true);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`triangles=`"), "{}", d.message);
    assert!(d.message.contains("`faces=`"), "{}", d.message);
}

#[test]
fn an_out_of_range_index_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,9]]);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("out of range"), "{}", d.message);
}

#[test]
fn a_negative_index_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,-1]]);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("out of range"), "{}", d.message);
}

#[test]
fn a_fractional_index_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,2.5]]);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("whole number"), "{}", d.message);
}

#[test]
fn a_non_numeric_index_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,\"two\"]]);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("must be a number"), "{}", d.message);
}

#[test]
fn a_face_with_fewer_than_three_indices_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2],[0,1,3],[1,2,3],[0,3,2]]);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("at least three"), "{}", d.message);
}

#[test]
fn points_that_are_not_triples_are_refused_by_name() {
    let d = diag("polyhedron(points=[[0,0],[1,0],[0,1]], faces=[[0,1,2]]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("3-vector"), "{}", d.message);
}

#[test]
fn a_missing_points_or_faces_list_is_refused_by_name() {
    let d = diag("polyhedron(faces=[[0,1,2]]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`points`"), "{}", d.message);

    let d = diag("polyhedron(points=[[0,0,0],[1,0,0],[0,1,0]]);");
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`faces`"), "{}", d.message);
}

#[test]
fn an_unknown_argument_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,2]], bogus=1);",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`bogus`"), "{}", d.message);
}

#[test]
fn a_non_numeric_convexity_is_refused_by_name() {
    let d = diag(
        "polyhedron(points=[[0,0,0],[0,1,0],[1,0,0],[0,0,1]], \
         faces=[[0,2,1],[0,1,3],[1,2,3],[0,3,2]], convexity=\"lots\");",
    );
    assert_eq!(d.phase, Phase::Eval);
    assert!(d.message.contains("`convexity`"), "{}", d.message);
}
