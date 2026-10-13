# `scad-import` — the OpenSCAD front-end

Converts OpenSCAD (`.scad`) source into the one thing every front-end targets:
the **Geometry tree** (ADR-0003/0005). It can also print a **Modelling DSL**
Model, for editing in the Shell, or realize an **STL** through the Kernel.

```
part.scad ──scad-import──▶ Geometry tree (JSON) ──▶ kernel-host ──▶ STL
                        └▶ Modelling DSL (OCaml) ──▶ engine ──▶ Kernel
```

It is a plain converter: no AppKit, no Engine. The Shell runs it as a subprocess
to render an OpenSCAD document (`.scad` → Geometry tree → Kernel) and to convert
one to a Model (see ADR-0014), and it stands alone as a CLI.

## Build and run

```sh
cargo build -p scad-import
cargo test  -p scad-import

# CLI
./target/debug/scad-import part.scad part.json     # Geometry-tree request
./target/debug/scad-import part.scad part.ml       # Modelling DSL Model
./target/debug/scad-import part.scad part.stl      # through the Kernel
./target/debug/scad-import --to stl part.scad      # to stdout
cat part.scad | ./target/debug/scad-import - --to json
cat part.scad | ./target/debug/scad-import - --to json --base-dir /some/dir
```

The output format comes from `--to`, else the output extension, else JSON.
`--deg` sets the STL tessellation tolerance (default 15). `--base-dir` resolves
`include`/`use` against a directory other than the input file's (the Shell passes
an unsaved buffer's document directory; for stdin the default is `.`).
Diagnostics go to stderr with a phase and position; warnings (ignored attributes,
`undef` reads) are prefixed `warning:`.

## The frame is preserved

OpenSCAD's primitives and vcad's raw frames agree — `cube` corner at the origin,
`cylinder` riding +Z from `z = 0`, `sphere` centred — so the Geometry tree is
emitted in exactly that frame. Nothing is moved during an import.

The DSL, by contrast, is *centred* per ADR-0006. When printing a Model, each
primitive is therefore emitted with an explicit `~anchor`
(`~anchor:(dir [bottom; left; front])` for a cube, `~anchor:bottom` for a
cylinder/cone) so the DSL evaluates to the same solid.

`$fa`/`$fs` are ignored. `$fn` on a `circle()` lowers to the tree's `segments`
(the Kernel then builds a true polygon rather than the analytic circle); unset
stays `0`, the analytic circle. `$fn` elsewhere is still ignored, because ADR-0009
defers true faceting for the curved 3D primitives.

## Supported subset

| area | supported |
|---|---|
| primitives | `cube`, `sphere`, `cylinder` (incl. `r1`/`r2` cones), `center=`, `r`/`d`/`r1`/`r2`/`d1`/`d2` |
| 2D | `square` (scalar or `[w, d]`, `center=`), `circle` (`r`/`d`, `$fn` → `segments`), `polygon` (a single `points` outline, in order) |
| extrusion | `linear_extrude` (`height=`, `center=`, `twist=`, `scale=`, `slices=`) over a 2D child |
| transforms | `translate`, `rotate` (Euler and axis-angle), `scale`, `mirror`, shear-free `multmatrix` |
| booleans | `union`, `difference`, `intersection`, `intersection_for` |
| modifiers | `*` (disable), `%` (background), `#` (highlight), `!` (root) |
| language | variables, `let`, `for`, `if`/`else`, list comprehensions (`for`/`if`/`each`/`let`), functions, function values, user `module`s with defaults and `children()`, `include`/`use` |
| functions | `abs sign floor ceil round sqrt exp ln log sin cos tan asin acos atan atan2 pow min max norm cross len concat str chr ord`, `is_*`, `version` |
| pass-through | `color`, `render`, `group` (geometry kept, attributes dropped), `echo`, `assert` |

Everything else — `text`, `polygon(paths=…)`, `rotate_extrude`, `projection`,
`offset`, `hull`, `minkowski`, `polyhedron`, `resize`, `surface`, `import*` — is
**refused by name** with a source position, because none has a Geometry-tree op
(ADR-0005). That is deliberate: a silent drop is the bug ADR-0005's fidelity
reporting exists to catch.

The Modelling DSL has no 2D or extrusion vocabulary, so a model that contains 2D
geometry is not printable as a Model; `--to ml` emits a `failwith` for that
subtree rather than an approximation. The Geometry tree is the faithful output.

## Divergences from OpenSCAD worth knowing

- OpenSCAD's late-binding module scope (a module body reading the *last*
  assignment of a variable in its enclosing scope) is not reproduced; the
  importer uses ordinary sequential lexical scoping.
- `undef` reads warn and evaluate to `undef` rather than erroring.
- A model that instantiates no geometry is an error.

## Layout

| path | what |
|---|---|
| `src/lexer.rs`, `src/parser.rs` | tokenizer and recursive-descent parser (with source positions) |
| `src/ast.rs` | the statement/expression AST |
| `src/eval.rs` | the interpreter: scopes, modules, functions, includes |
| `src/builtins.rs` | OpenSCAD built-ins → `Shape`, or a named refusal |
| `src/shape.rs` | the nested CSG value in the raw frame |
| `src/tree.rs` | canonical post-order flattening to the Geometry tree |
| `src/dsl.rs` | printing a Modelling DSL Model |
| `src/main.rs` | the CLI |
| `examples/*.scad` | fixtures |
