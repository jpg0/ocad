# Writing OCAD Models

A Model is one OCaml expression that evaluates to a `shape`. The whole DSL is in
scope, with no `open`. Definitions are `let ... in`; the last expression is the
result. Units are millimetres and angles are degrees. OCaml floats need a
decimal point and their own operators: `2.`, `+.`, `*.`, `/.`.

```ocaml
let base = cube ~size:(v 40. 30. 10.) ~anchor:bottom () in
let post = cylinder ~radius:4. ~height:20. ~anchor:bottom () in
let hole = cylinder ~radius:2. ~height:40. () in
let body = union [ base; base |> attach ~at:top post ] in
difference (edge_blend ~treatments:[ fillet ~size:1.5 all_edges ] body) [ hole ]
```

`engine/lib/ocad.mli` is the full signature list. The Engine type-checks every
Model against it, so a wrong name or argument comes back as a real OCaml error.

## Shapes

- 3D: `cube ~size:(v x y z)`, `sphere ~radius`, `cylinder ~radius ~height`,
  `cone ~radius_bottom ~radius_top ~height`, `torus ~major_radius ~minor_radius`.
- 2D: `square ~size:(w, h)`, `circle ~radius`, `polygon [(x, y); ...]`, `text`.
- 2D to 3D: `linear_extrude ~height` (twist, scale and slices are optional),
  `rotate_extrude` (revolve a profile drawn in x/y around z), `text3d`.
- Along a path: `sweep ~profile ~spine`, `loft ~profile ~layers`.
- Boolean: `union [a; b]`, `intersection [a; b]`, `difference base [cut; cut]`;
  infix `a ++ b`, `a -- b`, `intersect a b`.
- Move: `translate ~by:(v x y z)`, `rotate ~angles:(v rx ry rz)`, `scale`,
  `mirror`.
- Soften: `edge_blend ~treatments:[ fillet ~size:r edges ]`, with `chamfer`
  likewise. Edge selectors are `all_edges`, `edges_at`, `edges_along`.
  `offset ~delta` grows or shrinks a 2D shape, `~join:Round` rounds the corners.

## Placing things

Every primitive is centred on its own bounding box. `~anchor` moves a named
point of the shape to the origin: `cylinder ~anchor:bottom` stands on z = 0. Anchors are
`top bottom left right front back center`, and `dir [ top; left ]` combines them.

`attach ~at:top child parent` puts `child` at the parent's anchor, with the
child's +Z pointing out of that face. It returns only the placed child, so
combine it yourself: `union [ base; base |> attach ~at:top post ]`.

Prefer an anchor over a translate by a number you worked out by hand. It stays
right when a dimension changes.

## What costs time

Measured on the OpenCascade backend, on one machine, so read the times as ratios.
Time anything else the same way before assuming it is slow or fast.

| Build | Time |
|---|---|
| `hull` of two spheres, 80 mm apart | 10.9 s |
| the same capsule as a cylinder plus a sphere at each end | 13 ms |
| `hull` of two circles, then `linear_extrude` | 21 ms |
| `hull` of two cylinders | 132 ms |

- **Avoid `hull` over spheres and tori.** The hull of doubly curved solids is
  the one slow case seen so far. Build a capsule from a cylinder and two spheres,
  or a rounded slot from a 2D `hull` of circles then `linear_extrude`. A 3D
  `hull` of two cylinders measured fast.
- **Do hulls in 2D when the shape is a prism.** A 2D `hull` is almost free.
- The `render` result reports `elapsed_ms`. If a Model takes more than a few
  seconds, time its parts: end the file with one sub-expression and render it.

## Working loop

1. Write or edit the file; the app re-renders on save.
2. `render` to confirm it evaluates, then `meshcheck` before trusting any
   volume or boolean comparison.
3. `section`, `xsection` and `view` for shape; `leaktest` for anything that
   holds liquid; `geomdiff` for what a change did to the solid.
4. A render is not a check: look at a section before calling a join or a wall
   done.

## When the language lacks something

If a model needs an OpenCascade operation the DSL cannot express, or you worked
around a gap at a real cost, call `request_feature`. It opens a pre-filled GitHub
issue for the user to review and submit. Say what is missing, the OCCT API that
would do it, and what the workaround cost. Leave out model source and paths.
Check `engine/lib/ocad.mli` first, so you do not ask for something that exists.

## OpenSCAD

A `.scad` file is imported through `scad-import`. The vcad backend cannot realise
`hull`, `offset`, extrusions, text or `polyhedron`, so use the OpenCascade
backend for those.
