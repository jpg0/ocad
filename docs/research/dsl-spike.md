# DSL spike — the Modelling DSL, built and verified

**Question.** Do the DSL decisions hold up when actually built and run end to
end? The DSL is a compiled OCaml library (`engine/lib`) with an abstract
`shape`, evaluated by the Engine and lowered to the Geometry tree the Kernel
consumes (ADR §Models/§Placement/§Facets).

**Short answer.** Yes. `Model → engine → kernel-host → STL` works, and building
it surfaced six concrete problems — four in the DSL, two in the Kernel — all
found by *verification*, not by reading. Every one below produced a plausible-
looking answer, which is why running it mattered.

## What was built

```
engine/lib/openvcad.ml{,i}   the DSL: vec, primitives, booleans, transforms, attach, to_request
engine/bin/engine.ml         toplevel host: dynlinks openvcad.cma, evaluates a Model, flattens
engine/test/dsl_test.ml      golden request JSON, anchor/placement, validation
engine/examples/*.ml         cube-minus-cylinder.ml, attached.ml
```

`dune build && dune test`; `./run.sh <model.ml> | ../target/debug/kernel-host out.stl`.

## Results

| Model | result |
|---|---|
| `cube-minus-cylinder.ml` | 6429.6 mm³ vs analytic 6429.2 (**0.006%**), fidelity `analytic` || `attached.ml` (base + two posts by anchor) | 7483.6 mm³ (~0.1%), fidelity `analytic`, bbox as intended |
| `dsl_test` | 8 tests pass: golden dedup JSON, `~anchor`, transforms, attach, validation, rotated bounds |

## Bugs found (all fixed)

1. **Default `~anchor` silently recentred transforms.** `place` applied
   `anchor=center` unconditionally, so `translate ~by:(-10,-10,0)` was followed
   by a counteracting `+10,+10,0` — the user's translation vanished. Anchors are
   now no-ops unless explicitly given.
2. **`-0` was not `0`.** `Printf "%.17g" (-0.)` emits `-0`, so identical shapes
   hashed differently. Canonicalised in `num`.
3. **Centring was never lowered.** The DSL (and ADR §Placement) assumes centred
   primitives, but vcad's `Cube` is corner-at-origin and `Cylinder`/`Cone` are
   `z ∈ [0, height]`. The first example *passed by luck* (the cylinder happened
   to cover the cube's z range); the second exposed it, putting the base at
   `[0,40]³`. A centred primitive is now lowered to the raw op plus a translate.
4. **`attach`'s operands were the wrong way round** for `|>`: `parent |> attach
   ~at child` desugars to `attach ~at child parent`, so it placed the *parent*.
   Signature is now `(child, parent)`, matching the pipe reading.

## Kernel behaviours surfaced by the fidelity channel

5. **Coplanar face contact degrades the exact boolean.** A post meeting a face
   *exactly* makes vcad's union fall back to the mesh path — `fidelity` drops to
   `triangle-soup` with a `boolean-fallback` degradation, while the volume still
   looks right. The `attached` example now sinks each post 1 mm so the model
   stays analytic. This is the single most important thing a Model author needs
   to know, and it is invisible without ADR §Tree's fidelity field.
6. **Unioning a duplicated overlapping parent degrades too.** An `attach` that
   returned `parent ∪ child` produced `union [base∪post1; base∪post2]` — two
   coincident bases — and the same fallback. So `attach` is pure placement and
   combining is `union`'s job: `union [base; base |> attach ~at:top post; …]`.

## Also learned

- **A corner anchor tilts the child** (the anchor's outward direction is the
  diagonal). Placing something upright at a corner needs `align`, which is
  deferred — expected, but worth knowing it is not a bug.
- **The Engine dynlinks the library** rather than linking it, so the Model's
  OCaml type-checks against the real `openvcad.cmi`. It is bytecode
  (`compiler-libs.toplevel`), and piped source needs an explicit `;;` at EOF.

## Not built (as decided)

`~segments` true faceting (ADR §Facets); sketches/extrude/patterns/fillets;
parameter annotations; custom anchors; `align`/`position`/`orient`; a warm
edit loop; sandboxed pooled workers; the Shell.
