use scad_import::{import, tree};

fn json(src: &str) -> String {
    let shape = import(src, ".")
        .unwrap_or_else(|e| panic!("import failed: {e}"))
        .shape;
    tree::to_json(&shape, 15.0)
}

fn error(src: &str) -> String {
    match import(src, ".") {
        Ok(_) => panic!("expected {src:?} to fail"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn a_shear_is_passed_through_exactly_rather_than_approximated() {
    let tree = json("multmatrix([[1,0.5,0,0],[0,1,0,0],[0,0,1,0],[0,0,0,1]]) cube(1);");
    assert!(
        tree.contains("Affine"),
        "expected an affine op, got:\n{tree}"
    );
    assert!(tree.contains("0.5"), "the shear must survive, got:\n{tree}");
}

#[test]
fn a_four_by_three_matrix_is_accepted() {
    let tree = json("multmatrix([[1,0,0,5],[0,1,0,0],[0,0,1,0]]) cube(1);");
    assert!(tree.contains("Affine"), "got:\n{tree}");
    assert!(
        tree.contains("5.0"),
        "the translation must survive, got:\n{tree}"
    );
}

#[test]
fn a_projective_matrix_is_refused() {
    let message = error("multmatrix([[1,0,0,0],[0,1,0,0],[0,0,1,0],[0,0,1,1]]) cube(1);");
    assert!(message.contains("0 0 0 1"), "got: {message}");
}

#[test]
fn a_rotation_is_affine_too() {
    let tree = json("multmatrix([[0,-1,0,0],[1,0,0,0],[0,0,1,0],[0,0,0,1]]) cube(1);");
    assert!(tree.contains("Affine"), "got:\n{tree}");
}
