# vcad capability matrix: OpenSCAD and BOSL2

What can and cannot be expressed in the pinned Kernel, and why. Two audiences:
the OpenSCAD importer (what to refuse, what to lower) and anyone weighing a vcad
fork for BOSL2-style modeling.

**This audits one backend, not the Kernel.** The marks below answer "can vcad
express this?", so an op marked ❌ or 🔶 is absent from vcad, not from the app:
many of them are implemented by the OCCT backend, which is the default when it is
compiled in (ADR §Kernel).

Provenance: audited against `third_party/vcad` at `eba7a2e` (2026-09-17),
`vcad_ir::CsgOp`, the `vcad-kernel` `Solid` constructors, and
`vcad-kernel-{primitives,geom,booleans,nurbs,sheet,sweep,sketch}`. Re-audit on
each pin bump.

## Status legend

| mark | meaning |
|---|---|
| ✅ **native** | vcad has an op, and our Geometry tree exposes it |
| 🔶 **vcad-yes, tree-no** | vcad has an op, but our `Op` subset doesn't expose it yet (front-end work) |
| 🟡 **lowerable** | expressible by lowering to existing vcad ops (curves become polylines/arcs — an approximation) |
| ❌ **not in vcad** | no representation at all; needs Kernel work (or upstream) |
| ➖ **n/a** | language / computation / display, not a geometry op |

## What the Kernel actually offers (the vocabulary behind the marks)

`vcad_ir::CsgOp`:

- Primitives: `Cube`, `Cylinder`, `Sphere`, `Cone`, `Torus`, `Wedge`, `Prism`, `Empty`.
- Booleans: `Union`, `Difference`, `Intersection`.
- Transforms: `Translate`, `Rotate`, `Scale`, `Mirror`.
- Sketch: `Sketch2D` (segments are `Line`/`Arc`, plus hole loops), `Extrude`
  (`twist_angle`, `scale_end`), `Revolve` (`angle_deg`), `Sweep`
  (`PathCurve = Line/Helix/Cylindrical` cam-track), `Loft` (ruled;
  `LoftMode::Smooth` unimplemented), `Text2D`.
- Patterns: `LinearPattern`, `CircularPattern`.
- Modifiers: `Shell`, `Fillet`, `Chamfer`, `EdgeBlend` (query-selected edges,
  chamfer↔fillet profile).
- Imports: `ImportedMesh`, `MeshImport` (STL), `StepImport`; plus sheet-metal,
  ECAD and embroidery ops (out of scope here).

Our `crates/kernel-host/src/geometry.rs` `Op` exposes only: `Cube`, `Cylinder`,
`Sphere`, `Cone`, `Torus`, `Union`, `Difference`, `Intersection`, `Translate`,
`Rotate`, `Scale`, `Mirror` — the five primitives, three booleans, four
transforms (ADR §Tree).

## OpenSCAD → vcad

