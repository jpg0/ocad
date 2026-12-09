#![cfg(feature = "occt")]

use kernel_host::backends::Backend;
use kernel_host::geometry::{Mesh, Op, Tessellation, Tree};
use kernel_host::kernel::Fidelity;
use opencascade_sys as ffi;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn realize(tree: &Tree) -> kernel_host::kernel::Evaluation {
    kernel_host::realize_with(Backend::Occt, tree, Tessellation { deg: 5.0 }).expect("realize")
}

fn extent(mesh: &Mesh) -> [f64; 3] {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &mesh.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    [max[0] - min[0], max[1] - min[1], max[2] - min[2]]
}

fn write_test_box_step(name: &str, dx: f64, dy: f64, dz: f64) -> PathBuf {
    let path = std::env::temp_dir().join(format!("ocad-{}-{name}.step", std::process::id()));
    let origin = ffi::gp::new_point(0.0, 0.0, 0.0);
    let mut maker = ffi::b_rep_prim_api::BRepPrimAPI_MakeBox_new(&origin, dx, dy, dz);
    let shape = maker.pin_mut().Shape();
    let mut writer = ffi::step_control::STEPControl_Writer_new();
    let status = ffi::step_control::transfer_shape(writer.pin_mut(), shape);
    assert_eq!(status, ffi::if_select::IFSelect_ReturnStatus::IFSelect_RetDone);
    let write_status =
        ffi::step_control::write_step(writer.pin_mut(), path.to_string_lossy().to_string());
    assert_eq!(
        write_status,
        ffi::if_select::IFSelect_ReturnStatus::IFSelect_RetDone
    );
    path
}

#[test]
fn step_import_loads_solid_with_analytic_fidelity() {
    let path = write_test_box_step("box", 10.0, 20.0, 30.0);
    let tree = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::StepImport {
                path: path.to_string_lossy().to_string(),
            },
        )]),
        root: 1,
    };

    let evaluation = realize(&tree);
    let _ = std::fs::remove_file(&path);

    assert_eq!(evaluation.fidelity, Fidelity::Analytic);
    assert!(!evaluation.mesh.triangles.is_empty());
    let got = extent(&evaluation.mesh);
    assert!((got[0] - 10.0).abs() < 1e-6);
    assert!((got[1] - 20.0).abs() < 1e-6);
    assert!((got[2] - 30.0).abs() < 1e-6);
}

#[test]
fn step_import_supports_boolean_composition() {
    let path = write_test_box_step("bool", 20.0, 20.0, 10.0);
    let tree = Tree {
        nodes: BTreeMap::from([
            (
                1,
                Op::StepImport {
                    path: path.to_string_lossy().to_string(),
                },
            ),
            (
                2,
                Op::Cylinder {
                    radius: 4.0,
                    height: 20.0,
                    segments: 0,
                },
            ),
            (
                3,
                Op::Translate {
                    child: 2,
                    offset: [10.0, 10.0, -5.0],
                },
            ),
            (4, Op::Difference { left: 1, right: 3 }),
        ]),
        root: 4,
    };

    let evaluation = realize(&tree);
    let _ = std::fs::remove_file(&path);

    assert_eq!(evaluation.fidelity, Fidelity::Analytic);
    assert!(!evaluation.mesh.triangles.is_empty());
    let got = extent(&evaluation.mesh);
    assert!((got[0] - 20.0).abs() < 1e-6);
    assert!((got[1] - 20.0).abs() < 1e-6);
    assert!((got[2] - 10.0).abs() < 1e-6);
}

#[test]
fn step_import_rejects_missing_and_empty_paths() {
    let missing = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::StepImport {
                path: "/nonexistent/ocad/missing.step".to_string(),
            },
        )]),
        root: 1,
    };
    let err = kernel_host::realize_with(Backend::Occt, &missing, Tessellation { deg: 5.0 })
        .expect_err("missing STEP file must fail");
    assert!(err.to_string().contains("does not exist"));

    let empty = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::StepImport {
                path: "   ".to_string(),
            },
        )]),
        root: 1,
    };
    let err = kernel_host::realize_with(Backend::Occt, &empty, Tessellation { deg: 5.0 })
        .expect_err("empty STEP path must fail");
    assert!(err.to_string().contains("must not be empty"));
}

#[test]
fn step_export_roundtrips_through_step_import() {
    let path = std::env::temp_dir().join(format!("ocad-{}-export.step", std::process::id()));
    let tree = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::Cube {
                size: [12.0, 18.0, 6.0],
            },
        )]),
        root: 1,
    };

    let degradations = kernel_host::export_step(
        Backend::Occt,
        &tree,
        path.to_str().expect("utf8 temp path"),
    )
    .expect("export_step");
    assert!(degradations.is_empty());

    let import_tree = Tree {
        nodes: BTreeMap::from([(
            1,
            Op::StepImport {
                path: path.to_string_lossy().to_string(),
            },
        )]),
        root: 1,
    };
    let evaluation = realize(&import_tree);
    let _ = std::fs::remove_file(&path);

    assert_eq!(evaluation.fidelity, Fidelity::Analytic);
    let got = extent(&evaluation.mesh);
    assert!((got[0] - 12.0).abs() < 1e-6);
    assert!((got[1] - 18.0).abs() < 1e-6);
    assert!((got[2] - 6.0).abs() < 1e-6);
}
