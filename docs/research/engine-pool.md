# Engine pool — the warm edit loop and its sandbox

**Question.** The one-shot Engine re-initializes the toplevel on every run, and
the research said the embedded toplevel has *no in-language sandbox* (`Sys.command`,
the filesystem and `Marshal` are all reachable). ADR §Models needs a warm edit loop
that is both fast and safe enough to run a stranger's Model.

**Short answer.** Built and verified. A warm `worker` loads the DSL once and
re-evaluates Models in ~3 ms; a `serve` supervisor runs workers in isolated
processes under OS limits, kills and replaces any worker that hangs or dies, and
recycles workers to bound the toplevel's binding leak.

```
Model source --(framed)--> serve (pool supervisor)  --(framed)--> worker (warm Toploop)
                             |  ulimit caps                                |  self-timeout
                             |  wall-clock backstop, kill -9               |  Btype.snapshot rollback
                             <-- OK request JSON | ERR diagnostic JSON ----
```

## Results

`engine/scripts/pool_smoke.py` (9 checks, all pass):

| check | result |
|---|---|
| valid edit | `OK` + the Geometry-tree request |
| invalid primitive | `ERR` phase `eval` |
| malformed source | `ERR` phase `parse` |
| runaway Model (type-checks, never returns) | `ERR` phase `timeout` |
| pool after a timeout | recovers (hung worker killed, replaced) |
| 20 warm edits | **3.1 ms each** (one-shot was ~40 ms) |
| clean shutdown | exit 0 |

## Design

- **Warm worker** (`bin/worker.ml`): loads `openvcad.cma` once, then loops on
  framed edit requests. Warm reuse is the whole point: the toplevel
  initialization is paid once per worker, not once per edit.
- **Pool supervisor** (`bin/serve.ml`): spawns workers, distributes edits
  round-robin, and never trusts a worker.
- **Framing** (`bin/protocol.ml`): a header line and a byte count, then exactly
  that many bytes. Binary-safe and dependency-free (no JSON parser in OCaml):
  `EVAL <id> <deadline_ms> [<deg>] <len>\n<source>` → `OK|ERR <id> <len>\n<json>`
  (`<deg>` is the per-request tessellation tolerance; omitted = preview default).
- **Failure is data** (`bin/host.ml`): a failed edit returns a diagnostic
  `{ok:false, phase, message}` — phases `parse`, `typecheck`, `eval`, `flatten`,
  `timeout`. Each edit runs inside `Btype.snapshot`/`backtrack`, so a bad edit is
  rolled back and cannot corrupt the warm environment.

## The sandbox, honestly

What is enforced today:

- **Process isolation.** Every Model runs in its own process; a crash, a
  `Sys.command`, or an `exit` cannot take down the pool.
- **OS caps** via `ulimit` at spawn: CPU seconds (`-t`) and file size (`-f`).
  Not `-u` (`RLIMIT_NPROC`): that limit is per-user, so capping it makes `fork`
  fail in an ordinary busy session — a fork-bomb defence that breaks the pool.
- **Self-timeout.** Each edit arms a one-shot `ITIMER_REAL`; `SIGALRM` raises an
  exception the evaluator catches, so a runaway Model is stopped in the worker.
- **Wall-clock backstop.** The supervisor `select`s on the worker with a
  deadline and `kill -9`s + replaces a worker that does not answer.

What is **not** enforced, and must be said plainly:

- **Memory.** macOS has no settable address-space limit and OCaml's `Unix` has no
  `setrlimit`, so a Model can allocate until the machine swaps. The next step is
  a small C stub for `setrlimit(RLIMIT_AS)` or a `sandbox-exec`/Seatbelt profile.
- **Capability.** `ulimit` bounds resources, not *abilities*: a Model can still
  read `$HOME`, open sockets, and `exec` anything. Process isolation limits the
  blast radius; it does not sandbox capabilities. A Seatbelt profile
  (`sandbox-exec`) is the path to have-denied-by-default — deferred.
- **Concurrency.** The pool is synchronous round-robin: one edit at a time. Fine
  for a single editor; a cancel-in-flight ("keystroke superseded") path is future
  work.

## Also learned

- The reply header must carry the **byte length**; omitting it desynchronises
  the stream in a way that looks like a hang. (First version of `serve` did this.)
- A Model that *type-checks* but never returns is the case that needs the
  timeout: a type-incorrect one fails fast at `typecheck`, but
  `let rec g (u:unit) : shape = g u in g ()` gets past typing and loops.
- **The toplevel swallows exceptions from user code.** `execute_phrase` catches
  them, prints them and returns `false` — so a `Timeout` raised by the signal
  handler never reaches a `with Timeout` handler, and it first surfaced as phase
  `eval` leaking `Host.Timeout`. The handler now also sets a flag that
  `eval_model` checks, which is why the two timeout paths (worker self-timeout,
  supervisor backstop) agree. Found by running the pool smoke repeatedly; it was
  ~50% flaky, not deterministic.
- Recycling after a bounded number of edits (`max-evals`) is cheap insurance:
  `toplevel_value_bindings` grows by one entry per definition, forever.
