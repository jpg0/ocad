# The Modelling DSL covers every Geometry-tree op

ADR-0007 gave the DSL the Geometry tree's first vocabulary — five 3D
primitives, three booleans, four transforms and `attach` — and the OpenSCAD
front-end (ADR-0013) then grew the tree past it: 2D shapes, extrusion, `hull`,
`offset`, `projection`, `resize`, a general affine transform, `polyhedron`,
`sweep`, `loft` and `edge_blend`. A Model could not say any of them, so
`scad-import --to ml` printed a `failwith` for every such subtree and "Convert
to OpenVCAD" only worked on the simplest scripts.

The DSL now has a constructor for every op the tree has: `square`, `circle`,
`polygon`, `linear_extrude`, `rotate_extrude`, `hull`, `offset`, `projection`,
`resize`, `multmatrix`, `polyhedron`, `sweep`, `loft` and `edge_blend`. Three
choices follow the earlier ADRs rather than the importer's frame:

- **Primitives stay centred** (ADR-0006): `square` is centred in XY, `circle` is
  centred already, and the importer pays the centring back with an explicit
  `~anchor`. Operations on a profile — the extrusions, `hull`, `offset` and the
  rest — preserve the profile's frame, as the tree does; `linear_extrude` runs
  from `z = 0` unless `~center:true`.
- **Bounds stay analytic** (ADR-0008): every constructor computes the bounds an
  anchor needs. They are exact for the 2D shapes, `linear_extrude` without
  twist, `resize`, `multmatrix` and `polyhedron`, and a conservative superset for
  `hull`, `offset`, `rotate_extrude`, `sweep` and `loft`, whose true extents only
  the Kernel knows.
- **`$fn` is still deferred** (ADR-0009): `~segments` exists where the tree
  honours it (`circle`, `offset`, `rotate_extrude`) and nowhere on 3D curved
  primitives.

Edge selection for `edge_blend` is BOSL2's: `edges_at` takes a direction
(`top`, `dir [top; left]`), `edges_along` an axis, `all_edges`, and
`edges_of_list` the raw `(axis, index)` pairs the tree stores; `fillet` and
`chamfer` pair a size with a set.

## Consequences

- `scad-import --to ml` no longer refuses by name; it prints every shape it can
  import. Across the author's OpenSCAD corpus, each model that realises directly
  realises to the same triangle count and bounds when converted to a Model and
  evaluated by the Engine.
- A Model that needs an op the active Kernel backend lacks (extrusion, `hull`,
  `offset`, … need the OCCT backend, ADR-0015) fails at the Kernel with that
  backend's message, as an imported script does.
