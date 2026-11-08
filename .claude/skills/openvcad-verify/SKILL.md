---
name: openvcad-verify
description: "How to verify an OpenVCAD model actually works before calling it done: manifold checks, cross-sections and wall thicknesses, water-retention tests, and geometric diffs between versions. Load whenever changing, reviewing, or signing off a .ml/.ocad model (or a .scad still going through scad-import) - especially anything that has to hold or channel liquid, meet another surface, or print without support. Renders alone are not verification."
---

# Verifying an OpenVCAD model

## The rule

**A render is not a check.** An exterior view of an opaque solid cannot show
whether two surfaces meet, how thick a wall is, or where water goes. Every
model that renders correctly can still have a gutter that does not join the
surface feeding it, a wall thinner than the nozzle, or a join that exists only
as a zero-thickness touch. Render for communication; section for verification.

The checks are the `openvcad` MCP tools, not scripts: `render`, `meshcheck`,
`section`, `xsection`, `leaktest`, `geomdiff`, `verify`, `silhouette`. They run
in-process against the Kernel's realised mesh, so there is no `uv run`, no STL
round trip, and no OpenSCAD. Build the server with
`cargo build -p openvcad-mcp`; it includes `occt-builtin` by default, as in the
Shell (ADR-0018). The repo's `.mcp.json` registers it.

Every tool that takes a model accepts the same three forms:

- `model`: a path to a `.ml`, `.ocad` or `.scad` file
- `source` plus `language: "openvcad" | "openscad"`: inline source
- plus optional `defines`, `deg` (default 15) and `backend` (`vcad` | `occt`)

`defines` are JSON values injected as OCaml `let` bindings for OpenVCAD, or as
OpenSCAD variables for `.scad`. OCaml names must start lowercase; `$PART` is
only valid for OpenSCAD. Keep the `deg` and `backend` you used in the report:
changing either changes the tessellation, and `deg` is a real dimension for
round features, not a cosmetic setting.

Start with `render` when the model has not been touched in this session. It
reports `fidelity`, `degradations` and `why_not_brep`; if the Kernel fell back
to a mesh boolean, say so — every volume below is then approximate.

## Silhouettes

`silhouette` projects the mesh along an orthographic direction and returns one
unlabelled PNG per view, one pixel per grid cell. The caller supplies the cell
size, in millimetres:

```
silhouette(model: "models/basin.ml", pitch: 0.25, out_dir: "build/silhouettes")
silhouette(model: "models/basin.ml", pitch: 1, views: [{eye: [1, 1, 0], name: "isometric"}])
```

`pitch` is required and may be below 1 mm for small parts; the grid is capped at
16 million cells, so a large part needs a larger pitch. `views` defaults to the
named `top`, `front` and `end` views; pass objects with `eye` (direction from
the model toward the camera), optional `up` (default +Z, or +Y when `eye` is
vertical) and optional `name` for any other direction. A cell is filled when the
projection covers its centre, so the image is an occupancy map, not a drawing:
no ticks, scale bar or title, and the only scale is the grid itself. It is the
projected shadow, not a hidden-line view: a through-hole shows where the
projection passes through the part, an enclosed cavity does not, and an edge-on
face adds nothing. `area_mm2` is the filled cell count times the cell area, so
it is quantised to the grid. `out_dir` writes `<stem>_<view>.png`; use `section`
or `xsection` when you need the actual contour.

## Before anything: check you are checking the right model

A repo of models has several files whose names all sound like the thing the
user just said. If which model is meant is not certain from the conversation,
ask — do not infer it from whichever file was touched last. Every check below
passes cleanly on a model that has nothing wrong with it, and a clean result on
the wrong file reads exactly like a clean result on the right one. Name the
file you checked in your report so the mistake surfaces immediately.

## The checks, in the order worth running them

### 1. Is it a solid at all?

```
meshcheck(model: "models/basin.ml", defines: {part: "body"})
```

Open edges are holes in the surface. Non-manifold edges are parts meeting at
zero thickness — a ledge that tapers to nothing exactly where it reaches a
wall, a gusset landing tangentially on a panel. Both render perfectly and both
are a coin flip in the slicer. The samples give coordinates: go and look at
that spot in a section. `bodies > 1` means the model is several loose solids;
`euler_characteristic` of 2 is a simple solid, 0 is a through-hole (a torus),
and anything negative is worth understanding.

Run this before any boolean-based comparison: `geomdiff` refuses a
non-watertight input on purpose, because a boolean over a self-touching solid
invents volume. `euler_characteristic` is a topology check, not a shape check;
use it to confirm that a hole you meant to add is actually a hole.

### 2. What does the inside look like?

```
section(model: "models/basin.ml", z: [1, 2.5, 4, 8, 12], x: [50], y: [120],
        svg_dir: "sections/")
```

