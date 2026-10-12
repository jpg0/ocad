# vcad's loon front-end — survey for the OCaml-embedded DSL design

Survey of the `vcad-loon` crate and the `loon` language it executes, taken from the
clone at `/Users/jpg/src/openvcad/third_party/vcad`. Goal: learn what their modelling
front-end does, without copying it.

**Bottom line up front.** `loon` is an **external** Lisp-family / s-expression scripting
language (`loon-lang`), pinned by git rev, and **not in this repo**. `vcad-loon` is a thin
bridge: it parses loon, injects vcad's own prelude (`lib/src/lib.loon`), evaluates it with
`loon_lang::interp`, and walks the resulting `Value::Adt` tree into `vcad_ir::Document`.
Parametricity is bolted on *outside* the language proper: a declaration-scanner, an AST
rewrite pass, and an empirical (evaluate-and-diff) provenance recovery. If we are building a
different front-end, the interesting lessons are mostly about that bolt-on layer, not the
loon language itself.

---

## 1. What loon is

### Dependency: external, git-pinned, not in-repo

`crates/vcad-loon/Cargo.toml:11-16`:

```toml
[dependencies]
# Pinned to a loon revision (like phyz in the root manifest) rather than the
# sibling path, so vcad resolves when pulled by git; the root's
# [patch."https://github.com/ecto/loon"] builds local checkouts and CI against
# ../loon, the same clone they always used.
loon-lang = { git = "https://github.com/ecto/loon", rev = "c12ef566613995f913012c79773bab825950566f" }
vcad-ir = { path = "../vcad-ir", version = "0.10.0" }
```

`Cargo.lock:3229-3231` resolves `loon-lang` v0.7.0 from
`git+https://github.com/ecto/loon?rev=c12ef566...`. There is **no** `loon-lang` directory
in the clone, no git submodule (`.gitmodules` absent), and nothing cached under
`~/.cargo/git` locally — so I could not read loon's own parser/interpreter source. Everything
about the language below is inferred from how vcad *uses* it and from vcad's comments.
Treat the "paradigm" description as high-confidence inference, not doc-verified.

### Where parser / evaluator live

`crates/vcad-loon/src/lib.rs`:

- Parse: `loon_lang::parser::parse(&full_source)` (`lib.rs:143`).
- Evaluate: `loon_lang::interp::eval_program_with_modules(exprs, base_dir, provider, Some(VCAD_LIB_SOURCE))` (`lib.rs:157`).
- Value model: `loon_lang::interp::Value` (`lib.rs:10`), an enum with at least
  `Adt(tag, fields)`, `Vec`, `Str`, `Float`, `Int`, `Bool`, `Keyword`, `Unit`
  (see `convert.rs:140-145`, `801-829`).
- AST: `loon_lang::ast::{Expr, ExprKind}`; `ExprKind` variants visible in
  `params.rs:224-233` — `List`, `Vec`, `Set`, `Tuple`, `Map`, `Quote`, `Unquote`,
  `UnquoteSplice`, `DotAccess`, plus `Symbol`, `Str`, `Float`, `Int`, `Bool`, `Keyword`.
- Modules: `loon_lang::module::{MapProvider, ModuleProvider}` (`lib.rs:11`, `modules.rs:39`).

### Language shape (inferred)

S-expression / Lisp-like, `[...]` for lists, `#[...]` for vectors, `;` line comments,
prefix arithmetic `[+ a b]`, keyword options `:unit "mm"`, string literals. From
`lib/src/lib.loon` it clearly has **type/ADT declarations** (`[type Solid [Cube f64 f64 f64] ...]`,
`lib.loon:50-135`), **lambdas** `[fn [x y z] ...]`, **let** (`[let name value body]` — note
the trailing-body form), **match** on constructor tags (`lib.loon:727-734`), **macros**
(`[macro ...]` is a statement head, `lib.rs:186`), a `pipe` threading macro
(`lib.loon:11-12`, `convert` tests `lib.rs:454-464`), `do`, `assert-eq`, `map`, `flatten`,
`str`, `if`, `any?`, `to-int`. So: a dynamically-typed, functional, homoiconic-ish scripting
language with user macros — closer to a Scheme/Clojure-flavoured CAD DSL than to a
declarative geometry format.

