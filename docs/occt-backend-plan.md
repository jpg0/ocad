# OCCT backend plan

Status: **seam landed; the OCCT backend builds and passes the spike suite; the
Shell can switch engines at runtime.** Per
[ADR-0015](adr/0015-kernel-backend-seam.md). `vcad` remains the default backend
and is green (`cargo test --workspace`,
`cargo clippy --workspace -- -D warnings`). A two-backend build keeps vcad as the
default and adds OCCT, passes the same spike tests plus clippy, and can switch per
invocation:

```sh
CMAKE_POLICY_VERSION_MINIMUM=3.5 \
  cargo build -p kernel-host --features occt-builtin   # compiles vcad AND occt
target/debug/kernel-host --backends                    # {"backends":["vcad","occt"],"default":"vcad"}
```

The Shell exposes that as **View ▸ Kernel ▸ {vcad, OpenCascade}**, re-renders on
selection, persists the choice, and shows the active backend in the status bar;
`PipelineTests.testSelectsEachAvailableBackendAtRuntime` renders the same Model
through every compiled-in backend and checks they agree.

## Goal

Make the Kernel backend a choice, not a fact. One Geometry tree, one protocol,
one Mesh contract; vcad and OpenCascade both implement it, selected at build
time. Nothing outside `crates/kernel-host` changes.

## What landed

- `crates/kernel-host/src/kernel.rs` — the `Kernel` trait and the neutral
  `Evaluation` / `Fidelity` / `Degradation` values. `Fidelity` carries the four
  vcad fidelity strings (`analytic`, `triangle-soup`, `mesh-only`, `empty`).
- `crates/kernel-host/src/backends/` — `mod.rs` selects one backend and raises
  `compile_error!` if zero or both features are on; `vcad.rs` is the old
  `realize.rs` adapted to the trait; `occt.rs` is the new backend.
- `crates/kernel-host/src/lib.rs` — `realize(tree, tessellation)` is the one
  entry point, delegating to the selected backend.
- `geometry.rs` is unchanged except `Op::to_csg_op` moving behind
  `#[cfg(feature = "vcad")]`. The wire format did not move.
- `scad-import` and the spike test now call `kernel_host::realize`; the
  `subset_mirrors_vcad_ir_vocabulary` test is gated to the vcad feature.

## The seam

```rust
pub trait Kernel {
    fn realize(&self, tree: &Tree, tessellation: Tessellation) -> Result<Evaluation>;
}
```

`Evaluation` owns the mesh (the old lazy `solid → to_mesh` split is gone, which
is fine because ADR-0002 sends a whole tree per request and nothing reused the
intermediate `Solid`). Tessellation stays a per-request `deg`; each backend maps
it to its own knob. `backends::available()` reports the compiled-in set and
`backends::default_backend()` the one used when nothing is chosen; a missing
backend is a loud error, never a silent fallback.

## The OCCT backend

Written against `opencascade-sys` 0.3 (OCCT ≥ 7.8, major 7). Mapping:

| tree `Op` | OCCT |
|---|---|
| `Cube` | `BRepPrimAPI_MakeBox` (corner at origin) |
| `Cylinder` | `BRepPrimAPI_MakeCylinder` (axis `+Z`, `z ∈ [0,h]`) |
| `Sphere` | `BRepPrimAPI_MakeSphere` |
| `Cone` | `BRepPrimAPI_MakeCone(r1, r2, h)` — no flip needed, unlike vcad |
| `Torus` | `BRepPrimAPI_MakeTorus` |
| `Union` / `Difference` / `Intersection` | `BRepAlgoAPI_Fuse` / `_Cut` / `_Common` |
| `Translate` | `gp_Trsf` + `BRepBuilderAPI_Transform` |
| `Rotate` | three `gp_Trsf` rotations, applied Z→Y→X to match `Solid::rotate` |
| `Scale` | `gp_GTrsf` diagonal + `BRepBuilderAPI_GTransform` |
| `Mirror` | Householder `gp_GTrsf` + `BRepBuilderAPI_GTransform` |

Meshing is `BRepMesh_IncrementalMesh` over the faces (`TopExp_Explorer` →
`BRep_Tool_Triangulation` → `Poly_Triangulation`), with face orientation
respected for triangle winding. `deg` maps to a chordal deflection via the
shape's bounding-box diagonal: `tol = ½·diag·(1 − cos(deg/2))`.

