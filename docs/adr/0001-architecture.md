# OCAD architecture

The one decision record. Other documents cite its sections as `ADR §Name`.
History is in git; this describes what is true now.

## Parts

OCaml **Models** evaluate to a **Geometry tree**, the Rust **Kernel** turns it
into a **Mesh**, and the **Shell** shows it. The Kernel is OpenCascade behind
`crates/kernel-host`, because robust B-rep booleans are a multi-year effort and
not ours to write. OCaml owns the Modelling DSL and evaluation (the Engine,
`engine/`). The Shell is a Tauri app (`desktop/`): a Rust backend and a
TypeScript/CodeMirror frontend, on macOS and Windows. A platform-native Shell
was rejected because it can only ever serve one platform.

## Boundary

The Engine produces a request, `{ tree, tessellation }`, as JSON; the Kernel
returns a Mesh with its fidelity, any degradations and the backend that made it.
The request is immutable and stateless: no Kernel object handle crosses the
boundary, so nothing can drift. `kernel-host` is both a library and a CLI
(`kernel-host out.stl` reads a request on stdin; `--backends` lists backends).
The Shell and `ocad-mcp` link the library and call it in-process; the Engine is
always a separate process, because it runs user code (§Workers). The cost of
in-process is that a Kernel crash is the host's crash.

Tessellation quality (`deg`) belongs to the request, never to the tree.

## Models

A Model is one OCaml expression ending in a `shape`. The DSL is a compiled
library (`engine/lib/ocad.ml`, signature in `ocad.mli`) with an abstract `shape`
type; the Engine embeds the OCaml toplevel and evaluates Models as bytecode
against the real `.cmi`, so Models are type-checked and users need no compiler
toolchain. The DSL only builds values and never calls the Kernel, so the Kernel
runs once, over the whole tree, at the boundary. A `shape` is flattened by a
canonical post-order walk that renumbers nodes and dedupes identical subtrees,
so ids and hashes are stable across edits.

The DSL has a constructor for every tree op: 3D primitives, `square`, `circle`,
`polygon`, `text`, the extrusions, `hull`, `offset`, `projection`, `resize`,
`multmatrix`, `polyhedron`, `sweep`, `loft`, `edge_blend`, `text3d`,
`import_step`. Operations on a profile preserve the profile's frame, and
`linear_extrude` runs from `z = 0` unless `~center:true`. Edge selection for
`edge_blend` is BOSL2's (`edges_at`, `edges_along`, `all_edges`).

Rejected: a text prelude over the toplevel (no interface, no type checking), a
mutable global builder (impure, unstable ids), compile-and-`dlopen` (slow, needs
a toolchain), and a custom interpreted language (not real OCaml).

## Workers

The toplevel has no in-language sandbox: a Model can reach `Sys.command`, the
filesystem and `Marshal`. So a supervisor keeps a pool of warm worker processes,
each loading the DSL once (about 3 ms per warm edit against about 40 ms
one-shot). Workers run under `ulimit` caps on CPU seconds and file size, each
edit has an interval timer, and the supervisor enforces a wall-clock deadline
and replaces any worker that hangs, crashes or exits. `RLIMIT_NPROC` is not
set: it is per user, so capping it makes `fork` fail in an ordinary session.
Each edit runs inside `Btype.snapshot`/`backtrack`, so a failed edit rolls back;
workers are recycled after a bounded number of edits because the toplevel's
bindings accumulate. Workers never outlive the supervisor.

Not enforced: memory (macOS has no settable address-space limit) and
capabilities (a Model can still read `$HOME`, open sockets and `exec`). A
Seatbelt profile is the deferred route to deny-by-default.

## Tree

The Geometry tree is a flat `NodeId`-keyed DAG (`BTreeMap`, so serialization is
deterministic) plus a root. Flat so a node can be shared and subtrees hashed.
Ops: `Cube`, `Cylinder`, `Sphere`, `Cone`, `Torus`; `Union`, `Difference`,
`Intersection`; `Translate`, `Rotate`, `Scale`, `Mirror`, `Affine`; `Square`,
`Circle`, `Polygon`, `Text2D`; `LinearExtrude`, `RotateExtrude`, `Offset`,
`Resize`, `Projection`, `Hull`, `EdgeBlend`, `Sweep`, `Loft`, `Polyhedron`;
`StepImport`. `StepImport` is the one op whose result depends on a file and not
only on the serialized tree.

