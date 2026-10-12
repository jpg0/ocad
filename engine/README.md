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
./run.sh                                  # flatten a Model to a request
./run.sh examples/attached.ml \
  | ../target/debug/kernel-host out.stl   # full slice: Model -> STL
dune test                                 # DSL golden/property tests
```

## Layout

| path | what |
|---|---|
| `lib/openvcad.ml{,i}` | the DSL: `shape`, vectors, primitives, booleans, transforms, `attach`, `to_request` |
| `bin/engine.ml` | the toplevel host: loads the library, evaluates a Model, flattens it |
| `test/dsl_test.ml` | golden request JSON, anchor/placement, validation |
| `examples/*.ml` | Models |

A Model is an OCaml **expression**; the DSL is in scope (no `open` needed) and
top-level definitions are `let ... in`. The Engine is bytecode because
`compiler-libs.toplevel` is (ADR-0003); the settled Engine keeps a warm toplevel
and runs in a pooled, sandboxed worker, which this one-shot host does not.
