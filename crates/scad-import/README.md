# `scad-import` — the OpenSCAD front-end

Converts OpenSCAD (`.scad`) source into the one thing every front-end targets:
the **Geometry tree** (ADR §Models/§Tree). It can also print a **Modelling DSL**
Model, for editing in the Shell, or realize an **STL** through the Kernel.

```
part.scad ──scad-import──▶ Geometry tree (JSON) ──▶ kernel-host ──▶ STL
                        └▶ Modelling DSL (OCaml) ──▶ engine ──▶ Kernel
```

It is a plain converter: no Engine. The Shell runs it as a subprocess
to render an OpenSCAD document (`.scad` → Geometry tree → Kernel) and to convert
one to a Model (see ADR §Documents), and it stands alone as a CLI.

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
`undef` reads) are prefixed `warning:`. `--diagnostics json` turns that stderr
into one JSON object per event —
`{"kind":"error","phase":"parse","line":3,"col":5,"message":"expected `)`, found `;`}`,
`{"kind":"warning","phase":null,"line":4,"col":9,"message":"…"}`,
`{"kind":"echo","phase":null,"line":7,"col":5,"message":"hi"}` — leaving stdout
and the exit status untouched, so the Shell can mark an error where the front-end
found it instead of parsing `line N, column M` back out of the prose.

## The frame is preserved

OpenSCAD's primitives and vcad's raw frames agree — `cube` corner at the origin,
`cylinder` riding +Z from `z = 0`, `sphere` centred — so the Geometry tree is
emitted in exactly that frame. Nothing is moved during an import.

The DSL, by contrast, is *centred* per ADR §Placement. When printing a Model, each
primitive is therefore emitted with an explicit `~anchor`
(`~anchor:(dir [bottom; left; front])` for a cube, `~anchor:bottom` for a
cylinder/cone) so the DSL evaluates to the same solid.

`$fn` on a `circle()` lowers to the tree's `segments` (the Kernel then builds a
true polygon rather than the analytic circle); unset stays `0`, the analytic
circle. `$fn` on the 3D curved primitives is still deferred — ADR §Facets defers
true faceting there — but no longer silently. The importer reads `$fn`, `$fa` and
`$fs` for `cylinder`/`sphere`/`rotate_extrude`/`offset` and for BOSL2's
`cyl`/`tube`, computes the facet count OpenSCAD would use (`$fn` overrides;
otherwise `ceil(max(min(360/$fa, 2πr/$fs), 5))`), and warns when that count would
move the surface by more than ~1% of the radius (`cos(π/n) < 0.99`, about
`n <= 22`), naming the primitive and the count. A model that requests no
resolution keeps the analytic solid without a warning, and the requested count
itself still never reaches the Geometry tree.

## Supported subset