```jsonc
// request
{ "tree": { "nodes": { "1": { "type": "Cube", "size": [20, 20, 20] },
                       "2": { "type": "Cylinder", "radius": 5, "height": 40, "segments": 0 },
                       "3": { "type": "Difference", "left": 1, "right": 2 } },
            "root": 3 },
  "tessellation": { "deg": 15 } }

// response (fields as printed by kernel-host and ocad-mcp)
{ "ok": true, "vertices": 324, "triangles": 648, "backend": "occt",
  "fidelity": "analytic",   // analytic | triangle-soup | mesh-only | empty
  "degradations": [] }      // [{ op, node, kind, wrong_geometry, message }]
```

The tree is the Kernel's raw contract, so it stays uniform and loud: an op the
Kernel cannot realise is refused by name, never dropped, and a boolean that
degrades says so in the response's fidelity and degradations instead of
returning triangle soup silently.

## Placement

Primitives are centred on their own bounding box, because a Model built on
mismatched frames silently removes the wrong volume. Placement uses named
anchors in BOSL2's family: `top bottom left right front back center`, composed
by `dir [top; left]`, with `center` as zero. `~anchor` moves that point of the
shape to the origin; `~orient` tips its +Z.

A `shape` carries analytic bounds, computed in the DSL so placement needs no
Kernel round trip: exact for the 2D shapes, untwisted `linear_extrude`,
`resize`, `multmatrix` and `polyhedron`, and a conservative superset for `hull`,
`offset`, `rotate_extrude`, `sweep` and `loft`. Anchors compile to ordinary
transforms and never reach the Kernel.

There is one placement verb, `attach`: `body |> attach ~at:top bolt` puts the
child's origin at the parent's anchor and points the child's +Z outward. It
returns only the placed child; combining is `union`'s job. BOSL2's wider verb
set and its two-argument `attach` were rejected as surprising, and so was
deriving anchors from the Kernel (impure).

## Facets

Curved 3D primitives take no resolution argument: unset means smooth and
analytic, and the Kernel ignores their `segments`. `~segments` exists only where
the tree honours it (`circle`, `offset`, `rotate_extrude`). When per-primitive
facets arrive they must mean real faceted geometry (OpenSCAD `$fn` semantics),
not tessellation quality, and need their own fidelity story for sphere and torus.

The importer reads `$fn`, `$fa` and `$fs` only to warn: it computes the facet
count OpenSCAD would use (`$fn` overrides, else
`ceil(max(min(360/$fa, 2πr/$fs), 5))`) and warns when that would move the surface
by more than 1% of the radius (`cos(π/n) < 0.99`, about `n <= 22`). The count
never reaches the tree.

## Kernel

`kernel-host` defines a `Kernel` trait with backend-neutral `Evaluation`,
`Fidelity` and `Degradation`, and a `Backend` enum. OpenCascade is the only
backend, behind the `occt` feature, and `kernel-host` refuses to compile without
one; the trait stays so another can be added.

It binds `opencascade-sys` from our fork (`jpg0/opencascade-rs`, submodule
`third_party/opencascade-rs`, outside the workspace, consumed through
`[patch.crates-io]`). The fork vendors OCCT 8.0.1 (a nested submodule under
`crates/occt-sys/OCCT`) and adds what the published crate lacks: boolean options
(`SetGlue`, `SetNonDestructive`, `SetFuzzyValue`, `SetRunParallel`) and
`MakeEdge` from two vertices. Options inherited from OCCT's protected
`BOPAlgo_Options` base cannot be cxx methods; the idiom is an inline free
function in the crate's header plus a `#[cxx_name]` free function. The fork is
ours to rebase, and the submodule gitlink must point at a pushed commit. A cold
build takes about five minutes.

`cadrum`, a faster-to-build OCCT crate, was rejected: 8 of our op variants
(hull, polyhedron, cut-projection, resize, 2D offset joins, twisted extrude,
non-uniform scale, affine) are inexpressible in it, it has no 2D model, no
options channel, no escape hatch to raw shapes, and no validity or fidelity
notion, which our "never silently wrong geometry" rule needs.

## Text

`Text2D` is filled glyph outlines, drawn by OCCT (`StdPrs_BRepFont`), so text is
analytic like every other shape. OCCT silently compiles glyph calls to stubs when
FreeType is missing, so FreeType 2.14.3 is a pinned submodule
(`third_party/freetype`, named by `OCCT_FREETYPE_DIR` in `.cargo/config.toml`)
and the build refuses to configure without it.

There is one bundled font, Noto Sans Regular; the tree's `font` field is its
name, `~font` omitted selects it, and any other name is refused by name (no
alias table, no filesystem lookup, which would make geometry depend on the
machine). The font travels in memory. Stroke fonts are refused.