### The vcad-specific vocabulary lives in-repo

The geometry vocabulary is *not* in `loon-lang`; it is vcad's prelude, bundled by
`include_str!`:

`crates/vcad-loon/src/lib.rs:25-26`:

```rust
/// The bundled vcad loon library source.
pub const VCAD_LIB_SOURCE: &str = include_str!("../../../lib/src/lib.loon");
```

`lib/src/lib.loon` (848 lines) declares the `Solid`/`Sketch`/`Path`/`Material`/`SceneEntry`/
`Assembly` ADTs and every convenience constructor as a `[let ... [fn ...]]` closure
(the comment at `lib.loon:6-8` explains the closure trick to capture ADT constructors).
This split — generic language upstream, domain vocabulary as a bundled prelude — is worth
noting for us.

### The two-bucket API surface

`vcad-loon` exposes, in `lib.rs`:

- `eval_vcad(source, base_dir) -> Result<Document, String>` (`lib.rs:33-35`) — the plain path.
- `eval_vcad_parametric(source, base_dir, modules) -> Result<(Document, Vec<String>), String>` (`lib.rs:55-90`) — plain result plus recovered `parameters`/`datums`/`bindings` and warnings.
- `eval_vcad_with_modules` / `eval_vcad_to_value` / `eval_vcad_to_value_with_modules` (`lib.rs:102-132`).
- `eval_vcad_file` (`lib.rs:397-402`).
- A CLI example `examples/loon2vcad.rs` that runs a `.loon` file through `eval_vcad_file` and prints JSON.

---

## 2. What a loon model looks like

Real examples in the repo (all `.loon`):

- `lib/src/main.loon` — the stdlib smoke test.
- `lib/src/lib.loon` — the prelude itself.
- `hardware/k1-ball-cuff/k1-ball-cuff.loon`, `…-mono.loon` — full print-in-place part.
- `hardware/rose-pro/rose-pro.loon`, `plates.loon` — a 22-DOF humanoid structure (generated).
- `crates/vcad-eval/tests/fillet_torture/*.loon` — 24 small kernel fixtures.
- `crates/vcad-loon/tests/fixtures/rana.params.loon` — a parameter-table document (no geometry).

### Smallest complete program

`crates/vcad-eval/tests/fillet_torture/cube-baseline.loon` (entire file):

```loon
; Control: plain cube, modest fillet. Must succeed.
[let body [cube 10.0 10.0 10.0]]
#[[fillet 1.0 body] body]
```

Two top-level value forms collected into a vector; a `let` with a trailing body; subject-last
`[fillet r solid]`.

### A representative small model, with parameters, transforms, booleans

From `crates/vcad-loon/src/lib.rs:974-985` (test, but idiomatic):

```loon
[let base [cube 100.0 60.0 10.0]]
[let hole1 [translate 20.0 15.0 0.0 [cylinder 5.0 15.0]]]
[let hole2 [translate 80.0 15.0 0.0 [cylinder 5.0 15.0]]]
[let hole3 [translate 20.0 45.0 0.0 [cylinder 5.0 15.0]]]
[let hole4 [translate 80.0 45.0 0.0 [cylinder 5.0 15.0]]]
[let drilled [pipe base
  [difference hole1]
  [difference hole2]
  [difference hole3]
  [difference hole4]]]
[fillet 2.0 drilled]
```

Reading it: primitives `[cube x y z]`, `[cylinder r h]`; transforms `[translate x y z solid]`,
`[rotate rx ry rz solid]`; booleans **subject-last** — `[difference tool subject]`, so
`[pipe base [difference hole1]]` means `base − hole1` (confirmed at `lib.loon:301-304`,
`chained_booleans.rs:1-14`). `pipe` is thread-last. A `[root solid "material"]`/`[root-named ...]`
form marks scene roots (`lib.loon:594-599`).

