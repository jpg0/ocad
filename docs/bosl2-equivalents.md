# BOSL2 equivalents

Status: analysis of the BOSL2 surface the corpus actually uses, and the plan for
native equivalents. `docs/openscad-corpus.md` covers the Kernel ops; this covers
the library.

## How BOSL2 is used here

37 Models `include <BOSL2/std.scad>`, but they call only **66 distinct BOSL2
symbols** out of the library's 1428. And the usage is not evenly spread: two
features dominate.

| what | calls | note |
|---|---|---|
| `anchor=` | 124 | BOSL2's anchoring on shapes and transforms |
| `rounding=` | 81 | rounded `cuboid` |
| directional transforms (`up`/`down`/`left`/`right`/`fwd`/`back`/`xrot`/…) | ~170 | trivial to lower |
| `cuboid` | 97 | the main 3D constructor |
| `cyl`, `tube`, `rect`, `ring`, `wedge`, `pie_slice`, `ellipse` | ~100 | BOSL2 shape constructors |
| `attach`/`align`/`position` | ~28 | attachment |
| `path_sweep`/`offset_sweep`/`offset_stroke` | 19 | sweeps |
| `edge_mask`/`rounding_edge_mask`/`diff` | 20 | rounding masks |

Crucially, many of the 66 are **overrides of OpenSCAD built-ins** —
`translate`, `rotate`, `union`, `difference`, `intersection`, `cube`, `circle`,
`square`, `cylinder`, `sphere`, `hull`, `offset`, `scale`, `multmatrix`. BOSL2
redefines them to accept `anchor=`/`spin=`/`orient=`/`rounding=`/`edges=` and to
return an "attachable". Our importer already handles those names with plain
OpenSCAD semantics, so a BOSL2 call with `anchor=` would currently be **silently
ignored** — exactly the failure ADR-0006 exists to prevent. Any compatibility
layer must therefore either honour those arguments or refuse them by name.

## What is worth implementing

Grouped so each becomes one module with one owner.

### 1. Directional transforms — trivial, high volume

`up`, `down`, `left`, `right`, `fwd`, `back` (each a one-axis `translate`),
`xrot`, `yrot`, `zrot` (one-axis `rotate`), `rot` (Euler / `from`–`to`),
`zmove`, `zscale`, `skew` (`gp_GTrsf`, already available), `multmatrix` (exists).
All lower to existing tree ops. ~170 call sites.

### 2. BOSL2 2D shapes — importer only

`rect` (`square` + anchors), `ring` (annulus), `ellipse`, `arc`,
`round_corners` (path rounding — pure 2D maths), `os_circle` (a rounding helper).
All build on `Op::Polygon`/`Op::Circle` and the 2D ops already landed.

### 3. BOSL2 3D shapes — mostly importer only

- `tube(h, od=, id=)` = `difference(cylinder(od/2), cylinder(id/2))` — no new op.
- `wedge` = a triangular prism = `polygon` + `linear_extrude` — no new op.
- `pie_slice` = a 2D pie + extrude — no new op.
- `cyl(r=, h=, chamfer=, rounding=)` = cylinder ± chamfer/fillet.
- `cuboid([x,y,z], rounding=, chamfer=, edges=)` = box with filleted or
  chamfered edges. **Needs one new tree op** (an edge blend with a radius),
  implemented with `BRepFilletAPI` which is already bridged.

### 4. Attachments — the highest-value item

`anchor=`, `spin=`, `orient=` on shapes and transforms, plus `attach`, `align`,
`position`. The Modelling DSL already models exactly this (ADR-0006/0008: anchors
compile to transforms and never reach the Kernel). The importer needs the same
treatment: track a shape's axis-aligned bounds and lower an anchor to a
`translate` plus, for `orient`, a `rotate`. This is also what stops the silent
argument-dropping described above, since a BOSL2-only named argument then has to
be either honoured or refused.

### 5. Partitions and distributors — importer only

`top_half`/`bottom_half` (intersect with a half-space box), `grid_copies`
(replicate a child at grid positions), `yflip_copy` (mirror a copy).

### 6. Sweeps — needs one new tree op

