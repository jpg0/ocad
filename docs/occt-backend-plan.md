# OCCT backend plan

Status: **seam landed; the OCCT backend builds and passes the spike suite; the
Shell can switch engines at runtime.** Per
[ADR §Kernel](adr/0001-architecture.md), amended by
[ADR §Kernel](adr/0001-architecture.md). A vcad-only build
(`default = ["vcad"]`) still defaults to vcad and is green
(`cargo test --workspace`, `cargo clippy --workspace -- -D warnings`). A
two-backend build adds OCCT, passes the same spike tests plus clippy, defaults to
OCCT, and can switch per invocation:

```sh
CMAKE_POLICY_VERSION_MINIMUM=3.5 \
  cargo build -p kernel-host --features occt-builtin   # compiles vcad AND occt
target/debug/kernel-host --backends                    # {"backends":["vcad","occt"],"default":"occt"}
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
is fine because ADR §Boundary sends a whole tree per request and nothing reused the
intermediate `Solid`). Tessellation stays a per-request `deg`; each backend maps
it to its own knob. `backends::available()` reports the compiled-in set and
`backends::default_backend()` the one used when nothing is chosen; a missing
backend is a loud error, never a silent fallback.

## The OCCT backend

Written against `opencascade-sys` 0.3 (OCCT 8.0). Mapping:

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

A boolean is checked for an empty result: `boolean()` counts faces with a
`TopExp_Explorer` over `TopAbs_FACE`, so an empty cut cannot come back as a mesh
and be reported as `fidelity: analytic`. An empty **difference** or **union** is
still refused by name, because both are the shape of a mistake — the thin-wall cut
below and the `iphone-wall-cradle` unions were both real bugs. An empty
**intersection** is a *degradation* instead: clipping a child that does not reach
is ordinary geometry (`cylindric_bend` slices its child into cubes, and every slice
past the child's end intersects nothing), so the Model renders and says what
happened, and `isDegraded` turns the Shell's status line. It also gives the OCCT
backend its first `degradations`, which item 1 of the known gaps wanted.

### The thin-wall cut, and the face soup behind it

`roof-wall-clamshell.scad` cuts a **2 mm shell** — one hull strictly inside
another by 1.95–2.0 mm over a ~400 mm model — with a sphere. `BRepAlgoAPI_Cut`
used to compute for ~2 minutes and return a shape with no faces. It was not
scale-relative (1/10 and 1/100 behaved identically) and not the grouping:
redistributing the difference as `(A − hullB) − sphere` or `(A − sphere) − hullB`
was *worse*, not better. **The failure was ours, not an OCCT version limitation.**

`hull.rs` and `polyhedron.rs` built their shells as **face soups**: every face
owned its own edges and vertices, so no two edges ever shared a vertex and the
result could not be used as a boolean operand again.
`BRepBuilderAPI_MakeEdge(gp_Pnt, gp_Pnt)` mints its own two vertices, so
`BRepLib_MakeWire::Add` took its "copy the edge" branch for every edge of every
wire built from more than one cached edge. Sharing vertices — and, in
`polyhedron.rs`, keying the edge cache by the **unordered** vertex pair instead of
the directed one, with the face's vertex list rotated to start at a low-to-high
edge — removes the copy path entirely:

| shape | faces | edges | vertices | open edges |
|---|---|---|---|---|
| `Hull{Cube 4x4x4}`, before | 12 | 36 | 32 | **36** |
| `Hull{Cube 4x4x4}`, after | 12 | 18 | 8 | **0** |
| 4-gon prism `Polyhedron`, before | 6 | 24 | 24 | **24** |
| 4-gon prism `Polyhedron`, after | 6 | 12 | 8 | **0** |

Each is pinned by a test asserting the connected topology *and* the enclosed
volume. Hull meshes stayed identical, and the clamshell now renders: corpus render
went **36/65 → 43/65** with nothing lost (see `openscad-corpus.md`; it is 46/65
today, after BOSL2's anchored built-ins and the partial `ring(angle=…)`). The
boolean test that was `#[ignore]`d because the cut came back empty now passes and
asserts the successful cut — the node that was refused now renders at 19712.7128.

The FFI layer is no longer the wall either. The robustness knobs the earlier
analysis reached for — `SetFuzzyValue`, `SetRunParallel`, `SetNonDestructive`,
`SetGlue` — are now bridged by our fork of `opencascade-sys` (ADR §Kernel), which
also carries the `BRepBuilderAPI_MakeEdge`-from-two-vertices binding the
shared-vertex fix needs. They were never the cure: a fuzzy value addresses
sub-micron coincidence, not a genuine 2 mm wall.