### Parameters, datums, stacks (the parametric vocabulary)

From the prelude's own header (`lib.loon:23-44`) and `docs`:

```loon
[defparam pitch_axis_x 310.0]                 ; a named, settable value
[defparam femur_len "pitch_axis_x - 40"]      ; derived formula (a STRING)
[defparam bore 10.0 :unit "mm" :min 4.0 :max 40.0 :description "..."]
[param "wall" 2.0]                            ; expression form, evaluates to 2.0

[datum-plane "femur_inner" y 131.0]           ; named reference plane
[datum-axis  "pitch" x 0.0 0.0 310.0]         ; named reference axis
[datum-point "hip"   0.0 0.0 310.0]

[stack y "leg" 131.0                          ; declarative packing stack
  [lane "femur_inner" 5.0]                    ;   -> leg_femur_inner_lo / _hi
  [gap  "idler_run"   1.0]                    ;   -> leg_idler_run (a named clearance)
  [lane "idler_boss"  3.0]]                   ;   -> leg_end at the outer face
```

Reads, used where a literal coordinate would otherwise go:
`[datum "name"]`, `[datum+ "name" offset]`, `[datum-x|y|z "name"]` (`lib.loon:37-41`,
`params.rs:9-26`). Semantics: a datum is a named, single-source-of-truth reference; two parts
referencing one datum cannot disagree (`params.rs:339-347`, tests `parametric.rs:167-186`).

### Variant tables (a design family in one file)

`crates/vcad-loon/tests/fixtures/rana.params.loon` (a real fixture, abbreviated).
A complete small example from `docs/variant-parameter-tables.md:20-40`:

```loon
[deftable rana
  [defparam envelope_d 100.0 :unit "mm"]
  [defparam shell_wall 2.4 :unit "mm"]
  [defparam rotor_r "envelope_d / 2 - shell_wall"]
  [defparam pocket_clearance 0.2 :unit "mm"]
  [defparam gear_module 0.5 :unit "mm" :scale_with_envelope false]

[defvariant rana_60c :from rana :scale 0.6
  :description "0.6x print mule"
  [override pocket_clearance 0.4
    :why "60c mule first print: 0.2 pocket was interference-tight, +0.2 fits"]]
```

This is *the* flagship ergonomic idea: scale-the-family but hold COTS/process parameters
(`:scale_with_envelope false`), with per-value provenance (`Source`, `variants.rs:137-203`)
so `vcad params diff` can explain exactly what a mule finding changes.

### A full real model

`hardware/k1-ball-cuff/k1-ball-cuff-mono.loon` (251 lines) is the best "what production loon
looks like" example: a long prose header documenting design intent and two historical bugs,
then `[let fit-comp 0.25]`, local helper closures
(`[let bx [fn [sx sy sz px py pz] [translate px py pz [cube sx sy sz]]]]`,
`k1-ball-cuff-mono.loon:77`), a `pipe` chain of unions/differences (`:225-234`), and a DFM
assertion as the last-but-one statement (`[assert-eq [snap-check ...] true]`, `:249`).
That last point matters: **checks are expressions that fail the run**, not a separate linter.

### Modules

A module is a loon file; top-level `let`s are exports once any `pub` appears
(`lib/src/lib.loon` is imported as `[use lib]` in `main.loon:3`; `hardware/rose-pro/rose-pro.loon:35`
does `[use plates [plate-x plate-y ...]]`). Resolution order — importer's directory, then
`$VCAD_LOON_PATH`, then an in-memory map that wins if supplied
(`modules.rs:1-34`, `lib.rs:677-721`). Note `modules.rs:25` says `.oo` is also accepted as
an extension.

---

## 3. How source maps to the IR

### Entry / provenance split

`eval_vcad` delegates to `eval_vcad_parametric` and drops the warnings (`lib.rs:33-35`).
The parametric path (`lib.rs:55-90`) is the whole story:

```rust
let exprs = parse_program(source)?;          // collect top-level values + prepend prelude
let decls = params::scan(&exprs)?;           // static declaration scan (no eval)
let run = |env| {                            // env: HashMap<String, f64>
    let rewritten = params::rewrite(&exprs, env)?;   // substitute reads -> literals
    let value = run_program(&rewritten, base_dir, provider.clone())?;
    value_to_document_in(&value, base_dir)               // ADT -> Document
};
if decls.is_empty() { /* plain path, no clone, no recovery */ }
let mut doc = run(&decls.env()?)?;
let recovery = recover::recover(&decls, &doc, run);      // empirical, see §4
doc.bindings = recovery.bindings;
doc.parameters = decls.params;
doc.datums = decls.datums;
Ok((doc, warnings))
```

Key design choice: **declarations are resolved statically, before the interpreter runs.**
`params::scan` walks the AST (`params.rs:258-300`), collects `defparam`/`param`/`datum-*`/
`stack` into a `Decls { params, base, datums, reads }` (`params.rs:56-72`), and
`params::rewrite` substitutes every read form with the concrete number it denotes
(`params.rs:496-604`). Declarations collapse to inert `[let ...]` bindings so they neither
evaluate nor become the program's value (`params.rs:536-541`). So the interpreter only ever
sees plain arithmetic — the parametric machinery never touches the language runtime.

### Value::Adt -> Document

`crates/vcad-loon/src/convert.rs:17-109`, `value_to_document_in`: it matches the root value's
ADT tag and dispatches:

- a `Solid` tag → `convert_solid`, push a `SceneEntry { material: "default" }`;
- `SceneEntry`/`NamedSceneEntry` → root entry (the named form stamps `node.name`);
- `Material` → `Document.materials`;
- `Assembly` → `convert_assembly`;
- a mate tag → `convert_mate`;
- `Value::Vec` → recurse `merge_value_into_doc` (so `#[[root ...] [root ...]]` merges).

`convert_solid` (`convert.rs:1472-1890`) is one big `match tag { ... }` that maps each ADT to a
`CsgOp`: `"Cube" -> CsgOp::Cube { size }`, `"Difference" -> { left, right }`, transforms,
patterns, sheet metal, sweeps, imports, fasteners/holes/bolt-circles (which *expand* into
subtrees). Field arity is checked by `assert_fields` (`convert.rs:2071-2079`) and typed by
`f64_val`/`u32_val`/`str_val`/`bool_val` helpers (`convert.rs:801-844`). `Sketch`, `Path`,
and sketch-segment ADTs get their own converters (`convert.rs:1900-2068`, `1962-2020`).

### Node ids

Sequential and deterministic, assigned by a single counter as the tree is walked:

`convert.rs:768-799`:

```rust
struct ConvertCtx { doc: Document, next_id: NodeId, base_dir: ..., sheet_chains: ... }
fn alloc_id(&mut self) -> NodeId { let id = self.next_id; self.next_id += 1; id }
fn insert_node(&mut self, op: CsgOp) -> NodeId {
    let id = self.alloc_id();
    self.doc.nodes.insert(id, Node { id, name: None, op });
    id
}
```

Because `convert_solid` recurses into children *before* constructing the parent op
(e.g. `convert.rs:1677-1694`: `let left = convert_solid(fields[0])?; let right = ...; CsgOp::Union{left,right}`),
ids come out in **post-order**: leaves first, parents later. There is no stable hash or
source-position id — re-evaluation with a different branch structure renumbers everything.
That is precisely why parameter *bindings* are keyed by `BindingKey(node_id, field_path)`
(`vcad-ir/src/parameters.rs:164`) and why recovery has to re-verify at a fresh point.

### Recovering parameters / datums / bindings

