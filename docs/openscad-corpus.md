# OpenSCAD corpus: `~/Documents/OpenSCAD/projects`

Status: analysis of 91 `.scad` files (66 excluding `backups/` and `_unsaved-backups/`).
Two of those, `gopro-mount/gopro_mounts_mooncactus.scad` and `tap-button/tap_button.v1.scad`,
are excluded from the corpus at the owner's request, which leaves **64 Models**.

Current: **57 of 64 import, 54 render**, measured by importing and then rendering
every Model through the OCCT backend, which is the default in an OCCT-bearing
build, so no flag is needed there; a vcad-only build needs `--backend occt` (or
View ▸ Kernel ▸ OpenCascade) for the Models that use 2D ops. One Model sets the
budget for a pass: `bulkhead-connector/bulkhead-connector-v2.scad` renders in about
3m45s, so a pass that allows each Model less than that reports 51 rather than 52,
and the shortfall reads as a failure. Three import and do not render:
`experiments/fillets2d.scad` and `fillets3d.scad` (both in the Kernel's 2D
`offset()`, below) and `magnifica/v2_render_check.scad`, whose gap is in the
**importer, not the Kernel**. The Model stubs `cuboid` before including the real
one: line 14 is `module cuboid(s) { cube(s, center=true); }`, then line 22
includes the real Model, whose own `include <BOSL2/std.scad>` defines BOSL2's
anchored `cuboid`. OpenSCAD's include is an ordinary definition, so the later one
wins and the cube is bottom-anchored. Our front-end resolves a user module ahead
of a BOSL2 native whatever the order, so it takes the stub, drops `anchor`, and
centres the cube — which swallows the spout tube and makes the difference empty.
Given the corrected tree our Kernel renders it at **+0.00029%** of OpenSCAD's
182239.981407, and OpenSCAD renders the *same tree* empty too, so the empty-result
guard is not false-firing. A precedence-only fix is wrong: OpenSCAD's variable
semantics here are not "last wins" — the stub's `FWD = 0` makes BOSL2's
`FWD = FRONT` evaluate to undef — and letting BOSL2's definitions win renders the
Model at **−10.157%**. The Model is not buggy.

**The text pass did not move the corpus; the vertical-alignment pass moved one
Model as far as the importer.** `text` and `text3d` were built
(`docs/specs/text.md`), and re-measuring every Model before and after that work —
importing each one with the importer built from `dc8ab64`, the last commit before
`text` reached the front-end, and again with the one after it, rendering both trees
through the OCCT backend — gave the **identical table**: 51 of the 63 Models of the
analysis above imported and 50 rendered, before and after. The one Model added to
the corpus since (`egg-sucker/egg sucker rewrite.scad`) imports and renders too,
which is where the 52 and 51 came from. `valign` then reached the tree
(`docs/specs/text.md`, M6), and the corpus moved from **55 and 52 to 56 and 52**:
`bottle-base/bottle_base.scad` imports now, and still does not render. What the
four `text` callers actually need:

- `smash-container-clip/smash_container_clip.scad` passes `text(undef, …)`: its
  label is a variable whose only assignment is commented out, so the text renders
  as nothing — it imports and renders both before and after, and never needed the
  op;
- `bottle-base/bottle_base.scad` wants `valign="bottom"`, and it gets it: the
  importer emits `"vertical_alignment": "bottom"` and the Kernel shifts the label
  to the frame that name means. It renders now (3118 triangles for `"bottom"`,
  3120 for `"baseline"`, 1920 for `"center"`; `"top"` still stops at an empty
  union), but a vertical frame was never what was missing. Its label is 135 mm long
  once `size` is scaled as OpenSCAD scales it (below), the bend it is cut into is
  150 mm long, and the slices past the label's end have no ink left under *any* of
  the four frames — a vertical shift moves a label's height, never its length. What
  stopped it was the Kernel refusing a boolean whose result has no faces, and that is
  a **degradation for intersections now** rather than an error
  (`occt-backend-plan.md`), so the Model renders carrying two of them — it carried
  eight before the scale was corrected, because a 0.72x label is a shorter one. The
  old note that neutralising the `valign` by hand left "the intersection that held
  the label with nothing left in it" was this same slice, and vertical alignment
  was never its cause: the measurement is in `docs/specs/text.md` (M6);
- `experiments/fillets2d.scad` and `fillets3d.scad` do **not** need a 3D offset,
  which this note said when it was first written and the measurement contradicted:
  both offset 2D children. They import now that `Text2D` and `projection()` are
  classified as the 2D shapes they are (below), and both stop at the Kernel's 2D
  `offset()`: `fillets2d` chains `offset(r = -r) offset(delta = r)` over a region
  with a hole, where the sharp inward case is the OCCT crash `offset.rs` refuses
  outright and the round one simply fails; `fillets3d` meets the same guard first,
  and behind it the three `projection()` nodes it builds with `cut = false` still
  need hidden-line removal;
- `frank-green-strap/frank green strap.scad` calls BOSL2's `text3d()`, which this
  note called single-stroke lettering and refused for that reason. It is not:
  `text3d` is `linear_extrude(height=h, center=true)` over `_text(...)`
  (`shapes3d.scad:3945`), and `_text` (`builtins.scad:15`) is a straight pass-through
  to OpenSCAD's `text()`, so it draws the same filled glyph outlines `text` does and
  lowers to `LinearExtrude` over the `Text2D`. The importer builds it, so the Model
  imports and renders (below).

