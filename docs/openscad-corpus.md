# OpenSCAD corpus: `~/Documents/OpenSCAD/projects`

Status: analysis of 90 `.scad` files (65 excluding `backups/` and `_unsaved-backups/`).

What these Models use that the importer does not cover, and what is worth
implementing in the Kernel. `crates/scad-import` refuses every construct below by
name (ADR-0013); the question is which refusals to turn into features.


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
| 9 | `tap-button/tap_button.v1.scad` | 23 | — | — | isosurface.scad, std.scad |
| 10 | `treadmill-clip/treadmill clip 1.1.scad` | 27 | cube, cylinder | — |  |
| 11 | `treadmill-clip/treadmill clip 1.2.scad` | 27 | cube, cylinder | — |  |
| 12 | `treadmill-clip/treadmill clip 1.scad` | 27 | cube, cylinder | — |  |
| 13 | `experiments/Untitled.scad` | 31 | cylinder | — | std.scad |
| 14 | `shower-door-limiter/shower_door_limiter.scad` | 31 | cylinder | — | std.scad |
| 15 | `shower-door-limiter/cat_shower_door_limiter.scad` | 42 | cylinder | — | std.scad |
| 16 | `dryer-waste-adapter/dryer-waste-adapter.scad` | 46 | — | — | std.scad |
| 17 | `gopro-mount/GoPro_Mount.scad` | 49 | cube, cylinder | — |  |
| 18 | `treadmill-clip/treadmill_ipad_part.scad` | 66 | cube, cylinder | — |  |
| 19 | `campbed-foot/campbed_foot.scad` | 68 | — | — | polyround.scad, rounding.scad, std.scad |
| 20 | `treadmill-clip/treadmill_ipad_v2.scad` | 73 | cube, cylinder | — |  |
| 21 | `treadmill-clip/treadmill_ipad_clip_new_v2.scad` | 78 | — | — | polyround.scad |
| 22 | `gopro-mount/GoPro_Mount(1).scad` | 81 | cube, cylinder | — |  |
| 23 | `zipper-pull-loop/zipper_pull_loop.v1.scad` | 33 | circle | circle | skin.scad, std.scad |
| 24 | `powder-doser/powder_doser.scad` | 34 | cube, linear_extrude | linear_extrude | rounding.scad, std.scad |
| 25 | `zipper-pull-loop/zipper_pull_loop.v2.scad` | 37 | circle | circle | skin.scad, std.scad |
| 26 | `treadmill-clip/treadmill_ipad_clip_v2.scad` | 131 | cube, surface | surface | std.scad |
| 27 | `treadmill-clip/treadmill_ipad_clip_new_v1.scad` | 164 | cube, cylinder, square | square | polyround.scad |
| 28 | `experiments/compare.scad` | 16 | import, projection | import, projection |  |
| 29 | `packer/packer2.scad` | 18 | linear_extrude, polygon | linear_extrude, polygon | rounding.scad, std.scad |
| 30 | `shower-door-limiter/sliding_door_finger_pull.scad` | 35 | polygon, rotate_extrude | polygon, rotate_extrude | rounding.scad, std.scad |
| 31 | `flipflop/flipflop with cutout.scad` | 36 | hull, import | hull, import | isosurface.scad, rounding.scad, std.scad |
| 32 | `trucky/trucky1.scad` | 41 | linear_extrude, square | linear_extrude, square | fillets2d.scad, fillets3d.scad |
| 33 | `iphone-wall-cradle/.build/test_notch_clip.scad` | 70 | cube, hull, linear_extrude | hull, linear_extrude | iphone_wall_cradle.scad |
| 34 | `shower-door-limiter/shower_rail_support.v1.scad` | 74 | linear_extrude, polygon | linear_extrude, polygon | isosurface.scad, std.scad |
| 35 | `secateurs-clip/secateurs clip.scad` | 102 | circle, square | circle, square | polyround.scad |
| 36 | `smash-container-clip/smash_container_clip.scad` | 107 | linear_extrude, text | linear_extrude, text | rounding.scad, std.scad |
| 37 | `tap-button/tap_button.v2.scad` | 203 | cylinder, hull, sphere, surface | hull, surface | isosurface.scad, std.scad |
| 38 | `bottle-base/bottle_base.scad` | 9 | import, linear_extrude, text | import, linear_extrude, text | bend.scad |
| 39 | `totoro-plug/xmas totoro.scad` | 14 | circle, import, rotate_extrude | circle, import, rotate_extrude |  |
| 40 | `egg-sucker/egg sucker.scad` | 31 | cylinder, linear_extrude, minkowski, projection, sphere | linear_extrude, minkowski, projection |  |
| 41 | `blinds/blind_adapter_v1.scad` | 38 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 42 | `blinds/blind_adapter_v2.scad` | 39 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 43 | `bookmarks/bookmark holder v2.scad` | 49 | cube, import, linear_extrude, polygon | import, linear_extrude, polygon | std.scad |
| 44 | `hairbrush-shelf/hairbrush_shelf.scad` | 66 | cube, linear_extrude, polygon, square | linear_extrude, polygon, square |  |
| 45 | `blinds/blind_adapter_v3.scad` | 72 | circle, linear_extrude, square | circle, linear_extrude, square |  |
| 46 | `roof-wall-clamshell/roof-wall-clamshell-v2.scad` | 84 | hull, linear_extrude, polygon, sphere | hull, linear_extrude, polygon | std.scad |
| 47 | `magnifica/magnifica tray.scad` | 85 | circle, linear_extrude, square | circle, linear_extrude, square | polyround.scad |
| 48 | `roof-wall-clamshell/roof-wall-clamshell.scad` | 93 | hull, linear_extrude, polygon, sphere | hull, linear_extrude, polygon | std.scad |
| 49 | `rc-battery-cover/rc_battery_cover.scad` | 96 | circle, polygon, square | circle, polygon, square | polyround.scad |
| 50 | `frank-green-strap/frank green strap.scad` | 126 | import, resize, torus | import, resize, torus | polyround.scad, rounding.scad, std.scad |
| 51 | `bulkhead-connector/bulkhead-connector-v2.scad` | 238 | circle, cube, rotate_extrude, square | circle, rotate_extrude, square | std.scad, threading.scad |
| 52 | `bulkhead-connector/bulkhead-connector.scad` | 245 | circle, cube, rotate_extrude, square | circle, rotate_extrude, square | std.scad, threading.scad |
| 53 | `blinds/blind_end_cap_remix.scad` | 80 | cylinder, import, linear_extrude, offset, polygon | import, linear_extrude, offset, polygon | nurbs.scad, rounding.scad, std.scad |
| 54 | `magnifica/magnifica_drip_tray_bosl2.scad` | 143 | circle, linear_extrude, offset, polygon | circle, linear_extrude, offset, polygon | std.scad |
| 55 | `magnifica/magnifica drip tray.scad` | 196 | circle, cube, cylinder, linear_extrude, offset, polygon | circle, linear_extrude, offset, polygon |  |
| 56 | `magnifica/magnifica drip tray v2.scad` | 259 | hull, linear_extrude, offset, polygon | hull, linear_extrude, offset, polygon | std.scad |
| 57 | `magnifica/magnifica drip tray v3.scad` | 303 | hull, linear_extrude, offset, polygon | hull, linear_extrude, offset, polygon | std.scad |
| 58 | `experiments/fillets2d.scad` | 54 | circle, linear_extrude, offset, square, text | circle, linear_extrude, offset, square, text |  |
| 59 | `magnifica/magnifica tray+collector v2.scad` | 213 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 60 | `magnifica/magnifica tray+collector v3.scad` | 291 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 61 | `magnifica/magnifica tray+collector.scad` | 303 | circle, cylinder, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | polyround.scad, std.scad |
| 62 | `magnifica/magnifica tray+collector v4.scad` | 389 | circle, cube, linear_extrude, offset, polygon, square | circle, linear_extrude, offset, polygon, square | std.scad |
| 63 | `iphone-wall-cradle/iphone_wall_cradle.scad` | 609 | circle, cylinder, hull, linear_extrude, offset, sphere, square | circle, hull, linear_extrude, offset, square | std.scad |
| 64 | `experiments/fillets3d.scad` | 162 | circle, linear_extrude, offset, projection, square, text | circle, linear_extrude, offset, projection, square, text | fillets2d.scad |
| 65 | `gopro-mount/gopro_mounts_mooncactus.scad` | 702 | circle, cube, cylinder, fill, hull, linear_extrude, polygon, rotate_extrude, square | circle, fill, hull, linear_extrude, polygon, rotate_extrude, square | gopro_mounts_mooncactus.scad |