`doc.parameters` and `doc.datums` come straight from the static scan (`lib.rs:87-88`) — they
are not recovered, they are *declared*. `doc.parameters: HashMap<String, Parameter>`
(`vcad-ir/src/lib.rs:2161`), `doc.datums: HashMap<String, Datum>` (`:2172`),
`doc.bindings: Bindings` (`:2166`). `Parameter` carries an `Expr` value that may be
`Number` or a `Formula(String)` (`vcad-ir/src/parameters.rs:35,104`); `resolve_parameters` /
`resolve_datums` / `resolve_document` live in `vcad-ir/src/{parameters,datum,resolve}.rs`.
`Decls::env()` calls `vcad_ir::resolve_parameters` (`params.rs:82-84`).

`bindings` are the hard part and are recovered **empirically**, see §4.

### Program plumbing worth noting

- `parse_program` rewrites multi-value programs: several top-level value forms are each bound
  `let __vcad_top_N` and collected into a final `#[...]` (`lib.rs:134-147`, `355-394`). A
  hand-written bracket scanner (`split_top_level`, `lib.rs:220-348`) handles this because
  a loon program's value is only its last expression.
- `rootnames::capture` rewrites `[root symbol "mat"]` to
  `[root-named symbol "mat" "symbol"]` so the author's binding name survives onto the IR node
  (`rootnames.rs:1-49`; test `lib.rs:422-432`).

---

## 4. Parameterisation

How adjustable parameters are expressed, in layers:

1. **`defparam` / `param`** — a named value with optional metadata: `:unit`, `:min`, `:max`,
   `:description` (`params.rs:304-333`). `:min`/`:max` are *metadata only* in this crate;
   nothing here renders a slider. There is no slider concept anywhere in the repo linked to
   loon (grep for "slider" only finds the assembly joint kind). The adjustable-parameter
   surface is presumably a UI elsewhere that edits `Document.parameters` and calls
   `vcad_ir::resolve_document` (the "`set_parameters` path",
   `tests/parametric.rs:11-24`, `lib.rs:37-44`).
2. **Derived parameters are formula strings** evaluated by the IR's own expression parser:
   `[defparam b "a * 2"]` (`params.rs:652-656`, `parametric.rs:136-146`). Names must be
   identifier-safe; kebab-case is rejected with a suggestion because `-` would parse as
   subtraction (`params.rs:142-163`, test `parametric.rs:231-239`).
3. **Datums and stacks** turn reference geometry into named parameters:
   `[stack y "leg" 131.0 [lane ...] [gap ...]]` emits `leg_femur_inner_lo/_hi`,
   `leg_idler_run`, `leg_end`, ... each a `Parameter` and, for boundaries, a `Datum`
   (`params.rs:409-484`; worked values in `parametric.rs:264-284`). Widening a gap slides
   everything outboard of it.
4. **Variant tables** (`variants.rs`) — `deftable`/`defvariant`/`override`/`scale`, the
   `:scale_with_envelope` flag, inheritance chains, and `Source` provenance; plus `resolve`
   and `diff` (`variants.rs:635-873`). This is a separate sub-language parsed from the same
   AST, independent of geometry evaluation.
5. **Binding recovery** — because declared parameters reach geometry through arbitrary loon
   code and by evaluation time every field is a bare `f64`, `recover.rs` recovers which
   document field a parameter drives by **finite differencing**:
   - evaluate at nominal, then at `v+h` and `v+2h` per base parameter
     (`recover.rs:88-131`, `PROBE_SCALE = 1e-3`);
   - keep only fields that move **affinely** (third point must equal linear extrapolation,
     `AFFINE_TOL`), else report as non-affine and leave literal;
   - build a formula `constant + Σ slope·param`, snap coefficients to simple rationals
     (`snap`, `recover.rs:300-308`);
   - **fail-closed verification**: re-resolve candidate bindings at a fresh test point
     (`0.61803·h`), compare field-by-field to a ground-truth evaluation, drop any disagreement
     (`recover.rs:155-227`).
   Cost is `2n+2` extra evaluations for `n` base parameters; skippable via
   `VCAD_LOON_NO_PARAM_RECOVERY=1` (`lib.rs:44-54`, `tests/parametric_opt_out.rs`).
   Warnings name inert parameters and non-affine/topology-changing ones (`recover.rs:233-274`).