### Same-domain faces and a lost-union guard

OCCT's 2D boolean leaves coplanar faces unmerged: `BRepAlgoAPI_Fuse` of a 10×10
planar face at (0,0) with a 10×10 at (5,5) returns **3 faces** where it should
return 1 — right area (175), broken topology. `ShapeUpgrade_UnifySameDomain` **is**
bridged (`shape_upgrade.rs`) and merges them, but applying it to *every* boolean is
harmful: measured while the clamshell cut was still failing, it took that cut from
13 s to over 300 s. So it is scoped by a predicate — unify only when the result
**encloses no volume**
(`BRepGProp::VolumeProperties(only_closed = true)` sums only closed solids) **and
every face is a `Geom_Plane`**. A solid result is therefore never touched, and a
zero-volume *non-planar* result (an open shell) is excluded too. Pinned by a test
that a 3D cube union keeps the boolean's own 20 vertices / 36 triangles.

A second, independent guard: if both operands enclose a volume, their union must
too — otherwise the boolean is refused, naming the operation and both nodes. That
turns a silently wrong zero-volume union, which previously only failed later and by
luck during meshing, into an accurate refusal at the boolean.

A third guard covers a fused union that keeps a volume but **drops an operand**:
if the result has open edges, the operands' own volumes plus their `Common` must
account for the result's volume, or the boolean is refused naming the operation and
both nodes. This is what `magnifica tray.scad` used to hit — a union silently
dropped 282.139 mm³, the speedbump, leaving a face the mesher could not
triangulate. The guard deep-copies both operands before its `Common`; the booleans
themselves do not, because `clone_shape` is a shallow
`TopoDS_Shape_to_owned` and `eval`'s memo aliases the very TShapes
`BRepAlgoAPI_*` mutate (see Known gaps).

### What is still not fixed

- **A negative offset of a region with a hole poisons the next boolean** — a bogus
  vertex tolerance on the hole's seam vertex, ~0.75 × the part's bounding-box
  diagonal. The fix belongs in `offset.rs`; `boolean()` can neither detect nor
  repair it, because the FFI bridges no vertex-tolerance accessor and no
  `ShapeFix_*`. See `openscad-corpus.md` for the measurements — though the Model
  that used to show it, `rc-battery-cover/rc_battery_cover.scad`, now renders
  (−0.0250%), so the entry is stale there too.
- **Degenerate slivers stop the mesher.** `BRepMesh_IncrementalMesh` refuses a face
  it cannot triangulate on a B-rep that is geometrically right but carries ~2.1e-6
  mm² sliver faces and 4-gons deviating up to 9 % from planarity. Real OpenSCAD
  emits the same coincident points and tolerates it.
- **`revolve.rs` accepts `segments` and ignores it.** `bulkhead-connector.scad`
  renders at **+25.7%** against OpenSCAD (`-v2` at **+3.8%**): the collar's hex
  body is `cyl($fn=6)` lowered to `RotateExtrude`, and the backend builds a smooth
  analytic revolution. This is ADR §Facets's deferral, now warned by name.
- **A `hull()` of a sampled sphere is inscribed.** `roof-wall-clamshell` renders
  at **−0.46%**: `hull()` samples its child at a hard-coded `deg 5`, and refining
  the request's `deg` does not move it (deg 15, 5 and 2 all give 435042.292 against
  436803.743 converged at `$fn=1000`).
