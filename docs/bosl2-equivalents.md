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
return an "attachable". Our importer handles those names with plain OpenSCAD
semantics, so before this work a BOSL2 call with `anchor=` was **silently
ignored** — exactly the failure ADR §Placement exists to prevent. Any compatibility
layer must therefore either honour those arguments or refuse them by name, and
that is what it does: `cube`, `sphere` and `cylinder` honour the three placement
arguments, and every other override refuses them by name.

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
`position`. The Modelling DSL already models exactly this (ADR §Placement: anchors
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

The rest of the VNF algebra (mesh algebra; only the subset below exists), `metaballs`/`mb_sphere` (implicit
surfaces), `thread_helix` and the rest of `threading.scad` beyond the threaded
rods (helical thread sweeps), OpenLINEFONT-style single-stroke lettering (OCCT has
none, and `IsSingleStrokeFont` still loads those families as outlines),
`beziers`/`nurbs`
constructions, and `isosurface`. These should refuse loudly by name, never be
approximated.

`text3d` is **not** on that list, though this document used to put it there on the
claim that it draws single-stroke lettering. It does not: BOSL2's `text3d` is
`linear_extrude(height=h, center=true)` over `_text(...)`
(`shapes3d.scad:3945`), and `_text` (`builtins.scad:15`) is a straight pass-through
to OpenSCAD's `text()`, so it draws the same filled glyph outlines `text` does and
**lowers** to `linear_extrude` over a `Text2D` — no new op. The importer builds it,
with BOSL2's default placement only (a non-default `anchor`/`spin`/`orient`/`atype`
or `center=true` is refused by name).

## Plan

The work is mostly in `crates/scad-import`, so it gets the same treatment as the
Kernel ops: a `bosl2` module with one file per group, dispatched from the
importer's module table, each group owned by one agent with its own tests. Only
groups 3 (`cuboid` rounding) and 6 (`path_sweep`) need Kernel work, and each is a
single new `Op` plus its OCCT implementation.

## Status

Implemented (each with its own test suite; `cargo test -p scad-import` is 578
tests, `cargo test -p kernel-host --features occt-builtin` is 149):

| group | tests | notes |
|---|---|---|
| directional/axis transforms | 13 | exact BOSL2 sign conventions; `rot(from,to)`; `cp=` centring |
| 2D shapes | 19 | `rect`, `ring` (full and partial), `ellipse`, `round_corners` — point-for-point identical to BOSL2's echoed output |
| 3D shapes | 24 | `cuboid` (anchored, rounded, chamfered), `cyl`, `tube`, `wedge`, `pie_slice` |
| anchored built-ins | 16 | `cube`/`sphere`/`cylinder` with `anchor`/`spin`/`orient`, through the shared placement path |
| partitions/distributors | 14 | `top_half`, `bottom_half`, `grid_copies`, `yflip_copy` |
| `edge_blend` (Kernel) | 4 | the fillet/chamfer the `cuboid` rounding lowers to |
| attachments | 29 | `attach`/`position`/`align`/`attachable`, with the parent geometry published through a thread-local scope stack |
| threading | 41 | `trapezoidal_threaded_rod`/`threaded_rod`; `thread_helix` refused by name |
| `stroke` | 16 | 2D open/closed paths and regions; round/square joints; butt/round/square/chisel caps |
| function forms | 12 | `circle`/`ellipse`/`ring`/`round_corners`/`arc` return point paths; `left`/`right`/`up`/`down`/`fwd`/`back`/`zmove`/`zscale` return 4×4 matrices, or move/scale `p=` when given; `sphere` and `cyl` return a VNF; `top_half`/`bottom_half` cut a VNF; `xrot`/`yrot`/`zrot` return rotation matrices or rotate `p=`; `vnf_bend` bends a VNF |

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
`cylinder(5, 25, 25, anchor=TOP)` imported **silently mis-positioned**. `cube`,
`sphere` and `cylinder` now honour `anchor`, `spin` and `orient` (below); every
other built-in still rejects the BOSL2-only arguments by name (`anchor`, `spin`,
`orient`, `atype`, `cp`, `rounding`, `chamfer`, `edges`, `except`, `realign`,
`teardrop`, `trim`), while genuine OpenSCAD arguments are untouched.