Fidelity is `analytic` and there are no degradations: OCCT has no
triangle-soup fallback, so the field is a constant until we derive it from
`BRepCheck_Analyzer` / `BOPAlgo` reports.

## What OCCT needed that vcad did not

OCCT tessellates each face independently, so raw `BRepMesh` output has duplicated
vertices along shared edges and a sliver at a degenerate feature (a zero-radius
cone apex). Both broke the shared `is_closed` contract until the backend welded
coincident vertices and dropped degenerate triangles. vcad's mesh arrives already
welded, so it needed neither. This is backend-internal and does not touch the
protocol.

## Known gaps (deliberate, for the next pass)

1. **No validity reporting.** `degradations` / `why_not_brep` are always empty.
   A boolean can return an invalid shape with `IsDone() == true`; we should run
   `BRepCheck_Analyzer` and map failures to `Degradation`.
2. **Boolean failure is coarse.** We `bail!` on `IsDone() == false`; OCCT's
   `Message_Report` / `BOPAlgo_Alert` detail is dropped.
3. **The weld tolerance is a fixed 1e-6 mm.** Fine for mm-scale parts; a
   scale-relative tolerance would be more principled.
4. **`segments` ignored.** ADR-0009 defers true faceting; OCCT stays analytic,
   matching vcad's behavior for the same field.
5. **Rotation convention.** `Rotate` reproduces vcad's Z→Y→X order by
   construction; a cross-backend parity test should pin it (see below).

## Provisioning

`opencascade-sys` 0.3 targets **OCCT 7.8** (`build.rs` pins
`OCCT_VERSION = (7, 8)`), with two routes:

- **System OCCT**, dynamically linked:
  `cargo build -p kernel-host --no-default-features --features occt` with
  `DEP_OCCT_ROOT` pointing at the OCCT prefix (a dir with `include/` and `lib/`).
- **Vendored OCCT**, compiled from source by `occt-sys` 7.8.1, no system change:
  `cargo build -p kernel-host --no-default-features --features occt-builtin`.
  Slow (OCCT is large) but self-contained and CI-friendly.

Two traps found while standing this up, both environmental rather than ours:

1. **OCCT 7.9 does not work.** From 7.9, `TopoDS` is a *namespace* where 7.8 had
   it as a class, so the crate's C++ shim (`using TopoDS = ::TopoDS;`) fails to
   compile. Homebrew's `opencascade` is 7.9.3, so `brew install opencascade` is
   **not** usable with this crate; the version check in the crate only tests
   `major == 7 && minor >= 8`, which 7.9 wrongly passes. Use the vendored 7.8.1,
   or any 7.8.x system install.
2. **CMake 4 needs a policy floor.** The crate's `CMakeLists.txt` asks for
   `cmake_minimum_required(VERSION 3.1)`, which CMake 4 rejects. Set
   `CMAKE_POLICY_VERSION_MINIMUM=3.5` in the environment for the build.


## Remaining work

- [x] Build the `occt` feature and make it pass: the backend compiles against
      vendored OCCT 7.8.1 and passes the spike suite.
- [x] Cross-backend parity at the Shell level:
      `PipelineTests.testSelectsEachAvailableBackendAtRuntime` renders one Model
      through every compiled-in backend and checks the volume agrees.
- [ ] A Rust-level parity test over closure and bounds, not just volume.
- [ ] Derive `fidelity` / `degradations` from `BRepCheck_Analyzer`.
- [ ] Make the weld tolerance scale-relative.
- [ ] Confirm `Rotate` parity against vcad with a non-trivial angle triple.
- [x] Thread the choice through the Shell: a View ▸ Kernel menu, persisted, with
      the active backend in the status bar (`OPENVCAD_KERNEL` still overrides the
      binary path).
- [ ] Record the backend choice in `AGENTS.md` / `CONTEXT.md`.
- [ ] Decide whether OCCT replaces vcad or ships beside it long-term; the seam
      makes either a configuration change.
- [ ] Add the OCCT build to CI (vendored 7.8.1 with the CMake policy floor), or
      accept it stays a local-only build.

## Open questions

- Which OCCT major/home do we standardize on (Homebrew 7.9 vs `occt-sys` 7.8)?
- Is LGPL-2.1 dynamic linking acceptable for the Shell's distribution model?