The Engine owns placement, so it needs exact text boxes without opening a font.
They come from a generated per-glyph table (`engine/lib/text_metrics.ml`, U+0020
to U+00FF, units exact at OCCT's `ppem = 4800`), produced by the
`gen-text-metrics` binary through the same bridge the renderer uses and checked
in; a Rust test regenerates it and compares byte for byte, and the Engine
refuses a codepoint outside the table. The Kernel draws at a deterministic pen
origin and the Engine translates, leaving `alignment` at `left`; only
`scad-import`, which has no metrics, passes `halign` through for the Kernel to
apply. Kerning is applied by the Kernel and not by the Engine's box.

## OpenSCAD

`scad-import` is a Rust crate that converts `.scad` into a Geometry tree
(`--to json`), a DSL Model (`--to ml`) or an STL (`--to stl`), with `--base-dir`
to resolve `include`/`use` and `--diagnostics json`. It lives beside the tree it
targets so the vocabulary is not duplicated.

It preserves OpenSCAD's raw primitive frames (`cube` at the origin corner,
`cylinder` riding +Z), because moving geometry during an import would be a silent
bug; `--to ml` pays the centring back with explicit `~anchor`s so the Model is the
same solid. The language it accepts is a declared subset: anything outside it is
refused by name with a source position, never dropped or approximated.
Embedding OpenSCAD itself and a full compatibility layer were rejected.

## Documents

A Model is a UTF-8 `.ocad` file: plain OCaml, so evaluation is unchanged, and the
extension keeps it distinct from other OCaml modules. `.ml` files (the Engine's
`examples/`) open too. A document's language is decided by extension when opened
and fixed for its life: an OCAD Model (`.ocad`) or an OpenSCAD script (`.scad`),
so saving never rewrites one as the other.

The Shell holds documents in tabs, each with its own source, file, edited flag and
language; opening an open file selects its tab. A Model renders through the warm
Engine and the Kernel. A `.scad` renders directly: `scad-import --to json`, then
the Kernel, skipping the Engine; its buffer is the `.scad` itself, never a
regenerated Model. Converting a `.scad` to a Model is one-way and opens a new,
unsaved tab. Both paths meet at the Kernel and yield the same result, so the
viewport and exports do not know which language they show. Exports are STL and
STEP.

The Shell reloads a tab from disk when the file's modification time moves, only if
the tab has no unsaved edits, so an external edit (the chat's) shows up without
ever discarding the user's. It polls the active tab once a second.

## Shell

`desktop/src-tauri` links `kernel-host`, drives the Engine process and starts the
chat; `desktop/src` is the editor, viewport, tabs, console and chat pane.
`desktop/bundle.sh` packages the Engine, its stdlib signatures, `scad-import` and
`ocad-mcp` as resources and signs the result ad hoc; it builds
`target/release/bundle/macos/OCAD.app`. The Shell uses the Kernel's default
backend and has no backend selector.

## Chat

The chat runs the user's own agent CLI, one process per turn, so it uses their
subscription, edits the file they are looking at, and checks its work with the
same tools an agent outside the app would have. The harnesses are Claude Code
(`claude`), `agy` and `opencode`, found through `OCAD_CLAUDE`, `OCAD_AGY`,
`OCAD_OPENCODE` or the usual install paths; none is bundled. The Messages API was
rejected as per-token and leaving us the tool loop, and the Agent SDK as a runtime
the bundle would have to carry.

For Claude Code each message is `claude -p --output-format stream-json --verbose`
with `--resume <session>` once one exists, so the Shell holds no long-lived
process. What it may do is fixed by flags: `--permission-mode dontAsk`,
`--allowedTools "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__ocad__*"`,
`--strict-mcp-config`, an inline `--mcp-config` that starts `ocad-mcp` against the
app's own Engine, and `--append-system-prompt`. Everything else, Bash included, is
refused without asking. Web access is allowed for part dimensions and library
docs, at the cost that web text reaches a session that can edit files. Claude
changes a document by editing the file; auto-reload brings it in. Sessions are
kept per harness and file. The user's own configuration (hooks, plugins,
`CLAUDE.md`) applies.

`ocad-mcp` (`crates/mcp`) renders through the Kernel in-process. Its tools verify
(`render`, `meshcheck`, `section`, `xsection`, `silhouette`, `view`, `leaktest`,
`geomdiff`, `verify`), manage files (`rename`, `list_projects`,
`read_project_file`, `read_chat`, `search_chats`), slice (`orca_*`), and teach:
`dsl_guide` serves `docs/modelling-guide.md`, `request_feature` opens a
pre-filled GitHub issue for the user to review and submit (nothing is filed by
the call), and `render` warns when a `hull` encloses spheres, which is slow.

Running this for other people on their own subscriptions is a policy question this
record does not settle.