`path_sweep(spine, profile)` = sweep a profile along a polyline/arc spine;
`offset_sweep`/`offset_stroke` build on 2D offset. `BRepOffsetAPI_MakePipeShell`
is bridged, so `path_sweep` is feasible as one op; the offset variants are a
follow-on.

## Out of reach with these bindings

`vnf_polyhedron`/`vnf_bend` (mesh algebra), `metaballs`/`mb_sphere` (implicit
surfaces), `trapezoidal_threaded_rod` and the rest of `threading.scad`
(helical thread sweeps), `text3d` (no font bridge), `beziers`/`nurbs`
constructions, and `isosurface`. These should refuse loudly by name, never be
approximated.

## Plan

The work is mostly in `crates/scad-import`, so it gets the same treatment as the
Kernel ops: a `bosl2` module with one file per group, dispatched from the
importer's module table, each group owned by one agent with its own tests. Only
groups 3 (`cuboid` rounding) and 6 (`path_sweep`) need Kernel work, and each is a
single new `Op` plus its OCCT implementation.

## Status

Implemented (each with its own test suite; `cargo test -p scad-import` is 200
tests, `cargo test -p kernel-host --features occt-builtin` is 48):

| group | tests | notes |
|---|---|---|
| directional/axis transforms | 13 | exact BOSL2 sign conventions; `rot(from,to)`; `cp=` centring |
| 2D shapes | 14 | `rect`, `ring`, `ellipse`, `round_corners` — point-for-point identical to BOSL2's echoed output |
| 3D shapes | 24 | `cuboid` (anchored, rounded, chamfered), `cyl`, `tube`, `wedge`, `pie_slice` |
| partitions/distributors | 14 | `top_half`, `bottom_half`, `grid_copies`, `yflip_copy` |
| `edge_blend` (Kernel) | 4 | the fillet/chamfer the `cuboid` rounding lowers to |
| attachments | 9 | see below |
| function forms | 12 | `circle`/`ellipse`/`ring`/`round_corners`/`arc` return point paths; `left`/`right`/`up`/`down`/`fwd`/`back`/`zmove` return 4×4 matrices |

### Function forms

OpenSCAD keeps function and module namespaces separate, and BOSL2 defines most of
its shapes **both** ways. The module forms were implemented first; the function
forms (which return a point path or a matrix rather than geometry) now are too,
dispatched from `bosl2::call_function` before the unknown-function error. Every
value is matched against real BOSL2's echoed output — `circle(r=5)` is 16 points,
`ellipse(r=[12.565668612589091, 7.821903100420145], $fn=100)` is 100,
`ring(r1=130, r2=110, angle=27, $fn=300)` is 46, `left(5)` is
`[[1,0,0,-5],[0,1,0,0],[0,0,1,0],[0,0,0,1]]`.

These forms also see `$fn`/`$fa`/`$fs` from the enclosing scope: the evaluation
environment is threaded into `builtins::call_function` as well as
`call_module`, so `packer2`'s `polygon(round_corners(ring2d, r=2), $fn=300)` — where
the `$fn` is on the enclosing call, not the inner one — produces OpenSCAD's 428
points rather than a default-tessellation approximation.

Note the yield: the function form was the *first* error in ten Models, but only
three became renderable, because the rest were gated by a further construct
(`path_sweep`, `offset_sweep`/`os_circle`, or VNF algebra).

### The silent-argument trap is closed

BOSL2 overrides OpenSCAD built-ins, so before this work a call like
`cylinder(5, 25, 25, anchor=TOP)` imported **silently mis-positioned**. Built-in
modules now reject BOSL2-only arguments by name (`anchor`, `spin`, `orient`,
`atype`, `cp`, `rounding`, `chamfer`, `edges`, `except`, `realign`, `teardrop`,
`trim`), while genuine OpenSCAD arguments are untouched.

### Refused by design

`attach`, `position` and `align` are refused: every corpus use positions a child
against an enclosing parent, which BOSL2 resolves from `$parent` state the
importer does not track, and inventing a parent would be worse than failing. Seven
Models are blocked on this — the largest remaining bucket, and it *grew* as other
blockers cleared.