The stated contract (`tests/parametric.rs:119-133`): driving a parameter and resolving must
equal re-authoring the source with that value and re-evaluating.

---

## 5. Ergonomics worth learning from

### Placement / transforms — purely positional

Transforms are ordinary CSG nodes taking explicit numbers:
`[translate x y z solid]`, `[rotate rx ry rz solid]` (Euler degrees),
`[scale sx sy sz solid]`, `[mirror ox oy oz nx ny nz solid]` (`lib.loon:306-319`).
Conventions are stated once in `plates.loon:8-9`: Z-up, mm, degrees; cube corner at origin;
cylinder axis +Z with base at z=0. Subject-last + `pipe` make chains read top-to-bottom:

```loon
[pipe [cube 50 30 5] [difference [cylinder 3 10]] [fillet 1.0] [translate 0 0 10]]
```

(`lib.rs:454-464`). There is **no geometric anchoring/attachment** in the sense of "mate this
face to that face during modelling": placement is numeric transforms all the way down.

### The closest things to anchoring

1. **Datums** (`datum-plane`/`datum-axis`/`datum-point` + `[datum …]` reads) — named reference
   geometry that multiple features share, so they cannot drift apart (`params.rs:335-400`).
   That is anchoring-by-shared-coordinate, not attachment topology.
