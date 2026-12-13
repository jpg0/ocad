# Engine spike — does ADR §Models's embedded toplevel work end to end?

**Question.** ADR §Models says Models are real OCaml, evaluated by an *embedded
toplevel*, so a user needs no dune or compiler toolchain. The research
(`ocaml-toplevel-embedding.md`) said the mechanism is real; this spike builds it
and runs the whole pipeline.

**Short answer.** Yes. A Model written in OCaml is evaluated in-process by an
embedded `Toploop`, turned into a Geometry-tree request (ADR §Tree), and handed
to the Kernel — which produces the STL. The vertical slice works.

```
model.ml (OCaml)  ->  engine (embedded Toploop + DSL prelude)
                  ->  Geometry-tree request (JSON, ADR §Tree)
                  ->  kernel-host (vcad)  ->  out.stl
```

## What was built

`engine/`, OCaml, no dune required:

- `engine.ml` — embeds the toplevel. `Toploop.prepare` (returns `bool`), then
  evaluates the DSL prelude, the Model, and a serialization phrase.
- `dsl.ml` — the Modelling DSL prelude: builds a flat Geometry-tree DAG and
  serializes it. Deliberately tiny; it proves the pipeline, not the DSL.
- `model.ml`, `model-union.ml` — two Models.
- `Makefile` — `make run`, `make e2e`.

Build needs only the OCaml compiler (its `compiler-libs` ship the toplevel —
`ocamlcommon.cma ocamlbytecomp.cma ocamltoplevel.cma`):

```sh
brew install ocaml          # 5.5.1
cd engine && make e2e       # Model -> request -> kernel-host -> STL
```

## Results

- `make e2e` produces a mesh whose signed volume is **6429.6 mm³ against an
  analytic 6429.2 mm³ (0.006%)**, reported at **`analytic`** fidelity with no
  degradations — the same answer the fixture gives, now with the Model authored
  in OCaml.
- **Latency:** a full `engine` process (toplevel init + evaluate + serialize) is
  **~40 ms**; the whole `engine | kernel-host` slice is **~180 ms** (debug
  Kernel). Startup + eval is comfortably inside a per-keystroke budget.

## Findings

1. **The toplevel embeds as advertised, and it is bytecode.** `ocamlc` +
   `compiler-libs` is enough; no `ocamlfind`/`opam` needed to build. This is the
   hard constraint from the research made concrete: the Engine is a bytecode
   program (`.cma`), not native.
2. **`parse_toplevel_phrase` is a `ref`** (`!Toploop.parse_toplevel_phrase`),
   and `Toploop.prepare` returns `bool`. Both differ from the "obvious" calls.
3. **Piped input does not get an end-of-input `;;`.** The toplevel lexer
   auto-inserts `;;` *between* phrases but not at EOF, so the last phrase fails
   unless the source is explicitly terminated. The Engine appends `;;\n`.
   This is exactly the kind of thing that would otherwise surface as a
   mysterious `Syntaxerr` in the product.
4. **Node ids are evaluation-order artefacts.** OCaml evaluates arguments
   right-to-left, so `a -- b` numbers `b` before `a`; ids are assigned in
   construction order. That is fine for a DAG (ids are opaque), **but it means
   our ids are not stable across edits** — content-addressing must renumber
   structurally, exactly as vcad's `root_fingerprint` does (canonical post-order
   + renumber). Confirms the ADR §Tree note.
5. **One-shot here; the settled Engine differs only in its loop.** A warm
   toplevel that evaluates on each edit is the same code with a read-eval loop
   around steps 2–3. Sandboxing (isolated, pooled worker processes with time and
   memory caps) is *not* built — this spike proves the mechanism, not the
   safety story, and the research is explicit that there is no in-language
   sandbox (`Sys.command`, the filesystem, and `Marshal` are all reachable).

## Not yet done

- Pooled/sandboxed workers (ADR not yet written).
- Model *edits* rather than whole-source evaluation; no snapshot/backtrack
  recovery around a failing edit.
- The DSL itself: this prelude is a stub. Centred primitives and BOSL2-style
  anchors (ADR §Placement) are not implemented — Models currently carry vcad's raw
  anchoring explicitly (see the `translate` in `model.ml`).
