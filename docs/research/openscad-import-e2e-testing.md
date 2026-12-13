# End-to-end testing of the OpenSCAD importer and the Modelling DSL

A black-box test of `scad-import` and the DSL against the reference OpenSCAD,
driven by the official example files. Every result below is reproducible with
the commands in *Method*.

## What was tested

For each `.scad`:

```
reference   OpenSCAD 2021.01  ->  ref.stl
tree path   scad-import in.scad out.stl                    (Geometry tree -> Kernel)
dsl path    scad-import in.scad model.ml
            engine <libdir> model.ml | kernel-host dsl.stl (Modelling DSL -> Engine -> Kernel)
```

then the three meshes are compared by signed volume, bounding box, triangle
count, and (where the meshes are watertight enough for it) the boolean diff of
your `geomdiff.py`. References are rendered with `-D '$fn=24'` so the
tessellation matches the Kernel's own `segments_for(15) = 24`; without that the
curved solids differ only by faceting.

Corpus: **all 50 official `examples/*.scad`** (Basics, Functions, Parametric,
Advanced, Old), plus **10 targeted edge cases** (axis-angle rotate, mirror,
multmatrix, tip-down cone, `let`, vector-returning function, nested `for`+`if`,
negative scale, two-arg rotate, multi-child union).

The harness is checked in beside this report (`openscad-import-e2e/`):
`compare.py` (full slice), `stlutil.py` (STL summary), `gdiff_phase.py`
(geometry diff), `summarize.py` (tables), and the raw `results.json`.
`meshcheck.py`/`geomdiff.py` from `Documents/OpenSCAD/tools` were used for
validation. (`compare.py` expects the corpus in `scad/<group>/*.scad` beside it
and writes to `out/`; it hard-codes this machine's OpenSCAD path.)

## Headline

- The **DSL printer is faithful**: in every case where both paths ran (7 official
  files + 10 edge cases) the tree render and the DSL render are *identical* —
  same volume, same bounding box, `Δ = 0.000000`. The `~anchor` restorations that
  pay back the DSL's centring (ADR §Placement) round-trip exactly.
- The translator had **two correctness bugs** (`cube` positional `center`, and the
  multi-axis Euler order) — both are now **fixed and regression-tested** (see
  *Fixes applied*). Several language-coverage gaps remain.
- Several failures are in the **Kernel**, not the translator — most seriously an
  `intersection` with a cone that is wrong by 54% and *not flagged*.

## Results — the supported subset

`vol%` is tree vs reference. `fidelity` is the Kernel's own report (ADR §Tree).

| file | ref vol (mm³) | tree vol | vol% | bbox Δ | kernel fidelity | verdict |
|---|---:|---:|---:|---:|---|---|
| `Old/example003` | 23750.000 | 23750.000 | 0.000 | 0.000 | analytic | **match** |
| `Functions/functions` | 494.896 | 494.893 | 0.001 | 0.009 | analytic | **match** |
| `Old/example014` | 5936.760 | 5936.760 | 0.000 | 0.000 | analytic | **match** (was 2.35 mm off) |
| `Old/example004` | 2385.508 | 2200.065 | 7.77 | 0.013 | triangle-soup | Kernel fallback |
| `Basics/CSG` | 7743.882 | 8839.139 | 12.39 | 0.086 | triangle-soup | Kernel fallback |
| `Old/example018` | 2566557 | 2566545 | 0.000 | 0.000 | triangle-soup | **match** (was 20.36% off) |
| `Old/example002` | 12196.122 | 8174.551 | **32.97** | 0.000 | analytic | **Kernel intersection bug (silent)** |
| `Old/example005`, `022`, `024` | — | — | — | — | — | Kernel timeout (>45 s) |

Volumes are from the tree path; the DSL path is identical to it in every row.
`example014` and `example018` moved to exact matches once the translator bugs
were fixed; the cone cases below moved once the Kernel adapter was fixed.

`geomdiff` for `Functions/functions`: 1.1 mm³ left each way across ~500 slivers —
pure faceting; an excellent match. `geomdiff` is unreliable on the
`triangle-soup` outputs (its inputs are not watertight), which is itself part of
the finding below.

## Fixes applied

Three bugs were fixed in our own crates — `third_party/vcad` is untouched; the
front-end and the Kernel adapter absorb its conventions:

1. **`cube(size, center)`.** `prim_cube` now reads the positional `center` flag
   (`crates/scad-import/src/builtins.rs`), mirroring `prim_cylinder`.
2. **Euler order.** `shape.rs` gained `matrix_from_vcad_euler`,
   `vcad_euler_from_matrix`, and `oscad_euler_to_vcad`, and `builtins.rs` routes
   `rotate([x,y,z])`, axis-angle `rotate(a,v)`, and `multmatrix` through them, so
   the emitted `Op::Rotate` angles name the same orientation to vcad
   (`Rx·Ry·Rz`) as OpenSCAD means (`Rz·Ry·Rx`). Because the DSL printer emits
   those same angles and the engine lowers them to the same op, the DSL path is
   fixed too — no engine change is needed.
3. **Widening and zero-radius cones.** vcad's `Solid::cone` is wrong when
   `radius_top > radius_bottom` (it produces a bottom radius of `radius_top` and a
   top radius of `2·radius_top − radius_bottom`). The frustum *volume and bbox are
   symmetric* in `r1/r2`, so this hid for a long time. `crates/kernel-host/src/realize.rs`
   now lowers any such cone to a rotated cone with `radius_bottom ≥ radius_top` —
   the regime vcad renders correctly. This fixes widening frustums
   (`cylinder(r1<r2)`) *and* zero-radius cones (`cylinder(r1=0, …)`), which vcad
   also botched.

Regression tests: `shape::tests::oscad_euler_converts_to_vcad_order`,
`shape::tests::axis_angle_recovers_vcad_euler` (property tests over a spread of
angles including gimbal lock), `cube_positional_center_is_honored`,
`multi_axis_rotate_uses_the_kernels_euler_order`,
`widening_cone_keeps_its_bottom_and_top_radii`, and
`zero_bottom_radius_cone_is_correct_and_closed`.

Re-run after the fixes: `example014`, `example018`, and the cone cases
(`tipdown_cone`, `axisangle`, `rot_twoarg_axis`) all match the reference exactly,
through both the tree and DSL paths. The direct `scad-import in.scad out.stl`,
`--to stl`, `-o`, and `stdin → stdout` CLI forms render identically to the
reference. `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`,
and `dune test` are green.

## Bugs found

### 1. `cube(size, center)` — positional `center` is ignored  *(translator — fixed)*

`prim_cube` (`src/builtins.rs`) reads `center` only from the *named* argument,
while `prim_cylinder` correctly also reads the positional form.

```
cube(2, true);        # OpenSCAD: centred.  importer: corner at the origin
cube(2, center=true); # both centred
```

Repro: `scad-import --to json` on `cube(2,true)` emits a bare `Cube` with no
`Translate`. Impact: any model using the pervasive `cube(N, true)` idiom is
placed wrongly (doubling the bounding box); this is the entire 20% error in
`example018`, and it appears in `example022`, `Basics/hull`, etc.
**Fix:** mirror `prim_cylinder`'s positional-`center` handling in `prim_cube`.

### 2. Multi-axis `rotate([x,y,z])` uses the wrong composition order  *(translator — fixed)*

OpenSCAD composes a 3-axis Euler rotation as `Rz·Ry·Rx`. The Kernel composes it
as `Rx·Ry·Rz`. Since `Shape::Rotate` passes OpenSCAD's angles through unchanged,
**every rotation with two or more nonzero angles is wrong**. Single-axis
rotations are unaffected, which is why most examples still look right.

Verified by matching bounding boxes against both matrix products for
`[10,20,30]`, `[45,45,0]`, `[0,45,45]`, `[90,0,90]`, `[30,20,10]` — the Kernel
output matches `Rx·Ry·Rz` in every case, OpenSCAD `Rz·Ry·Rx`.

Repro:
```
rotate([30,20,10]) cube([10,2,2], center=true);
```
ref bbox `(-5.024,-2.139,-2.994)..(5.024,2.139,2.994)`,
importer bbox `(-5.132,-2.887,-2.382)..(5.132,2.887,2.382)`.

`Old/example014` missed by 2.35 mm for exactly this reason. **Fixed** by
converting OpenSCAD's angles to the Kernel's order in the importer (see *Fixes
applied*).

### 3. `rotate(a, v)` axis-angle inherits bug 2  *(translator — fixed with bug 2)*

`matrix_from_axis_angle`→`euler_from_matrix` is a correct *inverse pair* for the
`Rz·Ry·Rx` convention, but the result is then fed to a Kernel that reads it as
`Rx·Ry·Rz`, so the orientation is wrong.

```
rotate(a=30, v=[1,1,0]) cube([10,2,2], center=true);
```
ref bbox `(-5.086,-1.621,-2.987)..(5.086,1.621,2.987)`,
importer `(-5.086,-2.265,-2.764)..(5.086,2.265,2.764)`.

### 4. `cylinder(r1=0, …)` — broken solid through the tree path  *(fixed)*

`cylinder(r1=0, r2=5, h=10)` becomes `Op::Cone { radius_bottom: 0, … }`. vcad
realized that as a **non-watertight, two-body mesh of double the radius**
(bbox `±10` instead of `±5`; volume 1035 vs the true 258.8; 72 open edges) — and
reported `fidelity: analytic`. The same `radius_top > radius_bottom` cone bug
from *Fixes applied* item 3 is the root cause: the Kernel adapter now flips such
cones, and both the tree and DSL paths yield the correct 258.8 mm³.

### 5. Cones with `radius_top = 0` mesh with inverted winding  *(Kernel)*

`meshcheck` on any `cylinder(r1>0, r2=0)` (and the DSL's tip-down cone) reports
`winding ok  False`. Watertight and single-body, but the triangles are inverted.

### 6. `intersection()` with a cone is wrong and **not flagged**  *(Kernel)*

`example002` is reported `fidelity: analytic` (no degradation) yet comes out
**33% too small**. Isolated:

| intersection | ref | tree | Δ | fidelity |
|---|---:|---:|---:|---|
| cube ∩ cone (`r1=20,r2=5`) | 18013.26 | 8216.46 | **54.4%** | analytic |
| cube ∩ cylinder | 26796.59 | 26818.86 | 0.08% | analytic |
| cube ∩ offset cube | 8000.00 | 8000.00 | 0.00% | analytic |
| sphere ∩ cube | 24614.49 | 24787.15 | 0.70% | triangle-soup |

The `difference` and the cone alone both match exactly; only their
`intersection` fails. This is the failure mode ADR §Tree's fidelity reporting
exists to catch, and here it does not — a silently wrong solid.

### 7. Boolean outputs are not watertight  *(Kernel)*

`Basics/CSG` (union+intersection) and `Old/example002` produce meshes with
`watertight False` (5.5 cm³ / 8.8 cm³ per `meshcheck`) — the Kernel *records*
`boolean-fallback`/`triangle-soup` for CSG but not for example002. `geomdiff`
cannot diff such meshes (it booleans non-solids), which is why the automated
geometry diff is limited to the analytic outputs.

### 8. Kernel timeouts on modest unions  *(Kernel)*

`example005`, `example022`, `example024` time out at 45 s in realization while
OpenSCAD renders each in seconds. `example022` isolated: `roundedBox(…, sidesonly=false)`
(a rounded box built as 3 cubes + 12 cylinders + 8 spheres unioned) runs >60 s.
Parsing and evaluation are instant (`--to json` < 10 ms), so this is the Kernel's
boolean union.

### 9. Language-coverage gaps  *(translator)*

Cases that are valid OpenSCAD and refused or mis-parsed:

- **Unary `+`**: `[-100:5:+100]`, `[+80, 25]` → `parse error: expected an expression, found +`
  (`Old/example019`, `Old/example021`, `Old/example012`).
- **Vector member access** `s.x/s.y/s.z` → `parse error: unexpected character .`
  (`Old/example006`).
- **`assert`/`echo` as expressions**: `function f(x) = assert(cond, "msg") x;`
  → parse error (`Advanced/assert.scad`). Both are supported as modules only.
- **Forward references**: OpenSCAD hoists top-level module and function
  definitions, so calling before defining is legal. The importer evaluates
  sequentially and refuses:
  ```
  foo();  module foo() { cube(2); }   # OpenSCAD ok; importer: `foo()` is not supported
  ```
  This is the cause of the `CSG-modules`, `children`, `children_indexed`,
  `animation`, `LetterBlock`, `logo` refusals. (The README documents the related
  late-binding *variable* divergence but not this one.)
- **2-vector `scale`** (`scale([x,y])`) → `expected a 3-vector` (`Parametric/sign`).
- **`version()`** returns a hard-coded `[2019, 5, 0]` regardless of the
  importer's actual version (`src/builtins.rs`).

### 10. Correct refusals (not bugs)

2D geometry, extrusion, `hull`/`minkowski`, `projection`, `polyhedron`,
`surface`, and `import*` are refused by name with a position — as designed
(ADR §Tree/§OpenSCAD). This accounts for `Basics/{hull,linear_extrude,projection,
rotate_extrude,text_on_cube,logo_and_text,roof}`, `Advanced/{GEB,offset,
surface_image}`, `Old/{example011,example016,example017,example020}`, and the
2D-only `Functions/*` files. `Old/example023` and `Parametric/candleStand.scad`
need external assets (`MCAD/fonts.scad`, a JSON) the importer cannot reach.
`Old/example001` and `candleStand` fail on OpenSCAD's late-binding *variable*
scope, which is a documented divergence.

## The DSL, specifically

- **Round-trip fidelity:** 17/17 renderable models produced byte-for-byte
  equivalent geometry through the DSL path and the tree path (identical volume
  and bounds; `tree|dsl` `geomdiff` empty where checkable). The centring/anchor
  reconstruction, negative-literal parenthesisation, and the tip-down cone
  workaround all behave.
- **It inherits bugs 2/3 and 4** — the printer emits the imported angles and cone
  verbatim, so both paths are wrong together. The fixes above are in the importer
  and the Kernel adapter, so the DSL follows automatically.

## Recommendation

Three bugs are **fixed** (see *Fixes applied*). What remains is:

- **Translator coverage** (cheap, improves how many real models import): unary
  `+`; `s.x/.y/.z` member access; `assert`/`echo` as expressions; hoisting
  top-level module/function definitions so forward references resolve; a sane
  `version()`. Each is a self-contained change in `parser.rs`/`eval.rs`.
- **Kernel** (bugs 5–8, all inside vcad): the silent cone `intersection` (6) is
  the most serious, since it defeats the fidelity reporting that is supposed to
  make exactly this class of error impossible to miss. Then the non-watertight
  boolean fallbacks (7) — which also cap `panoply` at ~6% (2.7% per conical
  hole) — inverted cone winding (5), and union performance (8). None can be fixed
  from `kernel-host` without vcad changes.

If vcad's Euler order is ever changed to OpenSCAD's `Rz·Ry·Rx`, the importer's
conversion (`oscad_euler_to_vcad`) becomes an identity; if vcad's cone is fixed,
the flip in `kernel-host/src/realize.rs` becomes a no-op. Both stay as the
correct adapters until then.