2. **Assembly joints and mates** — `ConvertCtx` builds `parent_anchor`/`child_anchor` on
   `Joint` (`convert.rs:436-533`; IR fields `vcad-ir/src/lib.rs:179-180`), and mates
   (`mate-coaxial`, `mate-planar-offset`, `mate-pattern-phase`) are *assertions checked
   against the posed assembly, never solved* (`lib.loon:629-638`: "the transforms stay the
   source of truth and a mate says what they are supposed to add up to"). So even at the
   assembly level, transforms are authored, and mates verify — they do not drive placement.
3. **Symmetry helpers** — `mirror-pattern`, `quad-pattern` (`lib.loon:321-334`), and
   `mirror-group-x/y/z` for whole assemblies (`lib.loon:692-801`), which encode the
   pseudovector rules for joint axes. Excellent ergonomics for left/right pairs.

### Errors

- Everything is `Result<_, String>`; there is no structured error type, no source span on
  the converted result. Messages are constructed ad hoc, e.g.
  `format!("{tag}: expected {expected} fields, got {}", fields.len())`
  (`convert.rs:2071-2079`), `"expected Solid ADT, got {value}"` (`convert.rs:1475`),
  and the intentionally-helpful `segments_val` message explaining that a low `-n` count does
  not make a faceted prism (`convert.rs:849-870`). Some of these leak internal PascalCase
  tags (`unknown Solid variant: {tag}`) rather than the surface form the author wrote.
- The AST does carry span and node id — `params.rs:217-221` deliberately preserves both when
  rewriting (`to_literal` only replaces `e.kind`) with the comment "so downstream error
  reporting still points at the source" — but that fidelity is not surfaced by `vcad-loon`,
  which throws the `String` away from any location.
- Declaration errors are better: they name the offending parameter and suggest a fix
  (`check_name`, `params.rs:146-163`); variant errors are very detailed
  (`variants.rs:747-767`).
- "Fail-closed" is a theme: non-affine parameters lose their binding *and warn*; DFM checks
  are `assert-eq` expressions that refuse the run (`k1-ball-cuff-mono.loon:249`).

---

## 6. Lessons for the OCaml DSL

- **Keep the generic engine and the domain vocabulary separate.** loon is external; vcad's
  geometry vocabulary is a bundled prelude (`include_str!("…/lib.loon")`, `lib.rs:26`). A
  clean split lets the DSL's core stay small and the CAD vocabulary evolve independently —
  but note their bolt-on cost: parametric declarations, datums, variants and recovery are all
  *outside* the language, implemented as AST pre/post-passes in Rust.

- **Resolve design intent statically, don't make the interpreter symbolic.** `params::scan`/
  `rewrite` turn declarations and reads into plain literals *before* evaluation
  (`params.rs`). The interpreter only ever sees numbers; no symbolic `Value` threading. This
  is a strong, portable pattern — but it forces derived values to be **formula strings**
  (`"envelope_d / 2 - shell_wall"`) parsed by the IR, which loses tooling (no pointers, no
  types, weak errors) and requires name rules (kebab-case rejected). An *embedded* DSL in
  OCaml can do strictly better: real host-language expressions and types for derived values,
  no stringly-typed formulas.

- **Steal the datum/stack idea; consider making it first-class rather than a rewrite.**
  Named shared planes/axes and the declarative `[stack … [lane][gap]]` are the best ergonomic
  ideas here: they make interference bugs structurally impossible and make clearances named.
  But in loon they are string-keyed pre-evaluation magic. In OCaml we can expose them as real
  values (a `Datum.t`) with the compiler enforcing that a read refers to a declared datum,
  instead of a runtime "not a declared parameter or datum" error (`params.rs:505-509`).

- **Decide deliberately about anchoring.** loon is fully positional: transforms everywhere,
  datums as shared coordinates, and assembly mates as *checked assertions* rather than
  solved constraints (`lib.loon:629-638`). That is a coherent, predictive-tool-friendly
  stance (no constraint solver, deterministic IR). If our DSL wants real attachment
  (face-to-face, axis-aligned), that is a genuine divergence, and we should be explicit that
  we are trading determinism/simplicity for a solver.

- **Take the provenance ideas, leave the empirical recovery — if we can avoid it.**
  vcad's `Source` enum and `params diff` (`variants.rs:137-203`, `635-873`) are excellent:
  every resolved value explains where it came from and why it did/didn't scale. But
  `recover.rs` exists only because the language erased names; it costs `2n+2` re-evaluations
  and is fail-closed because finite differences are fragile. An embedded DSL that keeps
  symbolic/typed parameters through evaluation should not need evaluate-and-diff recovery at
  all — that is the single biggest thing to *avoid* inheriting, and a strong argument for the
  embedded approach.

- **Error reporting is where their front-end is weakest.** `Result<_, String>`, no spans
  surfaced, internal tags leaked into messages (`convert.rs`). loon's AST retains spans and
  node ids (`params.rs:217-221`) but the bridge discards them. Our DSL should carry source
  locations end-to-end and report *the surface form the author wrote*, not the desugared ADT
  tag. Also emulate their fail-closed discipline: recover only what can be verified, drop and
  warn otherwise (`recover.rs:155-227`), and make design-rule checks expressions that fail
  the run.

- **Smaller wins:** subject-last + `pipe` for readable CSG chains; `[assert-eq ...]` checks
  living in the model; the `:scale_with_envelope false` idea for design families
  (process/COTS values that must not scale); documenting conventions once (units, up-axis,
  origins) rather than per-call; and module resolution with an in-memory map override
  (`modules.rs:20-34`) for filesystem-free/agent hosts.

---

## Uncertainty / caveats

- `loon-lang` source is **not available locally** (git dep not cached; no submodule), so the
  parser/grammar/interpreter description is inferred from vcad's usage and comments, not read
  from loon. The inference is consistent across many call sites but is not doc-verified.
- I did not find a slider/UI widget implementation for parameters in this repo; `:min`/`:max`
  exist only as `Parameter` metadata. It is possible the UI lives in a separate repo.
- `variants.rs` (`deftable`/`defvariant`) is a *separate* parser from `params.rs`; both walk
  the same `loon_lang::ast`, but they are not unified, and parameter-table documents are
  apparently not evaluated as geometry (they hold tables only).
- Line numbers refer to the clone at the pinned rev of `vcad` as of this survey; the
  `loon-lang` rev is `c12ef566613995f913012c79773bab825950566f`.