Refused rather than approximated, with the reason:

- `sphere()` as a **function** (it returns a VNF) and `ring()` with no `angle` (a
  region of two paths) — the tree carries neither;
- the `edge_mask` family, including `rounding_edge_mask` (a VNF mesh) and
  `chamfer_edge_mask`: they need `$parent_geom`, `$edge_length` and tag state the
  importer does not track;
- `diff()`, which is BOSL2's tag-aware `difference()`. A `$tag` binding inside a
  *called module body* changes the answer — measured 999 mm³ against 1000 for the
  plain union — so lowering it to `union(children)` would be silently wrong;
- `cuboid(…, trimcorners=false)`. OCCT always builds a corner patch where blends
  meet, so the untrimmed solid cannot be produced, and emitting the trimmed one
  silently would be wrong (measured 946.634365 untrimmed against 945.637671
  trimmed, and 911.655741 against 907.668964 with every edge treated);
- a fillet and a chamfer meeting at the same corner, which OCCT returns `NotDone`
  for in either order;
- `offset_sweep`'s chamfer and `top_hole`/`bot_hole` forms, `path_sweep`'s
  `twist`/`scale`/`normal`/`method`, `offset()`'s `chamfer`, `return_faces` and
  `same_length`, the `points=`/`corner=` forms of the path functions,
  `polygon(paths=)`, and `round_corners` given children (BOSL2's module there is
  `no_module()` and renders nothing).

### Landed since

`cuboid(edges=…, except=…)` lowers to a tree op carrying BOSL2's canonical 3×4 edge
array (`EdgeBlend { treatments, trimcorners }`); `grid_copies` honours
`stagger`/`inside`/`nonzero`/`axes`; `rect` honours `rounding`/`chamfer` per
corner; `cyl` and `tube` lower their rounded and chamfered ends to a solid of
revolution; `path_sweep` and `offset_sweep` are implemented on two new Kernel ops
(`Op::Sweep`, `Op::Loft`); and `offset()` and `os_circle` exist as functions, with
`offset()` matching BOSL2's point list to ≤1e-12.

`offset_sweep` is worth its own note: the tree carries the profile and BOSL2's
per-layer `[delta, z]` list, and the **backend** offsets each layer analytically,
so no tessellation enters the tree (CONTEXT.md requires that). A plain prism is not
a substitute — measured 391.752 against 400 for one corpus call and 719.695 against
753.255 for another — so it is implemented properly or refused, never approximated.

## Update: the include, children, and shear

Three further blockers are closed.

- **`include <BOSL2/std.scad>` works.** `std.scad` is a 45-line umbrella over
  ~77,000 lines, so it is *intercepted*, not parsed
  (`crates/scad-import/src/libraries.rs`): the include marks BOSL2 as available,
  the anchor constants (`TOP`, `UP`, `BOTTOM`, `DOWN`, `LEFT`, `RIGHT`,
  `FRONT`/`FWD`, `BACK`, `CENTER`) are injected as 3-vectors **only when it is
  present** — so the names stay free in plain OpenSCAD — and the API is served
  natively. `<…>` includes now also resolve against `$OPENSCADPATH` and
  `~/Documents/OpenSCAD/libraries`. `version_num()` is answered for models that
  branch on it.
- **Shape constructors take children.** `cuboid`, `cyl`, `tube`, `wedge` and
  `pie_slice` (and the 2D `rect`/`ring`/`ellipse`) render a children block inside
  the shape's own frame — BOSL2's `attachable(…) { _shape(…); children(); }` — and
  the anchor/spin/orient transform moves both. Verified against real BOSL2 by
  comparing bounding boxes for each constructor.
- **`skew` is implemented.** A general affine op (`Op::Affine`, a 3×4 row-major
  matrix) now exists end to end, so `skew` lowers to it exactly instead of being
  refused, with the angle forms lowering to their tangents as BOSL2 does.
  `multmatrix` uses the same op, so it no longer approximates a shear as
  rotate·scale.

Also fixed along the way: arithmetic against an undefined variable (a misspelled
`BOT` for `BOTTOM`) reached an unchecked `expect()` and panicked; it is now a
diagnostic.
