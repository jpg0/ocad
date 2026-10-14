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

## Boolean robustness

A boolean is now checked for an empty result: `boolean()` counts faces with a
`TopExp_Explorer` over `TopAbs_FACE` and bails naming the operation and both
nodes, so an empty cut can no longer come back as a mesh and be reported as
`fidelity: analytic`.

The thin-wall case is still unsupported. `roof-wall-clamshell.scad` cuts a
**2 mm shell** — one hull strictly inside another by 1.95–2.0 mm over a ~400 mm
model — with a sphere. OCCT 7.8 computes for ~2 minutes and returns a shape with
no faces. It is not scale-relative (1/10 and 1/100 behave identically) and not the
grouping: redistributing the difference as `(A − hullB) − sphere` or
`(A − sphere) − hullB` is *worse*, not better. `hull.rs` was meanwhile rebuilt to
produce a topologically valid shell — faces now share edges and vertices, where
before every triangle owned its own, leaving an invalid B-rep at 2702 faces /
8106 edges / 16212 vertices. That kept hull meshes identical, made hull-vs-hull
booleans ~35% faster, and did not rescue the cut.

The wall is the FFI layer: `opencascade-sys` 0.3 bridges **no** robustness knob.
`SetFuzzyValue`, `SetRunParallel`, `SetNonDestructive`, `SetUseOBB` and
`SetArguments`/`SetTools` are absent from every boolean class, and only
`BRepAlgoAPI_Fuse` exposes `SetGlue`. `Message_ProgressRange` is opaque
(constructor only), so a running BOP cannot even be aborted. Reaching them means
vendoring the FFI crate or writing our own bridge. Note that a fuzzy value
addresses sub-micron coincidence, so it is unlikely to be the cure for a genuine
2 mm wall; OCCT 7.9+, whose boolean algorithm is substantially more robust, is the
credible route — currently blocked by the `TopoDS` namespace change.

### Same-domain faces and a lost-union guard

OCCT's 2D boolean leaves coplanar faces unmerged: `BRepAlgoAPI_Fuse` of a 10×10
planar face at (0,0) with a 10×10 at (5,5) returns **3 faces** where it should
return 1 — right area (175), broken topology. `ShapeUpgrade_UnifySameDomain` **is**
bridged (`shape_upgrade.rs`) and merges them, but applying it to *every* boolean is
harmful: it took the thin-wall clamshell cut from 13 s to over 300 s. So it is
scoped by a predicate — unify only when the result **encloses no volume**
(`BRepGProp::VolumeProperties(only_closed = true)` sums only closed solids) **and
every face is a `Geom_Plane`**. A solid result is therefore never touched, and a
zero-volume *non-planar* result (an open shell) is excluded too. Pinned by a test
that a 3D cube union keeps the boolean's own 20 vertices / 36 triangles.

A second, independent guard: if both operands enclose a volume, their union must
too — otherwise the boolean is refused, naming the operation and both nodes. That
turns a silently wrong zero-volume union, which previously only failed later and by
luck during meshing, into an accurate refusal at the boolean.

### What is still not fixed

- **A negative offset of a region with a hole poisons the next boolean** — a bogus
  vertex tolerance on the hole's seam vertex, ~0.75 × the part's bounding-box
  diagonal. The fix belongs in `offset.rs`; `boolean()` can neither detect nor
  repair it, because the FFI bridges no vertex-tolerance accessor and no
  `ShapeFix_*`. See `openscad-corpus.md` for the measurements.
- **Degenerate slivers stop the mesher.** `BRepMesh_IncrementalMesh` refuses a face
  it cannot triangulate on a B-rep that is geometrically right but carries ~2.1e-6
  mm² sliver faces and 4-gons deviating up to 9 % from planarity. Real OpenSCAD
  emits the same coincident points and tolerates it.
- **An empty union of two valid solids** (`iphone-wall-cradle`, both files): each
  operand meshes correctly alone, but their union returns no faces. Unexplained.
- **The thin-wall cut** (`roof-wall-clamshell`), as described above.

### A crash that was fixed

`Shape()` on a not-done maker throws `StdFail_NotDone`, which **aborted the
process** (`libc++abi: terminating…`, exit 134). `IsDone()` is now checked first,
so an OCCT refusal is an error rather than a hard abort.

## Known gaps (deliberate, for the next pass)

1. **No validity reporting beyond emptiness.** `degradations` / `why_not_brep` are
   still always empty, and an empty boolean result is now an error rather than a
   degradation. A boolean can also return a *non-empty but invalid* shape with
   `IsDone() == true`; `BRepCheck_Analyzer` is not run, and mapping its failures to
   `Degradation` is the next step.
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
- [ ] Derive `fidelity` / `degradations` from `BRepCheck_Analyzer` (an empty
      result is now an error; validity is still not checked).
- [ ] Resolve the thin-wall boolean (`roof-wall-clamshell`). This needs boolean
      robustness knobs the current FFI does not bridge, so it means vendoring the
      FFI crate or moving to OCCT 7.9+.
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