| OpenSCAD construct | status | notes |
|---|---|---|
| `cube`, `sphere`, `cylinder` (incl. cones), `torus`-by-hand | ✅ native | importer maps them |
| `translate`, `rotate` (Euler + axis-angle), `scale`, `mirror` | ✅ native | importer converts Euler order |
| `union`, `difference`, `intersection`, `intersection_for` | ✅ native | |
| `for`, `if/else`, `let`, modules, functions, `children()`, list comprehensions | ➖ n/a | front-end language |
| `square`, `circle`, `polygon` | 🔶 tree-no | `Sketch2D` (`Line`/`Arc`) |
| `linear_extrude` (height, center, twist, scale, slices) | 🔶 tree-no | `Extrude` (`twist_angle`, `scale_end`) |
| `rotate_extrude` (angle) | 🔶 tree-no | `Revolve` (`angle_deg`) |
| `text` | 🔶 tree-no | `Text2D` |
| `import("x.stl"/"x.step")` | 🔶 tree-no | `MeshImport` / `ImportedMesh` / `StepImport`; excluded from the content-addressed tree (ADR §Tree) |
| `color` | 🔶 tree-no | vcad materials, document-level (outside geometry) |
| `$fn` / `$fa` / `$fs` | 🔶 tree-no | vcad `segments` per primitive; ADR §Facets defers exposing it |
| `hull` (2D and 3D) | ❌ | no hull op (only a 2D PCB `convex_hull` helper) |
| `minkowski` (2D and 3D) | ❌ | only test closed-forms and 2D PCB dilation |
| `offset` (2D `r`/`delta`/`chamfer`; 3D) | ❌ | CAM toolpath offsets and sheet `poly2d` only; no modeling op |
| `projection` (`cut=true`/`false`) | ❌ | sectioning exists in drafting/analysis, not as geometry |
| `surface` (heightmap) | ❌ | absent |
| `resize` | ❌ | no op; `scale` is not equivalent (needs child bounds) |
| `roof` | ❌ | absent |
| `polyhedron` | ❌ | no native op; only triangulate→mesh import |
| `multmatrix` with shear | ❌ | transforms are T/R/Scale/Mirror only |
| `import("x.dxf"/"x.svg"/"x.off"/"x.obj")` | ❌ | no geometry readers (DXF is export-only) |
| `*`, `!`, `#`, `%` modifiers, `echo`, `assert` | ➖ n/a | front-end |
| non-manifold / self-intersecting / open inputs | ❌ | vcad refuses or degrades (triangle-soup fallback) |

## BOSL2 → vcad

BOSL2 is a library over core OpenSCAD, so a module's status is the status of the
operations it leans on.