- **A loft cannot rule between layers whose edge counts differ.** `Loft` builds each
  layer by offsetting the profile with OCCT's `BRepOffsetAPI_MakeOffset`, and that
  offset does not always keep the profile's edge structure — a roundover deeper than
  a concave corner's own edges swallows them, so two neighbouring layers come back
  with, say, 10 and 14 edges and `BRepOffsetAPI_ThruSections` refuses to pair them up
  ("OCCT left the two layers unjoined"). It is the Kernel's, not a front-end's: the
  same profile handed to BOSL2's own `offset_sweep` fails identically, and
  `CheckCompatibility(false)` only turns the refusal into a wrong band that `is_band`
  then rejects. It is what stops `polyRoundExtrude` from lowering to a sweep, since
  Round-Anything's own `polyhedron` renders those Models today and lowering them would
  trade a working mesh for a refused sweep — `treadmill-clip/treadmill_ipad_clip_new_v2.scad`
  is the Model that shows it, and
  `a_loft_whose_layers_offset_into_different_edge_counts_is_refused` in
  `crates/kernel-host/tests/occt_loft.rs` is the reproducer, kept `#[ignore]`d.

  Two ways to pair the layers were tried and both fail, so the next attempt should
  start from these rather than repeat them. **Sharing the wires' vertices** (the
  Hull/Polyhedron face-soup repair) does not help — `ThruSections` still refuses, so
  the edge *counts*, not the topology, are what it cannot pair. **Cutting both wires
  at corresponding corners** — the profile's own corner offsets, or the union of the
  two wires' vertices — does give the layers the same structure, but the band OCCT
  then rules is rejected by `is_band`, and cutting by a *facet* instead (resample both
  wires to N points and let `ThruSections` rule between polylines, which needs no
  pairing at all and renders the reproducer at 15° and 3978.31 mm³) builds sliver
  faces that `BRepMesh_IncrementalMesh` refuses at `deg 5` — the gap already recorded
  below. So the faceted band trades a refused sweep for a refused mesh, and neither is
  a fix.

  The faceted band was then instrumented, and it rules out the obvious next idea: it
  is **96 four-edge side faces plus two 96-edge caps**, and the face the mesher
  refuses is *face 3, a side quad* — so the caps are not what makes slivers, and
  rebuilding them from the original layer outlines (which would need the shell
  assembled from shared edges, as `hull.rs` does) would not help. What is left is the
  resampling itself: it picks each of the N points by snapping to the nearest dense
  sample, so two consecutive points can land on the *same* sample and the quad between
  them is degenerate, and its wrap-around at the start of the wire is where the first
  such quad appears. Interpolating between samples instead of snapping is the next
  thing to try, and it is small — but it has to handle the wrap, and a first attempt
  at it made the reproducer fail at `deg 15` as well, so it is not yet right.
- **A general transform makes a solid approximate, and the next boolean can fail.**
  A non-uniform `Scale` cannot be a `gp_Trsf`, so `scaled()` goes through
  `apply_general_transform` (`gp_GTrsf`), which OCCT answers by approximating the
  curved geometry. Two solids that met on an exactly coincident face therefore no
  longer meet exactly, and a union of them comes back with open edges:

  ```scad
  $fn=50;
  module hem() { intersection() { sphere(12.5); translate([-12.5,-12.5,0]) cube([25,25,25]); } }
  union() {
    translate([0,0,3.125]) scale([1,1,0.5]) intersection() { hem(); translate([-12.5,-12.5,6.25]) cube([25,25,25]); }
    intersection() { hem(); translate([-12.5,-12.5,-18.75]) cube([25,25,25]); }
  }
  ```

  refused by the dropped-operand guard as "3 of its 8 edges are not shared by
  exactly two faces". The same union without the `scale` renders, and the same
  union with the scaled half expressed as the `Polyhedron` of its own points
  renders — the mesh's shared boundary is exact where the transformed surface's is
  not. This is why the importer keeps the mesh through a non-uniform `zscale`
  (`bosl2-equivalents.md`, "VNF subset"); the fix, if it is wanted, is a fuzzy or
  tolerance-repaired boolean, which is the same work as Known gaps 2 and 3.

### A crash that was fixed

`Shape()` on a not-done maker throws `StdFail_NotDone`, which **aborted the
process** (`libc++abi: terminating…`, exit 134). `IsDone()` is now checked first,
so an OCCT refusal is an error rather than a hard abort.

## Known gaps (deliberate, for the next pass)

1. **No validity reporting beyond emptiness.** `degradations` now carries empty
   intersections and nothing else, and `why_not_brep` is still always empty. A
   boolean can also return a *non-empty but invalid* shape with `IsDone() == true`;
   `BRepCheck_Analyzer` is not run, and mapping its failures to `Degradation` is
   the next step. An empty difference or union stays an error rather than joining
   the degradations, which is deliberate and argued under Boolean robustness.
2. **Boolean failure is coarse.** We `bail!` on `IsDone() == false`; OCCT's
   `Message_Report` / `BOPAlgo_Alert` detail is dropped.
3. **The weld tolerance is a fixed 1e-6 mm.** Fine for mm-scale parts; a
   scale-relative tolerance would be more principled.
4. **`segments` ignored.** ADR §Facets defers true faceting; OCCT stays analytic,
   matching vcad's behavior for the same field. `revolve.rs` takes the field as
   `_segments` and drops it; BOSL2 `offset_stroke`/`offset_sweep` is a silent
   sibling, because it lowers to `Shape::Offset` and no corpus Model sets `$fn` on
   it, so nothing warns (see `openscad-corpus.md`).
5. **Rotation convention.** `Rotate` reproduces vcad's Z→Y→X order by
   construction; a cross-backend parity test should pin it (see below).
