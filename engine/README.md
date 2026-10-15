# The Engine

The OCaml process that evaluates Models and produces Geometry-tree requests
(ADR-0003). It embeds the OCaml toplevel and **dynlinks the compiled `openvcad`
library**, so a Model's OCaml is type-checked against the real `.cmi` — the DSL
is a library, not a text prelude (ADR-0007).

```
model.ml (OCaml)  ->  engine (toplevel + openvcad.cma)
                  ->  Geometry-tree request (JSON)  ->  kernel-host -> STL
```

## Build and run

Needs OCaml (with compiler-libs) and dune.

```sh
cd engine
./run.sh                                  # flatten a Model to a request (one-shot)
./run.sh examples/attached.ml \
  | ../target/debug/kernel-host out.stl   # full slice: Model -> STL
dune test                                 # DSL golden/property tests
python3 scripts/pool_smoke.py _build/default/lib   # warm loop + sandbox checks
```

## Layout

| path | what |
|---|---|
| `lib/openvcad.ml{,i}` | the DSL: `shape`, vectors, 3D and 2D primitives, booleans, transforms, extrusions, `hull`/`offset`/`projection`/`resize`/`multmatrix`, `polyhedron`/`sweep`/`loft`, `edge_blend`, `attach`, `to_request` |
| `bin/host.ml` | toplevel init, load the DSL, evaluate a Model → request or diagnostic |
| `bin/protocol.ml` | length-prefixed framing for the Engine protocols |
| `bin/engine.ml` | one-shot: flatten one Model |
| `bin/worker.ml` | a warm, isolated evaluator (one per pool slot) |
| `bin/serve.ml` | the pool supervisor: spawns, caps, timeouts, recycles workers |
| `test/dsl_test.ml` | golden request JSON, anchor/placement, validation |
| `examples/*.ml` | Models |

A Model is an OCaml **expression**; the DSL is in scope (no `open` needed) and
top-level definitions are `let ... in`. The Engine is bytecode because
`compiler-libs.toplevel` is (ADR-0003).

## Warm loop and sandbox

`serve <libdir> [pool-size] [max-evals]` speaks the framed protocol on
stdin/stdout:

```
EVAL <id> <deadline_ms> [<deg>] <len>\n<model source>   -> OK|ERR <id> <len>\n<json>
PING                                            -> PONG
SHUTDOWN
```

`<deg>` is the per-request tessellation tolerance in degrees; omit it for the
preview default (15). It is how preview and export share one Engine.

Workers are warm (the DSL loads once) and isolated in their own processes under
`ulimit` caps (CPU, processes, file size), with a per-edit timer and a
supervisor wall-clock backstop that kills and replaces a hung worker. Warm edits
are ~3 ms; a full one-shot run is ~40 ms. Memory and capability limits are
**not** enforced yet — see `../docs/research/engine-pool.md`.

