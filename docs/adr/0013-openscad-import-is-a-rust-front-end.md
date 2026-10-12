# OpenSCAD import is a Rust front-end that targets the Geometry tree

`CONTEXT.md` always described OpenSCAD import as a front-end that converts
`.scad` source into a Geometry tree (or a Modelling DSL Model), and ADR-0003
kept every front-end pointed at the one Geometry tree so that adding it would
change neither the Kernel nor the Shell protocol. This is that front-end: a new
Rust crate, `scad-import`, and a File ▸ Import OpenSCAD… command in the Shell.

It lives in Rust, beside the Geometry tree, for the same reason the Kernel does
(ADR-0001/0005): the tree's canonical type is `kernel_host::geometry`, already a
serde struct with a mechanical mapping to `vcad_ir::CsgOp`, and a converter that
produced its own copy of that vocabulary would be exactly the drift ADR-0005
avoids. The importer is text-to-text — `.scad` in, a Geometry-tree request, a
Modelling DSL Model, or (through the Kernel) an STL out — which is the same shape
as the Engine's one-shot `engine` binary, so it composes with the existing
pieces and stands alone as a CLI. Doing it in OCaml, inside the Engine, would
have put a second language's evaluator in the process whose whole job is
evaluating Models (ADR-0003/0007).

The importer **preserves OpenSCAD's raw primitive frames** — `cube` corner at
the origin, `cylinder` riding +Z from `z = 0`, `sphere` centred — because those
are exactly vcad's raw frames (ADR-0006). It does *not* centre primitives the way
the DSL does; the Geometry tree is the raw kernel contract, and moving geometry
during an import would be a silent bug of the kind ADR-0006 exists to prevent.
When asked for a Modelling DSL Model instead, it pays the centring back: each
primitive is emitted with an explicit `~anchor`, so the Model a user gets is the
same solid, expressed in the DSL's centred vocabulary. `$fn`/`$fa`/`$fs` are
ignored rather than lowered to `segments`, because ADR-0009 defers true faceting
and a faceted-looking import that still bores a round hole would be a lie.

The v1 language is a **declared subset**, and everything outside it is refused
by name with a source position — never dropped — mirroring the fidelity rule of
ADR-0005: 3D primitives (`cube`, `sphere`, `cylinder`, including `r1`/`r2`
cones); transforms (`translate`, `rotate` — Euler and axis-angle, `scale`,
`mirror`, a shear-free `multmatrix`); booleans (`union`, `difference`,
`intersection`, `intersection_for`); modifiers (`*`, `!`, `#`, `%`); variables,
functions, user modules with `children()`, `for`, `if`, list comprehensions,
`let`, `include`/`use`; the common math/list built-ins; and `echo`/`assert`.
2D geometry and extrusion, `hull`/`minkowski`, `polyhedron`, `resize`, and file
imports are refused with a message naming the construct, because none has a
Geometry-tree op (ADR-0005) — adding them is a Kernel/tree decision, not an
importer one. Rejected: embedding OpenSCAD itself (a heavyweight C++ dependency
and a build story ADR-0004 avoids), transpiling straight to `.ocad` in Swift
(duplicates the language work and hides the Geometry tree), and a hand-written
full-language compatibility layer (most of the surface is out of v1 scope
anyway, and unsupported constructs must be loud, not approximated).

## Consequences

- `scad-import in.scad out.json|.ml|.stl` is the CLI: a straight converter, with
  `-` for stdin/stdout. The Shell shells out to it exactly as it does to the
  Engine and Kernel, so the front-end is testable headlessly (`swift test` drives
  a real `.scad` through the importer and the warm pipeline).
- Import produces a **new, unsaved Model**: the conversion is one-way and the
  user decides whether to keep it as an `.ocad` (ADR-0012).
- Scope is the tree's scope. Supporting extrusion or `hull` means extending the
  Geometry tree and the Kernel first; the importer then has somewhere to lower
  them to.
