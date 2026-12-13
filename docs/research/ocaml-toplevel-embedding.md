# Embedding the OCaml bytecode toplevel for Models

**Question this answers.** Does ADR §Models ("Models are real OCaml, evaluated by an
embedded toplevel") stand as written? We need the concrete mechanism for a
long-lived OCaml **Engine** that (a) links the OCaml toplevel, (b) evaluates
user-authored OCaml **Models** as bytecode on each edit, and (c) ships with no
opam/dune on the user's machine. The Engine is OCaml (ADR §Parts); the geometry
kernel is Rust behind a subprocess (ADR §Boundary), so the Engine never needs native
OCaml for geometry.

**Verdict: feasible, and ADR §Models stands — with one hard constraint and two
additions.** The constraint: *the Engine must be a bytecode OCaml program*,
because `compiler-libs.toplevel` (the `Toploop` module) exists only for the
bytecode runtime (`ocamlnat` is experimental and not installed by default). Two
additions: (1) run the toplevel inside a dedicated worker process with timeouts
and memory caps rather than trusting user code in-process; (2) define each Model
inside a stable module/binding name so repeated edits replace rather than
accumulate state. Neither invalidates the ADR. Because geometry already runs
out-of-process in Rust, the bytecode restriction costs nothing where it would
matter.

Everything below is verified against OCaml's own source and manual; uncertainty
is flagged explicitly.

---

## 1. Embedding the bytecode toplevel in a long-lived process

### 1.1 The supported API

The toplevel is not a special binary; it is a normal OCaml program built against
the `compiler-libs.toplevel` findlib package (the modules `Toploop`,
`Topcommon`, `Topeval`, `Topdirs`, `Compmisc`, `Compenv`, `Clflags`, …). The
`ocaml` command itself is this program plus a driver. The relevant public API in
`toplevel/toploop.mli` (OCaml 5.3) is:

- `Toploop.parse_toplevel_phrase : (Lexing.lexbuf -> Parsetree.toplevel_phrase) ref`
- `Toploop.execute_phrase : bool -> Format.formatter -> Parsetree.toplevel_phrase -> bool`
  — execute one phrase; the first `bool` controls printing of results; returns
  `false` on error. Uncaught exceptions in user code are caught and printed.
- `Toploop.prepare : Format.formatter -> ?input:input -> unit -> bool` — "Setup
  the load paths and initial toplevel environment and load compilation units in
  `preload_objects`." This is the modern one-call initializer.
- `Toploop.initialize_toplevel_env : unit -> unit` — the older, lower-level
  initializer (sets `!Toploop.toplevel_env := Compmisc.initial_env ()`).
- `Toploop.toplevel_env : Env.t ref` — the typing environment; mutated in place.
- `Toploop.getvalue : string -> Obj.t` / `setvalue : string -> Obj.t -> unit` —
  read/write toplevel value bindings.
- `Toploop.loop`, `Toploop.run_script`, `Toploop.use_input`, `Toploop.load_file`,
  `Toploop.add_hook`, `Toploop.print_out_phrase`, `Toploop.formatter_for_warnings`
  (via `Location`), and directive registration via `Toploop.add_directive`.

Crucially, `Toploop` is built on `Topcommon`/`Topeval`; loading the library runs
`Topeval.init ()`, which calls `Symtable.init_toplevel ()` exactly once. That
module-initialiser also asserts you are *not already inside the toplevel*
(`invalid_arg "The ocamltoplevel.cma library from compiler-libs cannot be loaded
inside the OCaml toplevel"`). So the library is initialized once per process and
cannot be nested.

### 1.2 Initialization and evaluation loop

The minimal shape (bytecode OCaml Engine, no C host needed):

```ocaml
(* engine.ml — dune: (libraries compiler-libs.toplevel ocad) (modes byte) *)
let ppf = Format.std_formatter  (* or a formatter over a Buffer for capture *)

let () =
  (* set_paths + initialize_toplevel_env + load preload_objects + Startup hooks *)
  if not (Toploop.prepare ppf ()) then exit 2;
  (* Optional: pin warnings to our formatter, silence the version banner *)
  Location.formatter_for_warnings := ppf;
  Clflags.noversion := true

let eval src =
  let lb = Lexing.from_string src in
  try
    let phr = !Toploop.parse_toplevel_phrase lb in
    Toploop.execute_phrase true ppf phr      (* false = error already printed *)
  with
  | Compenv.Exit_with_status _ -> false       (* e.g. #quit *)
  | exn -> Location.report_exception ppf exn; false
```

Notes from the OCaml source (`toplevel/byte/topmain.ml`, `toplevel/toploop.ml`):

- The real `ocaml` driver does exactly `Toploop.prepare ppf ()` then
  `Compmisc.init_path ()` then `Toploop.loop`. Embedding just skips `loop` and
  calls `execute_phrase` yourself. The interactive `loop` additionally wraps each
  phrase in `Btype.snapshot ()` / `Btype.backtrack snap` (rollback after a type
  error) and calls `Env.reset_cache_toplevel ()`. **You should replicate this**
  around each edit so a failed typecheck cannot corrupt subsequent ones.
- `Sys.interactive` is set to `true` when the library loads; that is fine.

### 1.3 Capturing output and errors

- Build a `Format.formatter` over a `Buffer` (or `Format.str_formatter`) and
  pass it to `execute_phrase`; the inferred types, values, and error messages are
  written there. `Location.separate_new_message` / `print_out_phrase` hooks let
  you decorate or suppress it.
- Route warnings through `Location.formatter_for_warnings := ppf`.
- `execute_phrase` catches *evaluation* exceptions (it runs user code through
  `load_lambda`, which restores the symbol table and binding table on exception)
  and prints them via `print_exception_outcome`. But exceptions raised *while
  typing* (e.g. `Env.Error`, fatal warnings) and control exceptions
  (`Compenv.Exit_with_status`) propagate, so wrap the call in `try … with`.
- Anything written by user code with `print_endline` / `prerr_*` goes to the
  process's stdout/stderr, not to your formatter. For a clean protocol, either
  redirect fds 1/2 for the worker, or expose DSL-specific printing that writes to
  your channel.

### 1.4 Sketches for a non-OCaml host (only if needed)

The Engine is OCaml, so the above suffices. But if you ever embed the runtime in
a C or Rust host (e.g. to share one runtime with a native host), the mechanism is the
standard C-embedded-runtime one:

**C.** Compile the OCaml side (with the toplevel + your DSL) to an object and
link it into your C program, then call a registered callback:

```ocaml
(* engine_stubs.ml *)
let eval src =
  let lb = Lexing.from_string src in
  let phr = !Toploop.parse_toplevel_phrase lb in
  Toploop.execute_phrase true Format.str_formatter phr
let () = Callback.register "ocad_eval" eval
```

```c
#include <caml/callback.h>
#include <caml/mlvalues.h>
int main(int argc, char **argv) {
  caml_startup(argv);                         /* once, at process start */
  value *f = caml_named_value("ocad_eval");
  value out = caml_callback(*f, caml_copy_string(src));
  ...
}
```

Build (from the OCaml discuss thread and the manual):

```sh
ocamlc -custom -output-obj -o engine_stubs.o \
  -I +compiler-libs \
  compilerlibs/ocamlcommon.cma compilerlibs/ocamlbytecomp.cma \
  compilerlibs/ocamltoplevel.cma engine_stubs.ml
# then link engine_stubs.o + libcamlrun.a into the host
```

A user in the OCaml forum reports this working ("Embedding the OCaml bytecode
compiler in C", 2025) using `caml_startup`, `Callback.register`, and
`Toploop.prepare`/`run_script`. Treat their snippet as a starting point, not a
guaranteed build.

**Rust / `ocaml-interop`.** `ocaml-interop` is an FFI layer, *not* a toplevel:
the OCaml side is still a bytecode OCaml library built against
`compiler-libs.toplevel` that registers `ocad_eval` with `Callback.register`, and
you call it from Rust:

```rust
use ocaml_interop::{ocaml, OCamlRuntime};
ocaml! { fn ocad_eval(src: String) -> String; }

fn main() {
    let _guard = OCamlRuntime::init().expect("OCaml runtime init");
    OCamlRuntime::with_domain_lock(|cr| {
        let out = ocad_eval(cr, "let n = 1 + 1".to_string());
        println!("{out}");
    });
}
```

The crate README says its "API IS CONSIDERED UNSTABLE AT THE MOMENT", and the
runtime-handle API changed significantly across 0.11/0.12 — check `docs.rs` for
the exact version. `ocaml-interop` does not save you from writing the OCaml-side
`Toploop` driver; it only removes C glue.

---

## 2. Many evaluations in one long-lived process

**Is the `Toploop` re-entrant across phrases? Yes for *sequential* phrases; no
for *nested* evaluation.** Each `execute_phrase` call fully completes before the
next begins. State lives in two mutable globals that persist by design:

- `Topcommon.toplevel_env` (the typing environment) — extended by each phrase.
- `Topeval.toplevel_value_bindings` (a `string -> Obj.t` map of evaluated values).

A forum answer from the OCaml team (dariusf, "Embedding a toplevel", 2024) puts
it plainly: "The state of the toplevel environment is kept in
`Topcommon.toplevel_env`, which `execute_phrase` mutates, so no extra work needs
to be done to preserve the state." So user definitions do survive across edits.

What actually breaks, and the mitigations:

- **Redefinition is shadowing, not mutation.** Re-running `let f = …` or
  `module Model = struct … end` adds a new environment entry and shadows the old
  one. That is what you want for "evaluate the whole Model on each edit", but
  see the accumulation note below.
- **Accumulation / leak.** `toplevel_value_bindings` is keyed by
  `Translmod.toplevel_name id`, where `id` is a fresh `Ident.t` per definition, so
  every edit leaks an entry until GC frees the value. Over thousands of edits a
  warm worker grows. Mitigation: recycle workers on a schedule, or evaluate the
  Model wrapped in a *single fixed module name* and only ever bind that one name
  (plus a fixed result binding).
- **Typechecker rollback.** Wrap each edit in `Btype.snapshot ()` and
  `Btype.backtrack snap` on failure (as `Toploop.loop` does) and call
  `Env.reset_cache_toplevel ()`, otherwise a half-typed Model can poison the next
  compile.
- **Loading things twice.** `#load`-ing the same `.cma` twice, or loading a `.cma`
  that was already statically linked (`-linkall`), errors or conflicts. Load
  stdlib + DSL exactly once at Engine startup; never re-load per edit.
- **`topfind` / findlib.** Not needed at all. `#use "topfind"` re-registers
  findlib directives and is a known source of "loaded twice" trouble; avoid it by
  preloading the DSL into the toplevel. ADR §Models rejects a toolchain, and findlib
  is part of that toolchain.
- **Native code cannot be linked in.** Bytecode object files only. `#load` of a
  `.cmxs` (native plugin) is not supported by the bytecode `Dynlink`; the manual
  states "Native-code object files produced by `ocamlopt` cannot be loaded in the
  toplevel system `ocaml`." Mixed bytecode+native in one process is a prototype
  fork, not upstream (see §6). **This is the reason the Engine must be bytecode.**
- **One-shot library init.** `Topeval.init`/`Symtable.init_toplevel` runs once;
  don't try to reset the toplevel by re-initializing.

**Consequence for the design.** Define the Model under one stable name, e.g.
evaluate a phrase that looks like `module Model = struct <user code> end` (this
is what `#mod_use` does internally), or a fixed `let model = …`. Then each edit
is: snapshot → `execute_phrase` → on success, read the binding
(`Toploop.getvalue`) and run the DSL to build the Geometry tree → backtrack on
failure. This keeps the environment bounded and mirrors the ADR's "re-evaluate
the whole Model on each edit".

---

## 3. Sandboxing and safety

**A Model is arbitrary OCaml running with the Engine's full privileges.** The
toplevel gives user code the linked stdlib and DSL, which includes `Sys.command`,
`Unix` (if linked), the filesystem, and `Marshal`. There is no in-language
capability sandbox. Known escape hatches:

- `Marshal.from_channel` / `Stdlib.input_value` are explicitly type-unsafe; a
  hand-crafted serialized value can forge pointers and read process memory — the
  exact technique used to break a "blacklist `external` and `unsafe`" OCaml
  sandbox at PlaidCTF 2021 (`Digest.file` + `input_value` read the flag).
- `external` declarations can call any C stub already linked, so banning the
  literal token `external` or `unsafe` is not sound.
- Infinite loops, allocation bombs, deep recursion (stack overflow), `exit`,
  `Unix._exit`, and signals all terminate or hang the host.
- A segfault or abort in a C stub or the runtime kills the process.

`execute_phrase` protects the *typing environment* (it restores the symbol and
binding tables when user code raises), but it cannot protect the *OS process*.
So:

- **In-process toplevel** is only acceptable for trusted Models. It is the
  fastest and simplest (no serialization of the environment), but a bad Model
  takes down the Engine and, if the Engine is the same process as the shell,
  unsaved editor state.
- **Subprocess isolation** is the robust boundary: the Engine spawns one or more
  worker processes, each a custom bytecode toplevel preloaded with the DSL,
  talking a phrase-in / tree-or-error-out protocol. Apply an OS time limit, an
  address-space (`RLIMIT_AS`) cap, and a fresh worker after a crash. This mirrors
  ADR §Boundary's reasoning for the Rust kernel (a crash must not take the Engine
  down) and is the recommendation here.

**Latency budget for "evaluate on every keystroke".** Splitting the cost:

- Parse + typecheck + bytecode-compile + execute a small Model phrase: single
  digit to low tens of ms. This is the per-edit cost and is well within the
  target.
- *Spawning* a fresh bytecode process and re-loading `stdlib.cma` + the DSL
  `cma`/`cmi`: this is the expensive part (tens to a couple hundred ms) and must
  **not** happen per keystroke.

Therefore use a **pool of warm, pre-initialized workers** (or one long-lived
worker with a watchdog), not a process per edit. Send only the changed phrase.
Debounce keystrokes; treat a compile as cancellable by superseding it. The
numbers above are estimates from how the runtime works, not measured on this
machine — benchmark before committing to a budget.

---

## 4. Shipping the runtime, stdlib, and DSL without opam/dune

Two workable strategies, both supported:

1. **Self-contained custom executable (`-custom`).** `ocamlc -custom` (or
   `ocamlmktop -custom` for a toplevel) links the runtime, stdlib, compiler-libs,
   and your DSL into one executable that needs no `ocamlrun` and no OCaml
   installation. This is the standard answer to "distribute an OCaml binary and
   `.cma` files" (OCaml forum, 2021: "you'll likely want to use the `-custom`
   flag"). The Engine binary becomes this executable (or the worker binary is
   built this way).