| BOSL2 module | status | what blocks it |
|---|---|---|
| `vnf.scad` (VNF mesh algebra: construct, union/difference/intersection, join, skin, loft, sweep, revolve, extrude, bend, vertex_array, offset, hull, merge_points, triangulate, slice, bounds/volume/centroid) | ❌ | no polyhedron/VNF modeling op; only mesh import + internal fallback booleans |
| `beziers.scad`, `nurbs.scad` (bezier/bspline curves, patches, cubic, tangents) | ❌ | sketches are `Line`/`Arc`; no spline construction op (`vcad-kernel-nurbs` is STEP-only) |
| `isosurface.scad` (isosurface, metaballs, contour) | ❌ | no implicit-surface op |
| `rounding.scad` (edge rounding, `offset_sweep`, rounding masks, cylindrical_extrude) | ❌ / 🟡 | offset-based rounding has no op; constant-radius edges partially via `Fillet`/`Chamfer`/`EdgeBlend` |
| `masks.scad` (edge/face masks feeding rounding and chamfer) | ❌ / 🟡 | no offset; edge *selectors* exist in `EdgeBlend` |
| `regions.scad` (`region`, `boolean_region`, region union/intersection/difference/offset/loft) | ❌ | no document-level 2D boolean/offset |
| `paths.scad` (`path_sweep`, `path_sweep2d`, `subdivide_path`, `path_cut`, path math) | ❌ / ➖ | arbitrary-path sweep has no op; pure path math is front-end |
| `skin.scad` (`skin`, `sweep`, `sweep_along_path`, `subdivide_path`+sweep) | 🔶 / ❌ | `Loft` connects sketches (ruled); arbitrary path sweeps are ❌ |
| `shapes2d.scad` (`rect`, `round`, `supershape`, `egg`, `glued_circles`, arcs) | 🟡 | lower to `Sketch2D` lines/arcs; spline/offset-based shapes ❌ |
| `shapes3d.scad` (`cuboid`, `cyl`, `prismoid`, `rounded_prism`, `spheroid`, `teardrop`, `tube`, …) | 🟡 / 🔶 | many from primitives + `Fillet`/`Chamfer`; rounding/offset and VNF variants ❌ |
| `polyhedra.scad` (regular solids, `spheroid`, `ellipsoid`, `octahedron`, `prismoid`) | ❌ / 🟡 | VNF-based ❌; simple ones lowerable |
| `transforms.scad`, `affine.scad` (`rot`, `move`, `xrot/yrot/zrot`, `rot(from,to)`, `frame_map`, `skew`, shear) | 🔶 / ❌ | T/R/Scale/Mirror ✅; **shear/skew ❌** |
| `attachments.scad` (`attach`, `position`, `orient`, `align`, `anchor`/`spin`/`orient`, `TOP/BOTTOM/LEFT/CENTER`) | 🔶 / ➖ | pure transforms; already modeled by our DSL (*Anchor*/*Attach*, ADR §Placement) |
| `gears.scad` (spur, bevel, worm, herringbone, racks) | ❌ | built on VNF + sweeps + offset + skew |
| `threading.scad` (threaded_rod, threaded_nut, thread_helix) | ❌ / 🟡 | `Helix` sweep exists, but thread profiles and rounding need offset/VNF |
| `screws.scad`, `metric_screws.scad`, `screw_drive.scad` | ❌ / 🟡 | built on threading |
| `turtle3d.scad` | 🟡 / ❌ | paths are lowerable; 3D-path sweeps are ❌ |
| `color.scad` | 🔶 | vcad materials |
| `drawing.scad`, debug helpers | ➖ | display |
| `coords`, `vectors`, `linalg`, `math`, `trigonometry`, `lists`, `strings`, `structs`, `comparisons`, `utility`, `fnliterals`, `builtins`, `version`, `constants`, `geometry` | ➖ | computation; belongs in the DSL/importer |
| prebuilt part libraries (`cubetruss`, `walls`, `joiners`, `hinges`, `hooks`, `distributors`, `bottlecaps`, `modular_hose`, `nema_steppers`, `ball_bearings`, `linear_bearings`, `sliders`, `tripod_mounts`, `wiring`, `partitions`, `miscellaneous`) | ❌ / 🟡 | inherit the gaps of the core modules they build on |

## Kernel work vs front-end lowering

**Needs vcad (or upstream) — a fork's real cost:**

1. **Polyhedron / VNF mesh algebra** — the single biggest blocker for BOSL2.
2. **`hull`, `minkowski`, `offset` (2D and 3D)** — including offset-based rounding.
3. **Arbitrary-path sweeps** — beyond `Line`/`Helix`/`Cylindrical`.
4. **Splines / Béziers / surface patches** — sketch and sweep curve types beyond
   `Line`/`Arc`.
5. **Implicit surfaces** (`isosurface`/`metaballs`/`contour`).
6. **Geometric texturing.**
7. **Shear / skew affine** transforms.
8. **2D region algebra** as a modeling op.
9. **Boolean robustness / watertightness / performance** — see
   `boolean-fidelity-matrix.md` and issues #880, #895, #879.

**Front-end work only (extend our Geometry tree + importer, no vcad change):**

- 2D primitives + `linear_extrude`/`rotate_extrude` → `Sketch2D` + `Extrude`/`Revolve`.
- `text` → `Text2D`.
- `import` STL/STEP → `MeshImport`/`StepImport`.
- `color` → materials.
- `$fn`/`$fa`/`$fs` → `segments`.
- Anchors/attachments (already a DSL concept).

## Reading the two lists together

OpenSCAD's genuinely-impossible set is narrow and procedural: `hull`,
`minkowski`, `offset`, `projection`, `surface`, `resize`, `roof`, native
`polyhedron`, and shear. BOSL2 turns those same primitives into a large surface
area — VNF, sweeps, splines, gears, threads — so BOSL2 parity is materially more
Kernel work than OpenSCAD parity. Nothing here argues for a fork over upstream
contributions; see the feasibility discussion in
`openscad-import-e2e-testing.md`.