| area | supported |
|---|---|
| primitives | `cube`, `sphere`, `cylinder` (incl. `r1`/`r2` cones), `center=`, `r`/`d`/`r1`/`r2`/`d1`/`d2` |
| 2D | `square` (scalar or `[w, d]`, `center=`), `circle` (`r`/`d`, `$fn` → `segments`), `polygon` (a single `points` outline, in order) |
| extrusion | `linear_extrude` (`height=`, `center=`, `twist=`, `scale=`, `slices=`) over a 2D child; `rotate_extrude` (`angle=`, `$fn`) |
| text | `text(...)` as a `Text2D` in the one bundled font: `size=` is scaled by **100/72** into the tree's `height`, which is an em size, because OpenSCAD drives FreeType at 100 dpi where 72 was meant (its bug #4304, so `size=10` is an em of 13.888 — measured to match OpenSCAD to -0.000% on the same face); `font=` (the bundled name, or absent), `halign=` sets the tree's alignment, and `valign=` sets the tree's vertical alignment, one OCCT `Graphic3d_VerticalTextAlignment` frame per name (`"bottom"`, `"center"`, `"top"`, `"baseline"`; `docs/specs/text.md` has the mapping and where it diverges from OpenSCAD); a `font` that names a style and no family (`":style=bold"`) draws the bundled face and **warns** that the requested weight is not applied; `spacing` (unless 1), `direction`, `language`, `script`, an argument outside the signature, and any `font` that names another family are refused by name |
| text3d | BOSL2's `text3d(...)` **lowers** to `linear_extrude(height=h, center=true)` over the `text` above — a lowering, not a tree op, because BOSL2's `text3d` is `linear_extrude` over a straight pass-through to OpenSCAD's filled-glyph `text()`, not single-stroke lettering. `h=`/`height=`/`thickness=` are one value; `spacing`, `direction`, `language`, `script`, `size`, `font` go through `text`'s own rules; a non-default `anchor`, `spin`, `orient`, `atype` or `center=true` is refused by name (BOSL2's attachment machinery is not implemented) |
| resolution | `projection(cut=true)` (a cross-section); `resize` (`newsize`, `auto=`) |
| set ops | `hull` (2D and 3D convex hull); `offset` — the round join for the positional form and `r=`, the sharp (mitered) join for `delta=` |
| transforms | `translate`, `rotate` (Euler and axis-angle), `scale`, `mirror`, `multmatrix` (any affine matrix, shear included) |
| booleans | `union`, `difference`, `intersection`, `intersection_for` |
| modifiers | `*` (disable), `%` (background), `#` (highlight), `!` (root) |
| language | variables, `let`, `for`, `if`/`else`, list comprehensions (`for`/`if`/`each`/`let`), functions, function values, user `module`s with defaults and `children()`, `include`/`use` |
| libraries | `include`/`use` of `<BOSL2/…>` is recognised and its API provided natively (below); any other `<…>` library resolves against `$OPENSCADPATH` and `~/Documents/OpenSCAD/libraries` as well as the model's directory |
| functions | `abs sign floor ceil round sqrt exp ln log sin cos tan asin acos atan atan2 pow min max norm cross len concat str chr ord`, `is_*`, `version`, `version_num` |
| polyhedron | `polyhedron(points=…, faces=…)` — polygon or triangle faces, either winding; `convexity` is accepted and dropped (OpenSCAD's own manual says it has no effect) |
| pass-through | `color`, `render`, `group` (geometry kept, attributes dropped), `echo`, `assert` |

Everything else — `polygon(paths=…)`, `minkowski`, `surface`, `import*`,
`offset(chamfer=)` (the Kernel has no chamfer join), 3D `offset`, and
`projection(cut=false)` — is **refused by name** with a source position,
because none has a Geometry-tree op (ADR §Tree). That is deliberate: a silent drop
is the bug ADR §Tree's fidelity reporting exists to catch. The one conversion that
turns out not to fit is a `text` whose `halign` is `center` or `right`: the
Modelling DSL lays text out one way and exposes no alignment, so `--to ml` prints
a `failwith` naming the alignment rather than a Model that would render elsewhere.
The same goes for a `text3d`, whose `atype="baseline"` default is a vertical frame
the DSL does not reach: the `failwith` names `"baseline"`, so the tree is what
renders.

## BOSL2

`include <BOSL2/std.scad>` is not parsed — `std.scad` is a 45-line umbrella over
some 77,000 lines — it is *intercepted*, and the part of the BOSL2 API the corpus
uses is provided natively: the directional and single-axis transforms
(`up`/`down`/`left`/`right`/`fwd`/`back`, `xrot`/`yrot`/`zrot`, `rot`,
`zmove`, `zscale`, `skew`), `rect`/`ring`/`ellipse`/`round_corners`,
`cuboid`/`cyl`/`tube`/`wedge`/`pie_slice` (with `anchor`/`spin`/`orient` and
`rounding`/`chamfer`), `text3d`, `top_half`/`bottom_half`/`grid_copies`/`yflip_copy`,
`stroke` (2D paths and regions, constant width, round/square joints, butt/round/square/
chisel caps), `diff` and the tag modules (`tag`, `tag_this`, `default_tag`, `force_tag`, `hide`,
`show_only`, `show_all`, `show_int`), `edge_mask` with `rounding_edge_mask` and
`chamfer_edge_mask`,
`attach`/`position`/`align`/`attachable` (each shape publishes its own measured
geometry through a thread-local scope stack as it evaluates its children, which is
the `$parent_geom` those modules read), `trapezoidal_threaded_rod`/`threaded_rod`,
and the anchor constants (`TOP`, `BOTTOM`, `LEFT`, `RIGHT`, `FRONT`/`FWD`, `BACK`,
`CENTER`, `UP`, `DOWN`), which exist only when the include is present. The rest of
BOSL2's 1428 exported names are refused by name.

BOSL2's `attachable()`-wrapped `cube`, `sphere` and `cylinder` are provided too:
they take `anchor`, `spin` and `orient` and go through the same placement path as
the rest of the family, publishing their own geometry as the parent so
`cylinder(anchor=TOP) { …children… }` positions children against the anchored
primitive. `center=` overrides `anchor=` exactly as BOSL2's `get_anchor` does.
Those three arguments are honoured on those three built-ins **only**:
`polyhedron` (which BOSL2 does not override), `square`, `circle`,
`linear_extrude`, `translate`, `rotate` and `union` still refuse them, and
`atype`/`cp`/`rounding`/`chamfer`/`edges`/`except`/`realign`/`teardrop`/`trim` are
still refused on the three as well.

The VNF pieces `scaled-dome` and `tap_button.v2` need are provided on the BOSL2
list representation (`[points, faces]`): `sphere()` as a function (the `"orig"`
spheroid), `cyl()` as a function (plain, cone and equal-radius chamfered forms),
`top_half`/`bottom_half` as functions on a VNF (a closing cap is built for a single
cut outline), `vnf_bend` on any axis, `zmove`/`zscale`, the axis moves and
`xrot`/`yrot`/`zrot` with `p=`, and `vnf_polyhedron`. The rest of the VNF algebra,
the rounded and cone-chamfered `cyl()` forms and cuts that leave several outlines
are refused by name (`docs/bosl2-equivalents.md`).

A VNF reads as that list — `vnf[0]`, `len(vnf)`, `is_list(vnf)` — but it also
carries the op tree its idioms mean, so `vnf_polyhedron` emits a sphere, a cylinder
or a half-space intersection rather than a `Polyhedron`, and a Model built out of
VNFs converts to ops instead of a wall of points. The mesh is kept where no op says
the same thing: a chamfered `cyl()`, `vnf_bend`, a VNF built by hand, and anything
put through a non-uniform `zscale`.

`ring(angle=…)` builds a partial ring as a filled region: the module hands BOSL2's
open path to `region()`, so the importer emits the same `Polygon` that
`polygon(ring(…))` does.

Built-in modules reject the BOSL2-only arguments they cannot honour (`rounding`,
`edges`, `atype`, …) rather than ignoring them — ignoring them silently
mis-positions the shape, which is the failure ADR §Placement exists to prevent.
Where a BOSL2 form cannot be honoured it is refused by name rather than
approximated: the two-anchor `attach(parent, child)` and its `align=`/`inside=`/
`inset=`/`shiftout=` (they need the child anchor BOSL2 reads from `$attach_to`),
`attachable()`'s `axis=`/`offset=`/`cp=`, `thread_helix`, and any BOSL2-only
argument the front-end cannot read.

The Modelling DSL covers every Geometry-tree op (ADR §Models), so `--to ml` prints
any model it can import, and the Model evaluates to the same tree — the same
triangle count and bounds, checked across the corpus. The one thing a Model does
not carry is the 3D `$fn` resolution, which ADR §Facets defers in both languages.

## Divergences from OpenSCAD worth knowing

- OpenSCAD's late-binding module scope (a module body reading the *last*
  assignment of a variable in its enclosing scope) is not reproduced; the
  importer uses ordinary sequential lexical scoping.
- `undef` reads warn and evaluate to `undef` rather than erroring.
- The resolution `$fn`/`$fa`/`$fs` asks for on a 3D curved primitive is not
  honoured (ADR §Facets): the Kernel builds the smooth analytic solid. Where that
  would move the surface by more than ~1% of the radius the importer warns and
  names the primitive and the facet count, so the loss of fidelity is never
  silent.
- BOSL2's partial `ring(angle=…)` refuses a scalar `angle > 360`, a non-default
  `anchor` and `cp`, and errors on `ring(angle=undef)` where BOSL2 treats it as
  absent; its tiny-angle cutover is slightly more permissive than BOSL2's.
- A child that produces nothing is an operand, as in OpenSCAD: `difference` with an
  empty first child, or `intersection`/`intersection_for` with any empty child, is
  empty, and `hull`, `offset`, `projection`, `rotate_extrude` and `resize` of nothing
  are empty. A braced block contributes its children as separate operands, an `if`,
  `for` or `let` is one operand, and an untaken `if` or a `*`/`%` child is none.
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