2. **Ship a stock runtime + stdlib a la carte.** Include the `ocamlrun`/`ocaml`
   binary, the standard library directory (`stdlib.cma` + `*.cmi`, plus the
   `compiler-libs/*.cma`), your DSL `*.cma`/`*.cmi`, and `stublibs/*.so` for any
   C stubs. Locate them with:
   - `OCAMLLIB` (or `CAMLLIB`) → the stdlib dir, so the toplevel finds `ld.conf`;
   - `CAML_LD_LIBRARY_PATH` / `ld.conf` → C stub shared libraries;
   - `OCAMLTOP_INCLUDE_PATH` / `#directory` / `-I` → `.cmi`/`.cma` search path.
   See OCaml manual ch. 15 (runtime) and ch. 22 (interfacing C).

Key facts for the bundle:

- The user's Model is typechecked against the DSL, so the DSL's **`.cmi` files
  must be reachable** — a loaded `.cma` alone is not enough (forum, 2021: "you
  will have to carry the `.cmi` files of the libraries you want to give the user
  access to").
- A neat trick, used by Geneweb, avoids shipping `.cmi` files at all: embed
  marshalled `Cmi_format.cmi` values and override
  `Persistent_env.Persistent_signature.load` to serve them. The compiler has
  special handling for the initially-opened `Stdlib` module that can bypass that
  hook, which is why their attempt needed `Clflags.nopervasives` /
  `no_std_include` workarounds; treat this as advanced and optional.
- Build the Engine/worker with dune `(modes byte)` — `compiler-libs.toplevel` is
  bytecode-only. `-linkall` ensures the DSL is fully linked so the Model can call
  everything.
- macOS note: a `-custom` executable is a single Mach-O, which is easiest to sign
  and notarize. If you instead load C stubs dynamically (`stublibs/*.so`), every
  dylib must be signed for the app's hardened runtime. Prefer `-custom` to keep
  the bundle to one binary. (Uncertainty: exact notarization behaviour with
  embedded stub dylibs should be verified against your signing setup.)

---

## 5. Developer toolchain and package maintenance

On the developer machine / CI you need a full OCaml toolchain; the user does not.

- `opam` (2.x), then `opam init` and a switch. On macOS: `brew install opam`.
  OCaml/opam are **not** currently installed on this machine (per the task), nor
  is `ocamlfind`.
- A 5.x switch. OCaml 5.4.0 was released 2025-10-09 and the online manual
  currently shows 5.5; 64-bit native compiles to Apple Silicon. `compiler-libs`
  ships with the compiler — no extra opam package.
- For the Engine: `dune`; `ocamlfind` optional. Packages: `ocaml`, `dune`
  (`opam install dune`).
- For the Rust path (`ocaml-interop`): the Rust crate plus transitively
  `ocaml-sys` and `ocaml-boxroot-sys`, which build a C library and therefore need
  the OCaml runtime headers and a C compiler at build time. The crate exposes a
  `without-ocamlopt` feature for `ocaml-boxroot-sys`, and a `no-caml-startup`
  feature.

**Is `ocaml-interop` maintained and Apple-Silicon-ready?** Yes, modestly:

- 0.12.0 released 2025-05-16; 0.11.0 (2025-05-07) **dropped OCaml 4 and requires
  OCaml 5.x**. An "Unreleased" section adds derive macros and an inspection
  crate.
- GitHub shows ~154 stars, 23 forks, 10 open issues, last push 2025-05-27 (as of
  this research). It is not abandoned, but it is a small, single-maintainer,
  explicitly-unstable project.
- Apple Silicon: it has built on arm64 since 0.8.2 (2021, "Breakage when building
  0.8.1 on arm64"); OCaml 5's domain model is now handled via
  `OCamlRuntime::with_domain_lock`. No known arm64/macOS blocker, but it is not a
  turnkey toplevel — you still own the OCaml-side driver and the build wiring.

Given the Engine is already OCaml, the C/Rust embedding route is only relevant
if you deliberately want the runtime in a native host process. The OCaml-native route
(§1.2) needs no `ocaml-interop` at all.

---

## 6. Alternatives, and why they are worse here

- **`ocamlnat` / a native toplevel.** The manual calls it "experimental", "not
  installed along with the rest of the OCaml toolchain", and buildable only from
  a source tree (`make natruntop`). It uses a separate `Opttoploop` API; findlib
  does not work with it (forum, "Current state of ocamlnat"). Rejected: not
  production-grade.
- **Compile + `dlopen` the Model as a plugin.** Rejected by ADR §Models: needs a
  toolchain, slow rebuilds. Agreed — the toplevel is strictly better.
- **Mixed native kernel + bytecode toplevel in one process.** Not supported
  upstream. `Dynlink` in bytecode cannot load `.cmxs`, and crossloading is an
  in-progress fork (OxCaml Labs 2025; David Allsopp's fork, explicitly "not
  intended to be upstreamed"). Non-starter today. Note the architecture already
  sidesteps this: the fast kernel is Rust in another process (ADR §Boundary).
- **js_of_ocaml.** Compiles OCaml bytecode to JavaScript; the toplevel then runs
  in a JS engine (this is how `try.ocamlpro`/the OCaml Playground work). Rejected:
  you would bundle a JS engine, the DSL/kernel run in JS, and FFI becomes
  JS-specific — all to reproduce a REPL that already exists natively.
- **Wasm (`wasm_of_ocaml`, `wasocaml`).** `wasm_of_ocaml` translates bytecode to
  Wasm but targets a JS-hosted engine and needs JS glue; `wasocaml` is a
  from-scratch backend, less mature. Wasm gives isolation, but the DSL, Geometry
  tree, and kernel interface would all have to be Wasm-clean, and you would still
  need a Wasm runtime plus the toplevel compiled to Wasm. Strictly more moving
  parts than the supported bytecode toplevel.
- **A custom DSL interpreter.** Rejected by ADR §Models. Correct: it discards "real
  OCaml" (modules, pattern matching, types) and re-implements a language, while
  still needing its own sandbox.
- **OCaml 5 effects/runtime as a sandbox.** Effects are a control-flow
  mechanism (and delivery mechanism for cancellation), not a privilege boundary.
  They cannot contain `Marshal` type-unsafety, `external`, or a C-stub segfault,
  and cooperative cancellation of a runaway loop is not guaranteed. Does not
  replace process isolation.

---

## 7. What to change in ADR §Models (and what not to)

Keep as written:

- "The Modelling DSL is OCaml-embedded" — yes.
- "The Engine links the OCaml toplevel to evaluate Models as bytecode on each
  edit" — yes, and this is precisely the supported mechanism
  (`compiler-libs.toplevel` + `Toploop.execute_phrase`).
- "Users need no dune or compiler toolchain" — yes, via `-custom` and/or a
  bundled stdlib + DSL `.cma`/`.cmi`.

Add explicitly:

1. **"The Engine (or its toplevel worker) is built as bytecode (`dune (modes
   byte)`), because `compiler-libs.toplevel` is bytecode-only; native OCaml
   cannot be linked into it."** This is the single fact the current ADR omits,
   and it is a hard constraint. It is compatible with the architecture because
   geometry runs in the Rust kernel subprocess (ADR §Boundary), so no
   performance-critical OCaml needs to be native.
2. **"Models are evaluated in an isolated worker process with a time limit and a
   memory cap, pooled across edits."** Keeps a bad Model from taking down the
   Engine (same rationale as ADR §Boundary), and avoids the process-spawn cost on
   every keystroke.
3. **"Each Model is evaluated under a stable module/binding name so repeated
   edits replace rather than accumulate state; workers are recycled
   periodically."** Addresses the `toplevel_value_bindings` leak and the
   snapshot/backtrack requirement.

Open items worth a spike before the ADR is final:

- Measure per-edit latency for a realistic Model on a warm worker; confirm
  "tens of ms".
- Prove the `-custom`/bundle + signing story end-to-end on this Mac (the user
  machine has no OCaml, which is exactly the shipping target).
- Confirm the `Btype.snapshot`/`backtrack` wrapping around `execute_phrase` is
  sufficient to recover cleanly from arbitrary type errors in the editor.

---

## Sources

Primary (OCaml source/manual/docs):

- Toplevel module interface — `Toploop.execute_phrase`, `prepare`,
  `initialize_toplevel_env`, `parse_toplevel_phrase`:
  <https://github.com/ocaml/ocaml/blob/5.3/toplevel/toploop.mli>
- Toplevel implementation — `prepare`, `loop`, `run_script`:
  <https://github.com/ocaml/ocaml/blob/5.3/toplevel/toploop.ml>
- Bytecode driver — `Toploop.prepare`/`loop` init sequence:
  <https://github.com/ocaml/ocaml/blob/5.3/toplevel/byte/topmain.ml>
- `execute_phrase`, `load_lambda`, exception/symbol-table restoration:
  <https://github.com/ocaml/ocaml/blob/5.3/toplevel/byte/topeval.ml>
- `Topeval.init` / `Symtable.init_toplevel`, `toplevel_env`:
  <https://github.com/ocaml/ocaml/blob/5.3/toplevel/topcommon.ml>
- Manual ch. 14, The toplevel system (`ocamlmktop`, `-custom`, native toplevel
  experimental): <https://ocaml.org/manual/toplevel.html>
- Manual ch. 15, The runtime (`OCAMLLIB`, `CAML_LD_LIBRARY_PATH`, `ld.conf`,
  `OCAMLRUNPARAM`): <https://ocaml.org/manual/5.3/runtime.html>
- Manual ch. 22, Interfacing C with OCaml (`caml_startup`, `caml_callback`,
  custom runtime): <https://ocaml.org/manual/5.3/intfc.html>
- Manual, native-code compilation ("Native-code object files produced by
  `ocamlopt` cannot be loaded in the toplevel system `ocaml`"):
  <https://ocaml.org/manual/5.3/native.html>
- `Dynlink` (bytecode vs native plugins): <https://ocaml.org/manual/5.1/api/Dynlink.html>
- `ocaml-interop` README, changelog, repo metadata:
  <https://github.com/tizoc/ocaml-interop> ·
  <https://raw.githubusercontent.com/tizoc/ocaml-interop/master/CHANGELOG.md> ·
  <https://api.github.com/repos/tizoc/ocaml-interop>

Community threads (practical, not normative):

- Embedding the OCaml bytecode compiler in C (2025), `-output-obj` recipe:
  <https://discuss.ocaml.org/t/embedding-the-ocaml-bytecode-compiler-in-c/16814>
- "How can I Toploop inside a script?" (2024) — bytecode-only,
  `initialize_toplevel_env`:
  <https://discuss.ocaml.org/t/how-can-i-toploop-inside-a-script/15175>
- "Embedding a toplevel" (2024) — "`toplevel_env` … `execute_phrase` mutates, so
  no extra work needs to be done to preserve the state":
  <https://discuss.ocaml.org/t/embedding-a-toplevel/14793>
- "Distribute ocaml binary and cma files" (2021) — `ocamlmktop -custom`, ship
  `.cmi`, `Persistent_env.Persistent_signature.load` embedding trick:
  <https://discuss.ocaml.org/t/distribute-ocaml-binary-and-cma-files/8294>
- "Mixing bytecode and native" (2022) — call-convention and re-entrancy issues:
  <https://discuss.ocaml.org/t/mixing-bytecode-and-native/9171>
- "Native toplevel linked with native libraries" (2021) — bytecode libs only:
  <https://discuss.ocaml.org/t/native-toplevel-linked-with-native-libraries/8376>
- "Current state of ocamlnat" (2020) — experimental, findlib incompatible:
  <https://discuss.ocaml.org/t/current-state-of-ocamlnat/5763>
- Secure OCaml Sandbox (PlaidCTF 2021) — `input_value` type-unsafety defeats a
  blacklist sandbox: <https://eternal.red/2021/secure-ocaml-sandbox/>
- Crossloading native/bytecode (unfinished upstream work):
  <https://anil.recoil.org/ideas/ocaml-bytecode-native-ffi> ·
  <https://www.dra27.uk/blog/platform/2025/09/17/late-to-the-party.html>
- js_of_ocaml / wasm_of_ocaml:
  <https://discuss.ocaml.org/t/ann-js-of-ocaml-6-0-1-wasm-of-ocaml/16160> ·
  <https://dune.readthedocs.io/en/stable/wasmoo.html> ·
  <https://ocaml.org/tools/wasm-target>
- OCaml 5.4 release (Apple Silicon, 2025-10-09):
  <https://ocaml.org/releases/5.4.0> ·
  <https://tarides.com/blog/2025-10-10-ocaml-5-4-release-new-features-fixes-and-more/>
- Install opam/OCaml: <https://ocaml.org/docs/installing-ocaml>