6. **`clone_shape` is a shallow copy.** `TopoDS_Shape_to_owned` means `eval`'s memo
   aliases the very TShapes `BRepAlgoAPI_*` mutate. The dropped-operand guard
   deep-copies its operands before the `Common`; the booleans themselves do not, so
   a boolean can still mutate a cached operand. A deep copy on the memo's read path
   is the principled fix.
7. **No structured diagnostic channel.** `Imported` carries `Vec<String>`, so a
   *fidelity loss* (ADR §Facets's warnings) cannot be told from a *problem* in
   machine-readable form. ADR §Facets records the same follow-up from the importer's
   side.

## Provisioning

Our fork of `opencascade-sys` 0.3 targets **OCCT 8.0** (`build.rs` pins
`OCCT_VERSION = (8, 0)`, checked as a `(major, minor)` tuple), with two routes:

- **System OCCT**, dynamically linked:
  `cargo build -p kernel-host --no-default-features --features occt` with
  `CMAKE_PREFIX_PATH` pointing at an OCCT 8 install prefix.
- **Vendored OCCT**, compiled from source by the fork's own `occt-sys` 8.0.1
  (a nested submodule at `third_party/opencascade-rs/crates/occt-sys/OCCT`, so
  clone with `--recursive`), no system change:
  `cargo build -p kernel-host --no-default-features --features occt-builtin`.
  About five minutes cold, self-contained and CI-friendly. It also builds
  FreeType 2.14.3 from `third_party/freetype`, which `.cargo/config.toml` names
  to the fork as `OCCT_FREETYPE_DIR`; OCCT's text is compiled out without it and
  the build refuses to configure rather than shipping glyph stubs that return
  null shapes (ADR §Text).

Two traps found while standing this up, both environmental rather than ours:

1. **OCCT 7.x no longer builds.** The bindings need C++17 and rely on the OCCT 8
   headers: `Handle_*` typedefs are re-declared in `bindings_common.hxx`,
   `TopoDS` and `ShapeAnalysis_FreeBounds` are reached through a `*Statics`
   struct because 7.9 made `TopoDS` a namespace, and `TopTools_ListOfShape::Size`
   is `size_t`. Homebrew's `opencascade` is 7.9.3, so it is not usable.
2. **CMake 4 needs a policy floor.** The crate's `CMakeLists.txt` asks for
   `cmake_minimum_required(VERSION 3.1)`, which CMake 4 rejects. Set
   `CMAKE_POLICY_VERSION_MINIMUM=3.5` in the environment for the build.

OCCT 8 dropped the `BUILD_PATCH` overlay that `occt-sys` 7.8.1 used to strip
modules, so `occt-sys` now switches modules off with
`BUILD_MODULE_Visualization`, `BUILD_MODULE_Draw`, `BUILD_MODULE_DETools` and
`BUILD_MODULE_ApplicationFramework`.

## Remaining work

- [x] Build the `occt` feature and make it pass: the backend compiles against
      vendored OCCT 8.0.1 and passes the spike suite.
- [x] Cross-backend parity at the Shell level:
      `PipelineTests.testSelectsEachAvailableBackendAtRuntime` renders one Model
      through every compiled-in backend and checks the volume agrees.
- [ ] A Rust-level parity test over closure and bounds, not just volume.
- [ ] Derive `fidelity` / `degradations` from `BRepCheck_Analyzer` (an empty
      result is now an error; validity is still not checked).
- [x] Resolve the thin-wall boolean (`roof-wall-clamshell`): the failure was a
      face-soup B-rep of ours, not an OCCT version limitation, and both Models
      render.
- [ ] Honour `segments` in `revolve.rs` (ADR §Facets), and warn on the
      `offset_stroke`/`offset_sweep` path that is still silent.
- [ ] Deep-copy on `eval`'s memo read path so a boolean cannot mutate a cached
      operand (`clone_shape` is shallow).
- [ ] Make the weld tolerance scale-relative.
- [ ] Confirm `Rotate` parity against vcad with a non-trivial angle triple.
- [x] Thread the choice through the Shell: a View ▸ Kernel menu, persisted, with
      the active backend in the status bar (`OPENVCAD_KERNEL` still overrides the
      binary path).
- [ ] Record the backend choice in `AGENTS.md` / `CONTEXT.md`.
- [x] Decide whether OCCT replaces vcad or ships beside it long-term: OCCT leads
      when it is compiled in and vcad stays compiled and selectable (ADR §Kernel).
- [ ] Add the OCCT build to CI (vendored 8.0.1 with the CMake policy floor), or
      accept it stays a local-only build.

## Open questions

- Is LGPL-2.1 dynamic linking acceptable for the Shell's distribution model?