## Missing features by frequency


| feature | models | OCCT backend | verdict |
|---|---|---|---|
| `linear_extrude` | 29 | `BRepPrimAPI_MakePrism` on a planar face | feasible |
| `circle` | 21 | planar face from a sampled polygon | feasible |
| `square` | 19 | planar face from four points | feasible |
| `polygon` | 18 | planar face from points/arcs | feasible |
| `offset` | 12 | `BRepOffsetAPI_MakeOffset` on a planar wire | feasible |
| `hull` | 9 | 2D convex hull is easy; 3D hull is a real algorithm | 2D feasible, 3D harder |
| `import` | 7 | STL/STEP readers exist in OCCT, but ADR-0005 excludes them | feasible, needs an ADR decision |
| `rotate_extrude` | 5 | `BRepPrimAPI_MakeRevol` on a planar face | feasible |
| `text` | 4 | `Font_BRepFont` is not bridged; needs new FFI + FreeType | not yet |
| `projection` | 3 | `cut=true` is `BRepAlgoAPI_Section`; `cut=false` needs HLR | cut=true feasible |
| `surface` | 2 | heightmap needs a fitting surface builder, not bridged | not yet |
| `minkowski` | 1 | no OCCT equivalent; a Minkowski sum is not an offset | no |
| `resize` | 1 | bounding box + `gp_GTrsf`, both already available | feasible |
| `torus` | 1 | not an OpenSCAD builtin; a user module name | n/a |
| `fill` | 1 | a BOSL2 function, not an OpenSCAD builtin | n/a |