Sweep heights through every feature you care about, and take at least one
vertical section through the middle. Each plane returns the loop count, the
material area (holes subtract), the perimeter, and the thinnest wall in that
plane with the point where it occurs. Use `planes: [{axis: "z", at: 9.9},
{normal: [1, 1, 0], at: 0}]` for non-axis cuts; `include_loops: true` when you
want the points; `svg_dir` writes one picture per plane on a millimetre grid.

Read it like this:
- **`thinnest.mm` under ~0.8** — one extrusion at best; under 0.4 the slicer
  drops it and leaves a slot where the model shows solid material
- **`loops` changing between adjacent heights** — a feature starts, stops, or
  has come adrift; go and see which
- **`open_chains > 0`** — the cut did not close, which almost always means the
  surface is not watertight or its winding is inconsistent; go back to
  `meshcheck` before trusting the area
- **material where you expect a join, or air where you expect material** — the
  actual answer to "do these two surfaces meet"

Sample either side of every transition (`z: [9.9, 10.1]`), not just at round
numbers: a defect exactly at a feature boundary hides between coarse slices.

### 3. Does it hold what it is supposed to hold?

```
leaktest(model: "models/basin.ml", seed: [50, 120, 2.6], pitch: 0.5)
```

For anything channelling liquid. The seed is a point in the air just above the
floor of the basin in question; run it once per basin, since a tray with a
partition has several and they fail at different heights. `spill.level` is the
water level at which that basin joins the outside world, and `spill.at` is the
cell it escapes through. A retention height barely above the floor means a
puddle, not a reservoir — which may be by design, so compare against the
previous version rather than assuming it is your bug.

Without a seed it lists enclosed voids with volume, bounds and centroid. A
hollow solid legitimately has one, so **a void is a finding, not a defect**.

Always report the `pitch`. The grid is the answer's resolution: a gap narrower
than one voxel reads as closed. If the grid cap trips, raise `pitch` (or
`max_cells`) and say you did — do not report the failure as a passing check.

### 4. Did this change do only what it was meant to?

```
geomdiff(a: "models/basin.before.ml", b: "models/basin.ml",
         ignore_z: [8.5, 13.5])
```

Subtracts the two versions each way and lists the lumps left, with volume,
bounds and centroid. `lost` is material in `a` that is gone from `b`; `gained`
is material the change added. A refactor claimed to be geometry-neutral must
come back empty. Otherwise every lump is either a change you intended or one
you did not, and the bounding box tells you which. Mask a band you changed on
purpose with `ignore_z` so it does not drown the rest.

Check `trustworthy` before reporting an empty diff. It is false when an input
is not watertight or the Kernel declined the boolean (see `note`); that means
**unknown, not empty**. Fix the solid, or pass `force: true` deliberately and
say why.

This is also the honest way to answer "did my change break that": compare
against the pre-change file rather than reasoning about the code.

## One call instead of four

```
verify(model: "models/basin.ml", baseline: "models/basin.before.ml", pitch: 0.5)
```

Renders once, then runs `meshcheck`, sections at 25/50/75% of height (or the
planes you give), `leaktest`, and `geomdiff` against `baseline`. It returns
`ok`, `defects` and `findings`. `ok: false` means something structural: open or
non-manifold edges, inconsistent winding, loose bodies, or lumps against the
baseline. Thin walls, enclosed voids and a basin that spills are reported as
findings, not defects — they may be the design. Use `checks: ["meshcheck",
"geomdiff"]` to narrow the sweep, then dig with the individual tools.

## Slicing

Still the last word on printability, and still outside the MCP surface. Export
with `render(model: "…", out: "/tmp/model.stl")`, then run OrcaSlicer headless:

```
/Applications/OrcaSlicer.app/Contents/MacOS/OrcaSlicer \
  --load-settings "MACHINE.json;PROCESS.json" --load-filaments "FILAMENT.json" \
  --arrange 1 --slice 0 --outputdir OUT MODEL.stl
```

Profiles live under `~/Library/Application Support/OrcaSlicer/system/BBL/`;
machine, process, and filament must be mutually compatible or it exits with
"process not compatible with printer". Use it for support area, unsupported
islands, and thin-wall dropouts. It is slower to set up than the checks above,
so reach for it once those pass.

## Reporting

Say which model, backend and `deg` you checked, which checks were run, and what
they returned — including the ones that found nothing. Quote the numbers that
were close to a limit (`thinnest.mm`, `spill.level`, lump volumes) rather than
calling them pass or fail. When a check contradicts an assumption in the code
comments, fix the comment as well as the model. If a defect turns out to
predate the change under review, say so explicitly rather than quietly fixing
it — and show the comparison that establishes it.