The seven Models that do not import, by kind: **6** produce no geometry at all, and
**1** needs BOSL2's `minkowski()`. The three
that import and do not render: the two fillet Models above and
`magnifica/v2_render_check.scad`, which fails in the module-precedence gap described
at the top.

**The `text3d` pass moved one Model, and it was the last one text was blamed for.**
`text3d` used to be refused by name on a claim that turned out to be false — that it
draws single-stroke lettering — so `frank-green-strap/frank green strap.scad` was
counted as a text gap. Lowering it to `linear_extrude` over the `Text2D` is what the
Model needed: re-measured with `tools/measure-corpus.py`, the corpus goes from
**56 and 53 to 57 and 54**, and the Model renders at **24,208 triangles, analytic**,
with no degradations. Its `font=":style=bold"` is the other half of the pass: the
importer draws the bundled face and **warns** that the style was not applied, rather
than refusing the whole Model for a weight the build does not carry. Nothing else
moved.

**And the Model is volume-verified, which needed the text scale corrected first.**
It read 2.5% heavy against OpenSCAD until then, and the cause was not the Model:
OpenSCAD drives FreeType at 100 dpi where 72 was meant, so its `size` is an em of
`size × 100/72` (its own bug #4304, `FreetypeRenderer.cc`), while ours was a true em.
With the importer scaling `size` by 100/72, and OpenSCAD given the same face through
`OPENSCAD_FONT_PATH`, the two agree: **3722.81 mm³ against OpenSCAD's 3722.60**, or
**+0.0057%**. Matching the face is what makes that check possible at all — this
machine has no plain Noto Sans, so OpenSCAD substitutes its bundled Liberation Sans
and returns byte-identical geometry for two different family names, which is why the
earlier comparisons here were between typefaces. The isolated op agrees exactly:
`text("H", size=100)` is 99.167 tall in both, **-0.000%**.

**A defect the text work left behind, and what it cost.** `is_2d` classifies a
Model's shape for the ops that need a 2D child — `offset()` and `rotate_extrude()`
— and it had no arm for `Text2D`: a text child was called 3D, so
`offset(r = 1) text("x")` and `rotate_extrude() text("x")` were refused as "offset
of a 3D child", which is both wrong and misleading, and `projection()` was called
3D whenever `cut = false`. Both arms are fixed, which is what moves the corpus from
52 to 54 import: the Kernel already renders `offset(text)` analytically, and a
`projection()` is a 2D object in OpenSCAD whatever the Kernel then does with it —
so the refusal now comes from the Kernel, at the layer that actually cannot do it.

The pass before this one gained three Models and changed one Model's geometry:

- `experiments/Untitled.scad` and `shower-door-limiter/shower_door_limiter.scad`
  import and render now that BOSL2's anchored `cube`/`sphere`/`cylinder` are
  implemented, at **−0.0893%** and **−0.1261%** volume against OpenSCAD;
- `powder-doser/powder_doser.scad` imports and renders now that `ring(angle=…)`
  builds a partial ring as a region. It renders watertight at **+1.4186%**, and
  that residual is neither this feature nor a geometry error: our fused **B-rep**
  encloses exactly the sum of its operands (excess 0.000000), and the fused *mesh*
  converges onto it as the request refines — 2940.310 at `deg 15` down to 2917.474
  at `deg 0.5`, against the B-rep's 2917.492. It is a **meshing artifact**: the
  fuse merges the tube's outer cylinder with the ring's outer surface, and OCCT
  bridges a face whose two rims are sampled at 29 and 67 vertices, bulging outside
  the true cylinder. The decomposition is **+0.63152%** from the `$fn`/`segments`
  deferral (ADR §Facets) times **+0.78211%** from that seam;
- `shower-door-limiter/cat_shower_door_limiter.scad` is the one Model whose
  geometry changed: the shared-anchor fix moves its two `align(RIGHT+TOP) peg()`
  cylinders by exactly +2.5 in x (the peg's LEFT face, not its axis, now sits on
  the parent's corner), improving its volume error from +0.5748% to **+0.5526%**.

Nothing else moved. The `$fn` deferral is **loud** (ADR §Facets): the importer warns
when a Model's requested facet count would move a curved surface by more than ~1%
of its radius, so **57 of the 63 Models are warning-free**, with
`bulkhead-connector`, `bulkhead-connector-v2`, `iphone_wall_cradle`,
`iphone-wall-cradle/.build/test_notch_clip`, `secateurs clip` and
`v2_render_check` warning.

The previous reconciliation had gained seven Models that did not render before:
`bulkhead-connector.scad`, `bulkhead-connector-v2.scad`,
`iphone-wall-cradle/iphone_wall_cradle.scad`, `iphone-wall-cradle/.build/test_notch_clip.scad`,
`magnifica/magnifica tray.scad`, `roof-wall-clamshell/roof-wall-clamshell.scad`
and `roof-wall-clamshell/roof-wall-clamshell-v2.scad`. Nothing was lost then: 34 of
the 36 Models that rendered before are **bit-identical** in volume, and the two
that changed moved *toward* OpenSCAD (`magnifica drip tray v2` 0.2994% → 0.0002%
and `v3` 0.3043% → 0.0007%).

Four Models are not failures: `experiments/compare.scad`,
`flipflop/flipflop with cutout.scad`, `totoro-plug/xmas totoro.scad` and
`trucky/trucky1.scad` render **empty in OpenSCAD too** ("Current top level object
is empty"). Their `import()` targets and library files are missing, and the author
commented the dependent code out. They are not counted as gaps, and the importer
now reports each as "the model produced no geometry". Reaching that diagnosis
turned up a silent bug: the importer dropped empty children, so
`difference(){ empty(); cube(10); }` returned the cube and `intersection(){ empty();
cube(10); }` did too, where OpenSCAD yields nothing (volume 1001 against 1 on the
probe). `difference`, `intersection`, `intersection_for`, `hull`, `offset`,
`rotate_extrude`, `projection` and `resize` now treat an empty child as an empty
operand, pinned in `crates/scad-import/tests/empty_children.rs`.

`egg-sucker/egg sucker.scad` is the one Model that needs `minkowski`, and it needs
it only to offset a body of revolution by a sphere. `egg sucker rewrite.scad`,
beside it, does that as `rotate_extrude(offset(r=1) profile)`, which the importer
and OCCT already render. Against the original at a matched resolution it is
+0.46% in volume under OpenSCAD (10911.9 against 10861.5) and has the same
bounds; the original as written uses a 5-facet sphere and is 6% smaller than
either.

`shower-door-limiter/shower_rail_support.v1.scad` now realises: BOSL2's `stroke()` module
is built for 2D open and closed paths and regions (`bosl2-equivalents.md`, "stroke").
The Model matches OpenSCAD at 49420.02 mm³ with identical bounds.

`scaled-dome/scaled_dome.scad` now realises: the BOSL2 `sphere()` function, `top_half`/
`bottom_half` on a VNF, `zmove`/`zscale` with `p=` and `vnf_polyhedron` are
implemented (`bosl2-equivalents.md`, "VNF subset"). `tap-button/tap_button.v2.scad`
realises too: `cyl()` and `xrot`/`yrot`/`zrot` as functions and `vnf_bend` are
implemented. Both render, and the corpus holds at 57 and 54.

**Those two Models no longer reproduce OpenSCAD's mesh, and that is the VNF pass's
one trade.** A VNF idiom now lowers to the op it means, so a dome built out of VNFs
becomes a sphere and an intersection rather than a `Polyhedron` of BOSL2's facets:
`scaled-dome` converts to 17.7 KB where it was 28.7 KB and carries one mesh where it
carried two, and `tap-button` to 288 KB and eight meshes where it was 458 KB and
seventeen. The cost is that `$fn` stops mattering for the lowered geometry — which
is ADR §OpenSCAD's rule for primitives already, since ADR §Facets defers faceting — so
`scaled-dome` reads **5936.92 mm³ against OpenSCAD's 5863.11 (+1.26%)** where it read
0.000%, and `tap-button` **1278.46 against 1272.86 (+0.44%)** where it read +0.07%.
Neither is less accurate: `scaled-dome`'s `sphere()` takes the default `$fa`/`$fs`,
so OpenSCAD renders a coarse mesh of a solid that encloses 5964.11 mm³, and the
Model is now that solid — which is also why its bounds reach y = ±15.0000 where
OpenSCAD's inscribed mesh stops at ±14.9178, 0.082 mm short. `tap-button`'s bounds
are unchanged, to 0.00000 mm, and both render at fewer triangles (`scaled-dome`
596 → 652, `tap-button` 7400 → 6927, the analytic surfaces tessellating to their own
shape rather than to BOSL2's facets).

What these Models use that the importer does not cover, and what is worth
implementing in the Kernel. `crates/scad-import` refuses every construct below by
name (ADR §OpenSCAD); the question is which refusals to turn into features. The `missing`
column is the analysis as it was written, before several of these landed — `text`
above all, which every Model that calls it still lists here — so the prose above is
the current state and this table is the record of the gap as it was found.


## Models ordered by missing features

Ordered by the number of distinct unsupported constructs (fewest first), then by
size. `—` means the Model only uses constructs the importer already accepts; `libs`
are `use`/`include` targets, which block a Model regardless of its own constructs.


| # | model | LOC | geometry used | missing | libs |
|---|---|---|---|---|---|
| 1 | `magnifica/test_poly2.scad` | 3 | — | — |  |
| 2 | `magnifica/test_bottom.scad` | 5 | — | — | magnifica drip tray v2.scad, std.scad |
| 3 | `xmas-tree-collar/Untitled.scad` | 9 | — | — | std.scad |
| 4 | `xmas-tree-collar/xmas_tree_collar.scad` | 15 | — | — | std.scad |
| 5 | `scaled-dome/scaled_dome.scad` | 16 | sphere | — | std.scad |
| 6 | `dishwasher-spacer/Dishwasher spacer.scad` | 17 | — | — | std.scad |
| 7 | `magnifica/test_poly.scad` | 20 | — | — | std.scad |
| 8 | `magnifica/v2_render_check.scad` | 20 | cube, cylinder | — | magnifica drip tray v2.scad |
| 9 | `treadmill-clip/treadmill clip 1.1.scad` | 27 | cube, cylinder | — |  |
| 10 | `treadmill-clip/treadmill clip 1.2.scad` | 27 | cube, cylinder | — |  |
| 11 | `treadmill-clip/treadmill clip 1.scad` | 27 | cube, cylinder | — |  |
| 12 | `experiments/Untitled.scad` | 31 | cylinder | — | std.scad |
| 13 | `shower-door-limiter/shower_door_limiter.scad` | 31 | cylinder | — | std.scad |
| 14 | `shower-door-limiter/cat_shower_door_limiter.scad` | 42 | cylinder | — | std.scad |
| 15 | `dryer-waste-adapter/dryer-waste-adapter.scad` | 46 | — | — | std.scad |
| 16 | `gopro-mount/GoPro_Mount.scad` | 49 | cube, cylinder | — |  |
| 17 | `treadmill-clip/treadmill_ipad_part.scad` | 66 | cube, cylinder | — |  |
| 18 | `campbed-foot/campbed_foot.scad` | 68 | — | — | polyround.scad, rounding.scad, std.scad |
| 19 | `treadmill-clip/treadmill_ipad_v2.scad` | 73 | cube, cylinder | — |  |
| 20 | `treadmill-clip/treadmill_ipad_clip_new_v2.scad` | 78 | — | — | polyround.scad |
| 21 | `gopro-mount/GoPro_Mount(1).scad` | 81 | cube, cylinder | — |  |
| 22 | `zipper-pull-loop/zipper_pull_loop.v1.scad` | 33 | circle | circle | skin.scad, std.scad |
| 23 | `powder-doser/powder_doser.scad` | 34 | cube, linear_extrude | linear_extrude | rounding.scad, std.scad |
| 24 | `zipper-pull-loop/zipper_pull_loop.v2.scad` | 37 | circle | circle | skin.scad, std.scad |
| 25 | `treadmill-clip/treadmill_ipad_clip_v2.scad` | 131 | cube, surface | surface | std.scad |
| 26 | `treadmill-clip/treadmill_ipad_clip_new_v1.scad` | 164 | cube, cylinder, square | square | polyround.scad |
| 27 | `experiments/compare.scad` | 16 | import, projection | import, projection |  |
| 28 | `packer/packer2.scad` | 18 | linear_extrude, polygon | linear_extrude, polygon | rounding.scad, std.scad |
| 29 | `shower-door-limiter/sliding_door_finger_pull.scad` | 35 | polygon, rotate_extrude | polygon, rotate_extrude | rounding.scad, std.scad |
| 30 | `flipflop/flipflop with cutout.scad` | 36 | hull, import | hull, import | isosurface.scad, rounding.scad, std.scad |
| 31 | `trucky/trucky1.scad` | 41 | linear_extrude, square | linear_extrude, square | fillets2d.scad, fillets3d.scad |
| 32 | `iphone-wall-cradle/.build/test_notch_clip.scad` | 70 | cube, hull, linear_extrude | hull, linear_extrude | iphone_wall_cradle.scad |
| 33 | `shower-door-limiter/shower_rail_support.v1.scad` | 74 | linear_extrude, polygon | linear_extrude, polygon | isosurface.scad, std.scad |
| 34 | `secateurs-clip/secateurs clip.scad` | 102 | circle, square | circle, square | polyround.scad |
| 35 | `smash-container-clip/smash_container_clip.scad` | 107 | linear_extrude, text | linear_extrude, text | rounding.scad, std.scad |
| 36 | `tap-button/tap_button.v2.scad` | 203 | cylinder, hull, sphere, surface | hull, surface | isosurface.scad, std.scad |
| 37 | `bottle-base/bottle_base.scad` | 9 | import, linear_extrude, text | import, linear_extrude, text | bend.scad |
| 38 | `totoro-plug/xmas totoro.scad` | 14 | circle, import, rotate_extrude | circle, import, rotate_extrude |  |
| 39 | `egg-sucker/egg sucker.scad` | 31 | cylinder, linear_extrude, minkowski, projection, sphere | linear_extrude, minkowski, projection |  |
| 40 | `blinds/blind_adapter_v1.scad` | 38 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 41 | `blinds/blind_adapter_v2.scad` | 39 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 42 | `bookmarks/bookmark holder v2.scad` | 49 | cube, import, linear_extrude, polygon | import, linear_extrude, polygon | std.scad |
| 43 | `hairbrush-shelf/hairbrush_shelf.scad` | 66 | cube, linear_extrude, polygon, square | linear_extrude, polygon, square |  |
| 44 | `blinds/blind_adapter_v3.scad` | 72 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 45 | `roof-wall-clamshell/roof-wall-clamshell-v2.scad` | 84 | hull, linear_extrude, polygon, sphere | hull, linear_extrude, polygon | std.scad |
| 46 | `magnifica/magnifica tray.scad` | 85 | circle, linear_extrude, square | circle, linear_extrude, square | polyround.scad |
| 47 | `roof-wall-clamshell/roof-wall-clamshell.scad` | 93 | hull, linear_extrude, polygon, sphere | hull, linear_extrude, polygon | std.scad |
| 48 | `rc-battery-cover/rc_battery_cover.scad` | 96 | circle, polygon, square | circle, polygon, square | polyround.scad |
| 49 | `frank-green-strap/frank green strap.scad` | 126 | import, resize, torus | import, resize, torus | polyround.scad, rounding.scad, std.scad |
| 50 | `bulkhead-connector/bulkhead-connector-v2.scad` | 238 | circle, cube, rotate_extrude, square | circle, rotate_extrude, square | std.scad, threading.scad |
| 51 | `bulkhead-connector/bulkhead-connector.scad` | 245 | circle, cube, rotate_extrude, square | circle, rotate_extrude, square | std.scad, threading.scad |
| 52 | `blinds/blind_end_cap_remix.scad` | 80 | cylinder, import, linear_extrude, offset, polygon | import, linear_extrude, offset, polygon | nurbs.scad, rounding.scad, std.scad |
| 53 | `magnifica/magnifica_drip_tray_bosl2.scad` | 143 | circle, linear_extrude, offset, polygon | circle, linear_extrude, offset, polygon | std.scad |
| 54 | `magnifica/magnifica drip tray.scad` | 196 | circle, cube, cylinder, linear_extrude, offset, polygon | circle, linear_extrude, offset, polygon |  |
| 55 | `magnifica/magnifica drip tray v2.scad` | 259 | hull, linear_extrude, offset, polygon | hull, linear_extrude, offset, polygon | std.scad |
| 56 | `magnifica/magnifica drip tray v3.scad` | 303 | hull, linear_extrude, offset, polygon | hull, linear_extrude, offset, polygon | std.scad |
| 57 | `experiments/fillets2d.scad` | 54 | circle, linear_extrude, offset, square, text | circle, linear_extrude, offset, square, text |  |
| 58 | `magnifica/magnifica tray+collector v2.scad` | 213 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 59 | `magnifica/magnifica tray+collector v3.scad` | 291 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 60 | `magnifica/magnifica tray+collector.scad` | 303 | circle, cylinder, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | polyround.scad, std.scad |
| 61 | `magnifica/magnifica tray+collector v4.scad` | 389 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 62 | `iphone-wall-cradle/iphone_wall_cradle.scad` | 609 | circle, cylinder, hull, linear_extrude, offset, sphere, square | circle, hull, linear_extrude, offset, square | std.scad |
| 63 | `experiments/fillets3d.scad` | 162 | circle, linear_extrude, offset, projection, square, text | circle, linear_extrude, offset, projection, square, text | fillets2d.scad |

## Missing features by frequency


| feature | models | OCCT backend | verdict |
|---|---|---|---|
| `linear_extrude` | 28 | `BRepPrimAPI_MakePrism` on a planar face | feasible |
| `circle` | 20 | planar face from a sampled polygon | feasible |
| `square` | 18 | planar face from four points | feasible |
| `polygon` | 17 | planar face from points/arcs | feasible |
| `offset` | 12 | `BRepOffsetAPI_MakeOffset` on a planar wire | feasible |
| `hull` | 8 | 2D convex hull is easy; 3D hull is a real algorithm | 2D feasible, 3D harder |
| `import` | 7 | STL/STEP readers exist in OCCT, but ADR §Tree excludes them | feasible, needs an ADR decision |
| `rotate_extrude` | 4 | `BRepPrimAPI_MakeRevol` on a planar face | feasible |
| `text` | 4 | `StdPrs_BRepFont`/`StdPrs_BRepTextBuilder` over one bundled font; `halign` and all four `valign` frames honoured, spacing and shaping refused | done, one font |
| `projection` | 3 | `cut=true` is `BRepAlgoAPI_Section`; `cut=false` needs HLR | cut=true feasible |
| `surface` | 2 | heightmap needs a fitting surface builder, not bridged | not yet |
| `minkowski` | 1 | no OCCT equivalent; a Minkowski sum is not an offset | no |
| `resize` | 1 | bounding box + `gp_GTrsf`, both already available | feasible |
| `torus` | 1 | not an OpenSCAD builtin; a user module name | n/a |

## Library blockers


| library | models | note |
|---|---|---|
| `std.scad` | 36 | BOSL2 — thousands of lines; needs the Kernel and tree to grow hugely. Its `attachments.scad` semantics (`attach`/`position`/`align`/`attachable`) are now provided natively, so it blocks only the Models that use the rest |
| `polyround.scad` | 8 | Round-Anything — built on `polygon` + `offset`, so 2D support unlocks part of it |
| `rounding.scad` | 8 | BOSL2 rounding |
| `isosurface.scad` | 3 | BOSL2 isosurface — needs implicit surfaces |
| `magnifica drip tray v2.scad` | 2 |  |
| `skin.scad` | 2 | BOSL2 skin — needs loft |
| `fillets2d.scad` | 2 |  |
| `threading.scad` | 2 | BOSL2 threading — `trapezoidal_threaded_rod`/`threaded_rod` are provided natively; `thread_helix` and the rest are refused by name |
| `fillets3d.scad` | 1 |  |
| `iphone_wall_cradle.scad` | 1 |  |
| `bend.scad` | 1 |  |
| `nurbs.scad` | 1 | BOSL2 NURBS — needs spline construction |

## Implementation plan

Each feature is one OpenCascade backend module under
`crates/kernel-host/src/backends/occt/`, with its own integration test, so the
work is file-disjoint and runs concurrently. The 2D representation
(`Square`, `Circle`, `Polygon`) and `LinearExtrude` are landed first, because
every other 2D feature consumes or produces a planar face.

| feature | where | status |
|---|---|---|
| `square` / `circle` / `polygon` | `occt/sketch.rs` | done |
| `text` | `occt/text.rs`, `engine/lib/text_metrics.ml` | done: `Text2D` from one bundled font, `halign` and `valign` honoured, unsupported parameters refused by name |
| `linear_extrude` | `occt/extrude.rs` | done |
| `rotate_extrude` | `occt/revolve.rs` | done |
| `offset` (2D, sharp join) | `occt/offset.rs` | done |
| `hull` (2D and 3D) | `occt/hull.rs` | done |
| `resize` | `occt/resize.rs` | done |
| `projection(cut=true)` | `occt/projection.rs` | done |
| importer: `square`/`circle`/`polygon`/`linear_extrude` | `crates/scad-import` | done |
| importer: `hull`/`offset`/`rotate_extrude`/`projection`/`resize` | `crates/scad-import` | done |
| importer: `text` | `crates/scad-import` | done: `halign` sets `alignment`, `valign` maps `"top"`/`"center"`/`"bottom"`/`"baseline"` onto OCCT's four frames (`docs/specs/text.md`), `spacing`, `direction`, `language`, `script` and unknown fonts refused by name |
| BOSL2 modules | `crates/scad-import/src/bosl2/` | see `bosl2-equivalents.md` |
| BOSL2 **function** forms | `crates/scad-import/src/bosl2/` | done: `circle`, `ellipse`, `ring`, `round_corners`, `arc` (point paths) and `left`/`right`/`up`/`down`/`fwd`/`back`/`zmove` (4×4 matrices) |
| `offset` (2D) | `occt/offset.rs` | done, both joins (round and sharp); chamfer refused by name |
| `polyhedron` | `occt/polyhedron.rs` | done |
| `path_sweep` | `occt/sweep.rs` | done (`Op::Sweep`, `SweepCap::{None, Flat, Rounded}`) |
| `offset_sweep` | `occt/loft.rs` | done (`Op::Loft`: the tree carries the profile and the per-layer offsets, the backend offsets analytically) |
| edge selection | `occt/edge_blend.rs` | done (`EdgeBlend { treatments, trimcorners }`); `trimcorners=false` refused |
| per-axis `scale` | `occt/extrude.rs` | done (`scale: [f64; 2]`) |
| hull/polyhedron shell topology | `occt/hull.rs`, `occt/polyhedron.rs` | done: faces share edges and vertices (see `occt-backend-plan.md`) |

Out of reach with the current FFI bindings, and left as loud refusals: `surface`
(no surface-fitting builder), `minkowski` (no OCCT equivalent, and not an offset),
`projection(cut=false)` (silhouette needs hidden-line removal), and every Model
that pulls in BOSL2 or Round-Anything. `text` is no longer among them: it is
`StdPrs_BRepFont` over a bundled font (`docs/specs/text.md`), with every parameter
it cannot honour refused by name.

### `offset` join semantics (done)

`Op::Offset` carries a join kind (`OffsetJoin::{Round, Sharp, Chamfer}`), and the
importer picks it the way OpenSCAD's `OffsetNode.cc` does: the positional form and
`r=` are the **round** join, `delta=` the **sharp (mitered)** join, and
`chamfer=true` — only meaningful with `delta=` — the **chamfer** join. `r` wins
over `delta` with a warning, `chamfer` is ignored without `delta`, a `chamfer` that
is not a bool leaves the join sharp, and a bare `offset()` defaults to round r=1.
The backend maps Round to `GeomAbs_Arc` and Sharp to `GeomAbs_Intersection`, and
**refuses Chamfer by name**: `BRepOffsetAPI_MakeOffset` has no chamfer join —
`target/OCCT/include/GeomAbs_JoinType.hxx` declares only `Arc`, `Tangent` and
`Intersection`.

Two corrections to what this section used to claim. The refusal blocked **13**
Models, not 8. And the analytic round-join area of a 10×10 square grown by 2 is
`180 + 4π = 192.566371`; the earlier figure of 192.53 is what the OCCT backend
produces at `deg: 5`, while OpenSCAD's own default sampling (`$fa=12`, `$fs=2` →
n=7) gives the coarser **191.242570**. `$fn`/`$fa`/`$fs` change only the faceting
of a round join: measured areas run from 188.0 at `$fn=4` to 192.561325 at
`$fn=128`.

## Known issues found while wiring

- **A `hull()` of a sampled sphere is inscribed, and the clamshell renders at
  −0.46%.** `roof-wall-clamshell.scad` and `-v2` now render. The remaining gap is
  a fidelity characteristic of `Hull`: it samples its child at a hard-coded
  `deg 5` (`sample_points` → `mesh_shape(shape, 5.0)`), and the hull of the
  *sampled* sphere is inscribed — 435042.292 against 436803.743 converged
  (`$fn=1000`). Refining the *request's* `deg` does not move it (deg 15, 5 and 2
  all give 435042.292), because the sampling degree is not the request's.

  This was the thin-wall cut that `BRepAlgoAPI_Cut` used to return empty for: a
  **2 mm shell** — one hull strictly inside another by 1.95–2.0 mm over a ~400 mm
  model — crossed by a sphere. It is not scale (1/10 and 1/100 gave the same
  result) and not the grouping (both `(A − hullB) − sphere` and
  `(A − sphere) − hullB` were *worse*). **The failure was ours, not an OCCT
  version limitation.** `hull.rs` and `polyhedron.rs` built their shells as face
  soups — every face owned its own edges and vertices — so a boolean result could
  not be used as an operand again. Sharing vertices, keying the edge cache by the
  unordered vertex pair, and rotating each face's vertex list to start at a
  low-to-high edge removes the copy path: `Hull{Cube 4x4x4}` went from 12 faces /
  36 edges / 32 vertices / **36 open edges** to **12 / 18 / 8 / 0**, and the 4-gon
  prism `Polyhedron` from 6 / 24 / 24 / **24 open** to **6 / 12 / 8 / 0**.
  `occt-backend-plan.md` carries the mechanism and the full before/after table.
- **A negative `offset()` of a region with a hole poisons the next boolean.**
  `rc-battery-cover/rc_battery_cover.scad` fails to render: a negative offset
  leaves a bogus vertex tolerance (≈ 0.75 × the region's bounding-box diagonal) on
  the hole's seam vertex — 1e-7 for a positive offset, 106.066 on a 100×100 region.
  OCCT then treats anything within ~0.75 × the part size as coincident and the
  boolean collapses to a zero-volume compound. Removing the hole removes the
  failure, and it is distance-driven: a 20-side region fails at gap 42 and works at
  43 (2 × 21.2132 = 42.43). The fix belongs in `occt/offset.rs`; the FFI bridges no
  vertex-tolerance accessor, no `ShapeFix_*` and no `BRepBuilderAPI_Copy`, so
  `boolean()` can neither detect nor repair it. **This no longer reproduces**: on
  the current tree the Model imports and renders (44516 triangles, 5653.5985
  against OpenSCAD's 5655.0151, −0.0250%), and it uses none of the constructs the
  anchored built-ins and the partial ring touch, so the two are unrelated. The
  mechanism is left here because it was measured; the entry is stale and the fix
  may already have landed.
- **A fillet-blended cuboid fused with a revolved rounded cylinder.**
  `treadmill-clip/treadmill_ipad_clip_v2.scad` fails (and a smaller model can
  return a wrong volume without failing) when `cuboid(rounding=r)` on every edge
  is unioned with `cyl(rounding=r2)` whose end faces are coplanar with the
  cuboid's faces. The tree is correct; OCCT either refuses ("empty shape",
  "dropped an operand") or returns the two solids un-merged (14184 mm³ against
  OpenSCAD's 13472, which is the sum of the operands less a sliver). It is not a
  tolerance problem: both operands are valid and every vertex, edge and face
  tolerance is 1e-7. Insetting the cylinder 1 mm from both ends fixes it, and so
  does a cuboid rounding of 2.1 or 3 or a cylinder chamfer or rounding of 0.5, but
  1/1 and 1.9/2 fail while 2/1.9 and 2/2.1 pass, so it is erratic rather than an
  exact-coincidence case. The same union with a plain box, a plain cylinder, a
  revolved rectangle, or a cuboid blended on only some edges is correct. Growing
  the second operand by 1e-6 to 1e-3, tilting it, `SetFuzzyValue`, `SetGlue` and
  swapping the operands do not help, and only a growth of 1e-2 (0.1 mm) does. A
  retry cannot be validated either: in the wrong cases `Common` is wrong in step
  with `Fuse`, so inclusion-exclusion agrees with the wrong answer. OCCT 7.8.1,
  7.9.3 and 8.0.1 give the same volumes and the same refusals on the isolated
  case; on the full treadmill model 8.0.1 happens to realise it (60802 mm³
  against OpenSCAD's 60580), where 7.8.1 refuses.

- **A union that silently dropped an operand.** `magnifica/magnifica tray.scad`
  used to fail with `OCCT left a face untriangulated (face 51 of the shape)`.
  Face 51 is a planar 42-vertex single-wire face, and the earlier diagnosis — that
  its wire repeats 9 vertices as nine zero-length edges — was **wrong in detail**:
  there are no zero-length edges, and the wire's edges are simply stored out of
  traversal order. The real cause was upstream of the mesher: the union
  **silently dropped an operand** — 282.139 mm³ of the 56241.13, the speedbump —
  so the B-rep was left open. The face-soup fix in `hull.rs`/`polyhedron.rs`
  removed it (see `occt-backend-plan.md`), and a new guard now refuses any fused
  union whose result does not account for both operands, rather than mesh a solid
  with a hole in it. The Model renders at 56240.9578 against OpenSCAD's
  56236.5444 (+0.0078%).
- **An empty union of two valid solids, now fixed.** Both `iphone-wall-cradle`
  Models used to fail with `union of nodes 39 and 42 produced an empty shape with
  no faces`, although each operand rendered correctly on its own. That was the
  same face-soup operand problem: with the hull/polyhedron shells sharing edges
  and vertices, `iphone_wall_cradle.scad` and `.build/test_notch_clip.scad` both
  render, the latter at +0.0096% against OpenSCAD.
- **`revolve.rs` accepts `segments` and ignores it.** `bulkhead-connector.scad`
  renders at **+25.7%** against OpenSCAD (`-v2` at **+3.8%**): the collar's hex
  body is `cyl($fn=6)` lowered to `RotateExtrude`, and the backend builds a smooth
  analytic revolution. This is ADR §Facets's deferral, and it is now *warned by name*
  rather than silent. Isolated: `rotate_extrude($fn=6)` and `($fn=64)` both give
  118451.154 from our kernel, where OpenSCAD gives 98719.808 and 119180.283.
- **`offset_stroke`/`offset_sweep` is a remaining silent sibling of that
  deferral.** `crates/scad-import/src/bosl2/offset_sweep.rs:975` lowers to
  `Shape::Offset`, whose `segments` the backend also ignores, and nothing warns
  because no corpus Model sets `$fn` on it.
- **A statement-level `for` that produces no geometry is an error.** OpenSCAD
  treats an empty loop as empty geometry and continues; we refuse at `eval.rs:341`
  and abandon the rest of the enclosing block — and the rest of the file. Twelve
  Models have a statement-level `for` followed by more code, but none hits the
  guard today, so it is latent rather than load-bearing.
- **2D/3D mixing in a boolean.** OpenSCAD warns and drops the child whose
  dimensionality does not match the operation's. The *first child* sets the
  dimensionality, and an ignored child behaves as empty geometry — so
  `intersection(){ cube(10); square(5); }` renders nothing while
  `union(){ cube(10); square(5); }` renders the cube. We refuse instead. The one
  Model this blocked was fixed at the source (see below), so no importer change is
  needed.
- **OpenSCAD is non-deterministic when `minkowski()` is involved.** BOSL2's
  `rounding=`/`chamfer=` expand to `minkowski`, and OpenSCAD 2026.03.01 then
  produces different STLs across runs — `minkowski(){cube([48,18,0.75],
  center=true); sphere(0.5,$fn=5);}` gives 3 distinct STLs in 8 runs, and no backend
  or flag fixes it. Compare CSG trees, not STL fingerprints, for any Model using
  those arguments.

### Fixed while wiring

- **The conoid anchor used a bounding-box shortcut.** `conoid_anchor_position`
  returned the bounding-box corner whenever `anchor.x == 0 || anchor.y == 0`,
  which is wrong for a cone: `cyl(h=10, r1=5, r2=2, anchor=RIGHT+TOP)` was
  **3.0 mm** off, `anchor=RIGHT` 1.5 mm and `anchor=FRONT` about 1.5 mm. Equal-radii
  cases were unaffected, which is why the earlier 82-probe verification missed it.
  It now intersects the anchor direction with the cone's bottom and top ellipses
  and lerps by height, as BOSL2's `_find_anchor` does. `anchor=RIGHT` on the same
  cone is the case that proves it: BOSL2 puts the mid-height surface point (radius
  3.5) at the origin, and the bounding box put the widest point (the bottom radius,
  5) there instead.
- **A native built-in used as an `align()` child ignored `$attach_alignment`.**
  `align(TOP, FRONT) cube([30,1,1])` was **15 mm** off and `align(LEFT, BOT)`
  **30 mm**: the built-in never read the alignment `align()` publishes, so it was
  placed by its own default anchor rather than by the face or corner the call
  names. This is the change that moved `cat_shower_door_limiter.scad` above.
- **`children()` frame resolution.** `call_children` used to resolve against the
  innermost frame rather than the frame active when the child was captured, so
  `module a(){ b() children(0); }` recursed forever. `Frame` now records the
  capture-time parent and `call_children` walks that chain, matching OpenSCAD's
  lexical scoping. `children(-1)` and `children(undef)` also used to select child 0
  and *all* children respectively; both now select nothing, as OpenSCAD does.
- **Evaluator strictness.** An out-of-range or negative list index, and a vector
  component a short vector does not have (`[1,2].z`), now evaluate to `undef`
  instead of erroring, matching OpenSCAD. Note two *deliberate* divergences remain,
  because OpenSCAD returns `undef` and we prefer to catch typos: an unknown vector
  field (`p.w`) and a member of a scalar (`(5).x`) still error loudly.
- **A 2-vector `translate`.** OpenSCAD treats `translate([5,7])` as
  `translate([5,7,0])`; we rejected it. Several Models use it.
- **Inner forward references.** Definitions are now held per lexical scope rather
  than file-globally, so a module defined inside another module and called above
  its definition resolves (`magnifica tray+collector*.scad`), and `children()`
  restores the definition stack captured at its call site. A genuinely undefined
  module now reports that it is undefined rather than claiming the importer lacks
  an equivalent.
- **Vector and scalar arithmetic.** `+`/`-`/`*`/`/`/`%` and unary minus now follow
  OpenSCAD's `Value.cc`: `+`/`-` are elementwise between two lists only (a list and
  a scalar is `undef`), `*` is a dot or matrix product rather than elementwise, `/`
  is elementwise list÷scalar and scalar÷list but **not** list÷list, mismatched
  lengths truncate for `+`/`-`, and division by zero is IEEE. One deliberate
  divergence remains: `undef` in arithmetic stays a loud error, because
  `cube(undef)` is silently a unit cube here, so propagating it would turn a typo
  into wrong geometry.
- **`sign(0)` returned 1.** OpenSCAD's `sign(0)` is 0; Rust's `f64::signum()` is
  1.0 for `+0.0`. That displaced an offset point by 0.02 mm inside Round-Anything's
  `polyround.scad`, pushing a near-degenerate `acos` out of domain and surfacing
  three files away as a refused `cos()`. `sin`/`cos`/`tan` are now exact at exact
  multiples of 90°, as OpenSCAD's are.
- **The corpus itself is warning-free except two files.** Ten of the twelve Models
  that made OpenSCAD warn were fixed at the source, with their rendered output
  unchanged and the original line recorded in a comment beside it. Two cannot be
  fixed that way: one whose syntax error means it renders nothing today (so any fix
  changes the output from nothing to geometry), and one whose warnings mark
  geometry it is already silently dropping.
- **A Sharp negative offset of a region with a hole segfaulted.** OCCT crashes
  inside `BRepOffsetAPI_MakeOffset::Perform` — SIGSEGV, exit 139 — for a **sharp
  (mitered) inward** offset of a region with a hole. Positive+Sharp,
  negative+Round and negative+Sharp-without-a-hole all work, and at the previous
  `HEAD` the call bailed instead, so the hole support introduced it. It is now
  **refused by name** rather than taken to the process: a crash is the one outcome
  that is never acceptable, and no Model loses a capability it actually had. The
  round join is the join OCCT handles here, and a test pins that it still works.
- **A planar face that crosses itself no longer stops the mesher.**
  `treadmill-clip/treadmill_ipad_clip_new_v2.scad` imported but failed with `OCCT
  left a face untriangulated`. The cause was *not* the coincident points
  Round-Anything's zero-radius arc emits — a first diagnosis measured that as a
  near-miss. It was two 54-gon caps that are **planar but genuinely
  self-intersecting**, one proper edge crossing each, confirmed with exact rational
  arithmetic; OCCT meshes the slivers happily once they are split. `polyhedron.rs`
  now keeps a planar face whole only when it is also **simple**, and
  fan-triangulates it otherwise, so every face stays in the B-rep and every triangle
  in the mesh. Worth recording for the next such case: OCCT's refusal threshold for
  tiny edges is an **absolute** ~1e-5 mm — radius 1e-5 fails and 1.1e-5 passes, and
  scaling the model 100× behaves identically — so a scale-relative area threshold is
  not the right companion to the weld, and no faces are dropped for being small.