### Attachments (landed)

`attach`, `position`, `align` and `attachable` are implemented. A shape constructor
publishes its own measured geometry (a prismoid, conoid, trapezoid or ellipse)
through a **thread-local scope stack** before it evaluates its children, and
`attach`/`position`/`align` read the innermost parent to resolve the child's anchor
— BOSL2's `$parent_geom`, which the importer now tracks rather than invents. Three
Models that were blocked on this import now — `xmas_tree_collar.scad`,
`Dishwasher spacer.scad` and `cat_shower_door_limiter.scad`.

What is still refused *inside* them, by name rather than approximated:

- the two-anchor `attach(parent, child)`: it overrides the child's own `anchor=`,
  `orient=` and `spin=` with a transform built from a child geometry BOSL2 declares
  as a 2×2×2 box, and the importer builds each shape from its own arguments and
  cannot re-anchor one it has already placed;
- with it, `align=`, `inside=true`, `inset=`/`shiftout=` and `spin="align"`, all of
  which need the child anchor BOSL2 reads from `$attach_to`; and the deprecated
  `norot=true`;
- `attachable()`'s `axis=`/`offset=`/`cp=` and any key whose geometry the importer
  cannot read;
- `position`/`align` against a parent it does not measure — a `ring`,
  `rect(atype="perim")`, or a union with no single measured parent.

### Anchored built-ins (landed)

BOSL2's `attachable()`-wrapped `cube`, `sphere` and `cylinder` are implemented.
The three accept `anchor`, `spin` and `orient` and are placed through the **same
single placement path** the rest of the BOSL2 family uses, so a built-in and its
own children cannot disagree; each publishes its own geometry as the parent, so
`cylinder(anchor=TOP) { …children… }` positions children against the anchored
primitive. BOSL2's `get_anchor` defaults are reproduced — cube `-[1,1,1]`,
cylinder `BOTTOM`, sphere `CENTER` — with `center=` overriding `anchor=` exactly
as BOSL2 does.

`polyhedron` is **not** overridden by BOSL2, so it keeps refusing. `square` and
`circle` *are* overridden by BOSL2, but the importer does not place them, so
`circle(anchor=…)` and `square(anchor=…)` are a known gap: they still refuse
`anchor`/`spin` by name. On the three built-ins that do place, `atype`, `cp`,
`rounding`, `chamfer`, `edges`, `except`, `realign`, `teardrop` and `trim` are
still refused by name, and `polyhedron`, `square`, `circle`, `linear_extrude`,
`translate`, `rotate` and `union` refuse BOSL2 placement outright.

The other gap to record: `attachable(r=5)` without `l=` still refuses even though
the spheroid geometry now exists.

Verified against real OpenSCAD on **167 probes with 0 mismatches**. Corpus Models
gained: `experiments/Untitled.scad` (−0.0893% volume against OpenSCAD) and
`shower-door-limiter/shower_door_limiter.scad` (−0.1261%).

Two pre-existing bugs in the shared anchor machinery were found while verifying,
and both are worth recording because they explain earlier numbers:

- `conoid_anchor_position` used a bounding-box shortcut whenever
  `anchor.x == 0 || anchor.y == 0`, which is wrong for a cone:
  `cyl(h=10, r1=5, r2=2, anchor=RIGHT+TOP)` was **3.0 mm** off, `anchor=RIGHT`
  1.5 mm and `anchor=FRONT` about 1.5 mm. Equal-radii cases were unaffected, which
  is why the earlier 82-probe verification missed it.
- A native built-in used as an `align()` child ignored `$attach_alignment`:
  `align(TOP, FRONT) cube([30,1,1])` was **15 mm** off, `align(LEFT, BOT)` 30 mm,
  and the nested `shower_door_limiter` chain's `cube(1)` child shifts 0.5 mm.