## Library blockers


| library | models | note |
|---|---|---|
| `std.scad` | 37 | BOSL2 — thousands of lines; needs the Kernel and tree to grow hugely, and `attachments.scad` semantics the DSL already models differently |
| `polyround.scad` | 8 | Round-Anything — built on `polygon` + `offset`, so 2D support unlocks part of it |
| `rounding.scad` | 8 | BOSL2 rounding |
| `isosurface.scad` | 4 | BOSL2 isosurface — needs implicit surfaces |
| `magnifica drip tray v2.scad` | 2 |  |
| `skin.scad` | 2 | BOSL2 skin — needs loft |
| `fillets2d.scad` | 2 |  |
| `threading.scad` | 2 | BOSL2 threading |
| `fillets3d.scad` | 1 |  |
| `iphone_wall_cradle.scad` | 1 |  |
| `bend.scad` | 1 |  |
| `nurbs.scad` | 1 | BOSL2 NURBS — needs spline construction |
| `gopro_mounts_mooncactus.scad` | 1 |  |

## Implementation plan

Each feature is one OpenCascade backend module under
`crates/kernel-host/src/backends/occt/`, with its own integration test, so the
work is file-disjoint and runs concurrently. The 2D representation
(`Square`, `Circle`, `Polygon`) and `LinearExtrude` are landed first, because
every other 2D feature consumes or produces a planar face.

| feature | where | status |
|---|---|---|
| `square` / `circle` / `polygon` | `occt/sketch.rs` | done |
| `linear_extrude` | `occt/extrude.rs` | done |
| `rotate_extrude` | `occt/revolve.rs` | done |
| `offset` (2D, sharp join) | `occt/offset.rs` | done |
| `hull` (2D and 3D) | `occt/hull.rs` | done |
| `resize` | `occt/resize.rs` | done |
| `projection(cut=true)` | `occt/projection.rs` | done |
| importer: `square`/`circle`/`polygon`/`linear_extrude` | `crates/scad-import` | done |
| importer: `hull`/`offset`/`rotate_extrude`/`projection`/`resize` | `crates/scad-import` | done |
| BOSL2 | `crates/scad-import/src/bosl2/` | see `bosl2-equivalents.md` |

Out of reach with the current FFI bindings, and left as loud refusals: `text`
(no `Font_BRepFont` bridge), `surface` (no surface-fitting builder),
`minkowski` (no OCCT equivalent, and not an offset), `projection(cut=false)`
(silhouette needs hidden-line removal), and every Model that pulls in BOSL2 or
Round-Anything.

### `offset` join semantics (follow-up)

`Op::Offset` currently carries only `delta`, which is OpenSCAD's **sharp
(mitered)** offset. But the corpus mostly writes the positional form
`offset(1)` / `offset(-1)` / `offset(THICKNESS)`, which OpenSCAD reads as
`offset(r = …)` — the **round** form. Counts across the corpus:

| form | calls | join |
|---|---|---|
| `offset(1)`, `offset(-1)`, `offset(THICKNESS)`, `offset($THICKNESS)` … | ~45 | `r` → round |
| `offset(delta = …)` | 11 | `delta` → sharp (mitered) |
| `offset(chamfer = …)` | 0 | chamfer |

So the tree needs a join kind (`Round` / `Sharp` / `Chamfer`) on `Op::Offset`,
and the backend must pick `GeomAbs_Arc` for round and `GeomAbs_Intersection` for
sharp. The backend module already takes a join internally; only the `Op` field
and the importer mapping are missing. The current tests pin the sharp case
(area 196 on a 10×10 square grown by 2); the round case is
196 − (4 − π)·2² = 192.53.

## Known issues found while wiring

- **Boolean robustness on near-coincident surfaces.** `roof-wall-clamshell.scad`
  imports but does not render: the cut of two nearly-coincident hulls either
  returns an empty shape or runs for minutes. OpenSCAD renders it. This is the
  OCCT boolean-robustness gap the capability matrix anticipated, and it needs a
  tolerance strategy plus a `BRepCheck_Analyzer` pass so an empty result is
  reported rather than passed off as `fidelity: analytic`.
- **`children()` frame resolution.** Passing `children(0)` as a child to a module
  whose body calls `children()` recurses forever, because `call_children` resolves
  against the innermost frame rather than the frame active when the child was
  captured. `experiments/fillets3d.scad` reaches it.
- **Inner forward references.** Only file-level definitions are pre-registered, so
  a module defined inside another module and called above its definition still
  fails (`magnifica tray+collector*.scad`).