The second is why `shower-door-limiter/cat_shower_door_limiter.scad` is the one
corpus Model whose geometry changed: its two `align(RIGHT+TOP) peg()` cylinders
move by exactly +2.5 in x (the peg's LEFT face, not its axis, now sits on the
parent's corner), and its volume error against OpenSCAD improves from +0.5748% to
about +0.5526%.

### `ring(angle=…)` is a region, not a path

A partial ring is now supported as a **region** (a partial annulus). BOSL2's
`ring()` *function* with `angle` returns an open path, but the `ring()` *module*
hands that path to `region()`, which fills it — confirmed against OpenSCAD, where
`linear_extrude(1) ring(r=10, ring_width=-4, angle=90)` renders 50.260275 against
the analytic sector area 50.2655. Region support was therefore the correct
feature, not path support.

It needed **no new tree op and no kernel change**: it emits the existing
`Shape::Polygon`, and `polygon(ring(…))` and `ring(…)` produce byte-identical tree
JSON. Verified against real OpenSCAD's own `ring()` output and by rendered volume
across eight cases at `$fn=256` — seven exactly 0.0000% and one 0.0007%, which is
mesh-vs-polyhedron noise. Corpus Model gained:
`powder-doser/powder_doser.scad`.

The refusals, all deliberate rather than silent: a scalar `angle > 360` is refused
where BOSL2 renders a self-overlapping polygon; our tiny-angle cutover is slightly
*more* permissive than BOSL2's (at r=10 we build a correct sliver at 0.05° where
BOSL2 errors); a non-default `anchor` on a partial ring is refused because the
importer does not intersect the anchor ray with the ring outline; `cp` on a module
`ring()` is still refused; and `ring(angle=undef)` errors where BOSL2 treats it as
absent.

`powder_doser` renders watertight (0 open edges, 1 body) at **+1.42%** volume,
which is **not** from this feature — it is the pre-existing `$fn`/`segments`
deferral (ADR §Facets) on the analytic `Circle`/`Cylinder`, amplified by a union. The
partial ring alone renders at 0.0000%, and `third_ring` at `$fn=256` and `$fn=1024`
is exact; the same gap appears in constructs containing no partial ring (a full
ring is +0.33%, `tube()` +0.33%, `cylinder()` −0.05%). It is the same known
ADR §Facets gap, not a new one.

### VNF subset

A BOSL2 VNF is an ordinary `[points, faces]` list, so the importer carries it as a
list value rather than a new type. Only the pieces below exist, and everything
else on a VNF is refused by name:

- `sphere()` as a function is `spheroid(style="orig")`: `hsides` from `$fn`/`$fa`/
  `$fs` exactly as BOSL2's `segs()`, `ceil(hsides/2)` rings offset half a step from
  the poles, and the two polygon caps. `anchor`/`spin`/`orient` are refused.
- `top_half`/`bottom_half` as functions run `vnf_halfspace` with `closed=true`.
  Each face is clipped against the plane, cut points and vertices within 1e-7 are
  welded (BOSL2 leaves duplicates), and the cut edges are chained into one cap
  polygon. A cut that leaves more than one outline (holes or islands) needs
  BOSL2's region triangulation and is refused, as is a concave face or an open
  outline. Paths and regions are refused.
- `zmove`/`up`/`down`/`left`/`right`/`fwd`/`back` and `zscale` with `p=` move or scale a
  VNF, a point or a list of points; a negative `zscale` reverses the faces.
- `xrot`/`yrot`/`zrot` as functions rotate `p=` (a VNF, a point or a list of
  points) or, with no `p`, return the 4×4 rotation matrix; `cp` is refused.
- `cyl()` as a function builds the VNF BOSL2's `cylinder()` returns for a plain
  cylinder or cone (`sides` from `$fn`/`$fa`/`$fs`, vertices at descending angles),
  and for `chamfer`/`chamfer1`/`chamfer2` on an equal-radius cylinder the revolved
  profile `rotate_sweep` builds (a chamfer as large as the radius closes on the
  axis). `center=false` lifts it by half its length. `rounding*`, a chamfer on a
  cone, a negative chamfer, `chamfang`, `from_end`, `circum`, `realign`, `shift`,
  `teardrop`, `texture`, `extra*` and `anchor`/`spin`/`orient` are refused.
- `vnf_bend(vnf, r, d, axis)` follows BOSL2: the default radius is the largest
  absolute `z` (`y` for `axis="Z"`), the cut count is
  `1 + ceil(segs(r) * extent / (2πr))`, every face is split at those cuts, and each
  point is carried round the axis by `a = sign · coordinate · 180/(πr)`. The slice
  keeps BOSL2's split points; the importer triangulates the pieces itself (ear
  clipping), so a bent surface can differ from BOSL2's by the diagonal it picks,
  which is a facet-sized volume difference (+0.05% on the tab clip ring). A concave
  face is refused, and the shape must lie wholly on one side of the bend plane.
- `vnf_polyhedron(vnf)` lowers to the tree's `Polyhedron`; an empty VNF renders
  nothing, and any argument other than `vnf` and `convexity` is refused.

A VNF still reads as the `[points, faces]` list it is — `vnf[0]`, `len(vnf)`,
`is_list(vnf)`, `concat` and `for` all work on it — but it now also carries the
**op tree its idioms mean**, and `vnf_polyhedron` emits that op tree instead of the
mesh. `sphere()` and a plain `cyl()` become the primitive they are, a
`top_half`/`bottom_half` becomes an `Intersection` with a half-space cube sized from
the mesh's own bounds (the same recipe the module form uses, but measured rather
than a fixed 100), and the `p=` moves, rotations and `zscale` become the transform
they are. So a Model that builds a dome out of VNFs converts to spheres,
intersections and transforms rather than to a wall of points.

The mesh is kept — and `vnf_polyhedron` emits a `Polyhedron` — wherever no op says
the same thing: a chamfered `cyl()`, `vnf_bend`, a VNF the Model built by hand, and
anything put through a non-uniform `zscale`. That last one is deliberate: the
Kernel's non-uniform scale is a general transform, which OCCT evaluates by
approximating the curved geometry, so the exact mesh is the better operand
(`occt-backend-plan.md`, "A general transform makes a solid approximate").

Lowering changes what the geometry *is*: an analytic solid is the ideal shape, so
`$fn` stops mattering for it. That is ADR §OpenSCAD's rule for primitives already
(ADR §Facets defers faceting), and it is why the two VNF Models no longer reproduce
OpenSCAD's mesh exactly — `scaled-dome` reads +1.26% where it read 0.000%, because
OpenSCAD renders BOSL2's default-`$fa`/`$fs` mesh and the Model is now the solid
that mesh approximates (`openscad-corpus.md`).

### `stroke`

`stroke(path, width, closed, endcaps, endcap1, endcap2, joints)` is built from the
same parts as BOSL2's 2D branch, one polygon each, unioned: a rectangle per segment
(BOSL2's trapezoid with equal widths), a round or square joint wedge at every
corner (the `arc(d=width)` fan with BOSL2's overshoot points, its facet count from
`quantup(segs(width/2), 4)`), and an endcap at each end of an open path. `closed`
defaults to true for a region (a list of paths, each stroked) and false for a point
list; endcaps are refused on a closed path, as BOSL2 does. Endcaps are `"butt"`/
`false`, `"round"`/`true` (the default, `max(8, segs(0.5))` facets as in BOSL2's
`_shape_path`), `"square"` and `"chisel"`; joints are `"round"` and `"square"`.
Verified against OpenSCAD with `linear_extrude(1)` on six paths (corner, closed,
square cap and joint, mixed caps, a two-path region, an irregular polyline): the
volume and bounds agree to the printed digit, and `shower_rail_support.v1.scad`
matches at 49420.02.

Refused by name: per-vertex widths, `dots`, arrow/tail/`x`/`cross`/`line`/
`diamond`/`dot`/`block` endcaps and custom endcap paths, other joint shapes,
`endcap_*`/`joint_*`/`dots_*` parameters, `trim*`, `singleton_scale` and a one-point
path, 3D paths and children.

`scaled-dome/scaled_dome.scad` uses the first chain and matches OpenSCAD's volume
and bounds to the digit (5863.11). `tap-button/tap_button.v2.scad` uses all of it
and renders at 1273.74 against OpenSCAD's 1272.86 (+0.07%) with identical bounds.

### Refused by design

Refused rather than approximated, with the reason:

- the `ring()` **function** with no `angle` (a region of two paths) — the tree
  carries neither;
- the rest of the tag family — `tag_diff`, `intersect`, `tag_intersect`,
  `tag_conv_hull`, `tag_scope`, `recolor`, `hide_this` — and `face_mask`,
  `corner_mask`, `face_profile`, `edge_profile`;
- `rounding_edge_mask` with a tapered radius (`r1` differing from `r2`), an
  `ang` other than 90, or `anchor`/`spin`/`orient`; and `edge_mask` on a parent
  that is not a prismoid;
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
  `no_module()` and renders nothing);
- the `ring(angle=…)` divergences listed above: a scalar `angle > 360`, a
  non-default `anchor` on a partial ring, and `cp` on the module form.

### Landed since

`diff()` and the tag family (`tag`, `tag_this`, `default_tag`, `force_tag`,
`hide`, `show_only`, `show_all`, `show_int`) follow BOSL2's own definition, read
from `attachments.scad`: `diff()` evaluates its children three times, with the
`remove` and `keep` tags hidden, with only `remove` shown, and with only `keep`
shown, and returns `(first - second) + third`. A tag is a dynamically scoped
state like BOSL2's `$tag`, and only the shape's *body* is hidden: the children
attached to a hidden shape are still evaluated, under the tag `tag_this()` saved.
Every BOSL2 shape the importer provides, `cube`/`sphere`/`cylinder` included, is
tag-aware; plain OpenSCAD modules such as `linear_extrude` are not, exactly as in
BOSL2.

`edge_mask()` places its children on the selected edges of a prismoid parent with
BOSL2's own rotation table and tags them `remove` unless a tag is already set;
`rounding_edge_mask()` and `chamfer_edge_mask()` build the mask as an extruded
2D section, so it is exact rather than faceted, and read `$edge_length` from the
edge they sit on. `rounding=`/`chamfer=` (and the `1`/`2` end forms) add a
revolved flare at the end of the mask. Measured against OpenSCAD at `$fn=128`
the removed volume agrees to about 1.5% for the flares and 0.4% for the whole
treadmill model, the gap being OpenSCAD's facets.

`cube`/`sphere`/`cylinder` honour BOSL2's `anchor`/`spin`/`orient` and publish
their geometry to their children, and `ring(angle=…)` builds a partial ring as a
filled region — both above.

`cuboid(edges=…, except=…)` lowers to a tree op carrying BOSL2's canonical 3×4 edge
array (`EdgeBlend { treatments, trimcorners }`); `grid_copies` honours
`stagger`/`inside`/`nonzero`/`axes`; `rect` honours `rounding`/`chamfer` per
corner; `cyl` and `tube` lower their rounded and chamfered ends to a solid of
revolution; `path_sweep` and `offset_sweep` are implemented on two new Kernel ops
(`Op::Sweep`, `Op::Loft`); and `offset()` and `os_circle` exist as functions, with
`offset()` matching BOSL2's point list to ≤1e-12.

The corpus's `path_sweep(circle(d=…), path, caps=true)` calls lower to `Op::Sweep`
with a flat cap. The `shape=` there is BOSL2's **function** form — in an argument
position `circle(d=62)` returns a 64-point path at `$fn=64`, not the module's
geometry — and the two `bulkhead-connector` Models that use it import.
`trapezoidal_threaded_rod` and `threaded_rod` build the thread as a
`Shape::Polyhedron` swept along a helix; `thread_helix` is refused by name.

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
