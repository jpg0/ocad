# Console

The Shell keeps a session-long, structured record of what the pipeline said —
`ECHO` output, importer warnings and errors for `.scad` documents, and
diagnostics plus fidelity status for `.ocad` Models — while the status line keeps
the glanceable summary.

## Why

The pipeline talks and the Shell does not listen. The OpenSCAD front-end writes
`ECHO` output to stderr (`crates/scad-import/src/builtins.rs:141`) and importer
warnings to stderr (`crates/scad-import/src/main.rs:99-100`). `ScadImporter.run`
(`shell/Sources/OpenVCADKit/ScadImport.swift:42-74`) reads stderr only to build a
message on non-zero exit (`:67-71`) and discards it on success, so every `ECHO`
line — and every tessellation-deviation warning ADR-0009 added — is invisible in
the app. A `.scad` that asks for a faceted cylinder can warn that the shape it
gets is not the shape it asked for and the user sees a correct-looking render
with nothing said. The Engine's own stderr is discarded by construction
(`shell/Sources/OpenVCADKit/Engine.swift:77`) and the Kernel's is read only to
build a failure message (`Kernel.swift:73-77`).

The only diagnostics surface is the status line. `present(_:ms:for:)`
(`shell/Sources/OpenVCADShell/AppDelegate.swift:558-570`) writes
`"%.0f ms · %d triangles · <fidelity>"` plus the degradations and the backend,
and turns orange when the render is not analytic or has degradations;
`present(error:for:)` (`:580-584`) turns it red with one flattened string. It is
one line, overwritten by the next debounced render: it can say the last render
was degraded, but not what the ten before it said, and nothing at all about a
document you have since switched away from.

A console that accumulates is what makes a warning actionable. The status line
still carries the summary, so ADR-0011's rule that fidelity be surfaced rather
than swallowed stays satisfied; the console is what makes it a record.

## Behaviour

### One entry

A console entry is **one thing that happened**, and it is structured. It has:

- `severity` — `error`, `warning` or `info`.
- `source` — `frontEnd` (the OpenSCAD front-end), `engine`, `kernel` or `shell`.
- `position` — an optional `line`/`col`, both 1-based, with `col` counted in
  Unicode scalar values. Absent is `null`, never a sentinel line number.
- `message` — the producer's own text, with the prefixes the structured fields
  now carry removed: no `scad-import: `, no `warning: `, no `ECHO: `, and no
  `line N, column M: ` (the `Diag` message is already clean — `diag.rs:24-29`).
- `documentName` — the name of the Document the entry happened for, captured at
  append time.
- `sequence` — a monotonic number, so the record's order is stable.

Entries are never plain text. The AppKit pane renders each entry as one row; the
Kit holds the fields.

### One severity vocabulary, two axes

Kernel degradations and importer warnings share **one** severity vocabulary;
they differ in `source`, not in kind. The mapping is fixed:

| what happened | severity | source |
|---|---|---|
| `ECHO` output | `info` | `frontEnd` |
| importer warning (`$fn` deviation, ignored named argument, `undef` read) | `warning` | `frontEnd` |
| importer error (a `Diag` that aborted the import) | `error` | `frontEnd` |
| Engine diagnostic (parse, typecheck, eval, flatten, timeout, crash) | `error` | `engine` |
| Kernel degradation with `wrong_geometry == false` | `warning` | `kernel` |
| Kernel degradation with `wrong_geometry == true` | `error` | `kernel` |
| a render that is not analytic but lists no degradation | `warning` | `kernel` |
| startup failure (Engine or Kernel not built, Engine would not start) | `error` | `shell` |
| Kernel backend change (View ▸ Kernel) | `info` | `shell` |

`wrong_geometry` escalating to `error` is deliberate: `Degradation` already
carries the field (`shell/Sources/OpenVCADKit/Kernel.swift:26-35`) and
`Pipeline` currently drops it when flattening to messages
(`shell/Sources/OpenVCADKit/Pipeline.swift:74`). A degradation that says the
geometry is *wrong* is not the same event as a Mesh that is merely coarser, and
the console must not flatten the two together. `Degradation` also carries `op`
and `node` (`crates/kernel-host/src/kernel.rs:46-53`), which the Swift struct
does not decode today; the console keeps the message and the two flags it has,
and adding `op`/`node` is a separate change.

A non-analytic render with an empty `degradations` list is representable — `fidelity`
and `degradations` are separate fields of the Kernel's summary
(`crates/kernel-host/src/main.rs:56-68`), and `Fidelity` has `TriangleSoup` and
`MeshOnly` variants beside `Analytic` (`crates/kernel-host/src/kernel.rs:18-44`)
— so the console must carry an entry that names the fidelity alone rather than
assuming a degradation always names the loss. That is the honest record of the
gap ADR-0005's "names the degradation" leaves when the Kernel names nothing.
(`Fidelity::Empty` is not reachable through the summary: the Kernel bails on an
empty Mesh before it prints one, `crates/kernel-host/src/main.rs:49-51`.)

### What gets an entry

- A **successful** render of either language appends nothing. The status line is
  the in-place summary, and the debounce (`AppDelegate.swift:542-556`) would
  otherwise turn the console into a keystroke log.
- A `.scad` render appends one `info` entry per `ECHO` line, one `warning` entry
  per importer warning, and — if the import fails — one `error` entry.
- An `.ocad` render appends one entry per degradation, or one `warning` naming
  the fidelity when it is not analytic and nothing was named, or one `error`
  entry when the Engine returned a diagnostic.
- Pipeline startup failures append an `error` entry, source `shell`
  (`AppDelegate.swift:504-525`).
- A Kernel backend change appends an `info` entry naming the backend, so a
  change in fidelity in the same record has a visible cause
  (`AppDelegate.swift:1075-1080`).
- Convert to OpenVCAD (`AppDelegate.swift:643-670`) runs the front-end, so its
  `ECHO` lines, warnings and any error append too, tagged with the `.scad`
  Document they came from. The existing alert on failure stays
  (`:667`, via `report`, `:834-843`).

Save, export, undo and the unsaved-changes prompts do not append: the status
line reports them and they are not document diagnostics.

### Capture, and not blocking a render

`scad-import`'s stderr is a subprocess stream, so it is captured as a stream and
split by newline; one line is one entry. The protocol is specified in
`error-markers.md` and repeated here because the console is its consumer:
`scad-import` gains `--diagnostics json`, and with that flag its **stderr**
carries one JSON object per line —

```
{"kind":"echo","phase":null,"line":7,"col":5,"message":"hi"}
{"kind":"warning","phase":null,"line":4,"col":9,"message":"cylinder() resolves to 8 facets from `$fn`=8, ..."}
{"kind":"error","phase":"parse","line":3,"col":5,"message":"expected `)`, found `;`"}
```

— while **stdout** stays exactly the Geometry-tree request. Without the flag the
CLI behaves exactly as it does today (`main.rs:73`, `:99-101`, `:140-142`), so
the standalone CLI and `crates/scad-import/README.md:35-36` stay true. The exit
status is unchanged: zero on success, non-zero on failure.

Capture rules:

- The Shell must read stdout and stderr **concurrently**. Today
  `ScadImport.run` reads stdout to end-of-file and then stderr to end-of-file
  (`ScadImport.swift:64-65`), which deadlocks as soon as the child fills the
  stderr pipe while stdout is still open — reachable with `ECHO` in a loop, and a
  reason to fix the reader rather than only add a parser. The requirement is one
  reader per pipe, joined before `waitUntilExit`.
- A render already runs off the main thread on `renderQueue`
  (`AppDelegate.swift:546-555`), so capture must not touch the main thread;
  entries are appended on the main queue when the result is presented.
- A render whose result is discarded because the Document is no longer active
  (`AppDelegate.swift:559`, `:581`) appends nothing. The console records what
  the Shell reported, not what it threw away.
- Per render the capture is capped at 1000 entries and 256 KiB of message text;
  when the cap is hit the reader keeps draining and discarding the pipe (so the
  child never blocks) and one final `info` entry says the output was truncated.
  A malicious or accidental `ECHO` loop must not grow the record without bound.

### Order

Entries appear in the order the front-end emitted them, and the console does not
re-sort. This is worth stating because the order is not evaluation order:
`ECHO` is printed live as evaluation proceeds (`builtins.rs:141`) while warnings
are collected in `Imported::warnings` and printed in a batch after the import
finishes (`eval.rs:18`, `main.rs:99-101`). Every warning in a file therefore
appears after every `ECHO` in it. Making that interleave would mean warning
collection at the point of emission, which is not this feature.

### Before the first render, and when a render fails

- Before the first render the console is empty and draws a single dim
  placeholder line ("No output yet."). The status line keeps `booting…`
  (`AppDelegate.swift:442`).
- A failed render **appends** one `error` entry; it does not replace the record.
  The status line still goes red with the flattened error
  (`AppDelegate.swift:580-584`) and the viewport keeps the last good Mesh — a
  failed render calls neither `show` nor clears `content`, so the previous Mesh
  stays on screen. The console does not clear the viewport and the viewport does
  not clear the console.

### Scope of the record: tabs, closing, language

- There is **one console per window** — the session's record — not one per tab.
  Entries carry the Document they came from; switching tabs does not switch the
  console.
- Closing a tab (`AppDelegate.swift:763-785`) does not remove its entries. The
  record is of the session; the entry keeps the name the Document had when it
  was appended, so a later Save As does not rewrite history. Closing the last
  tab closes the window (`:780-781`), which ends the session.
- A Document's language **cannot change**: `Document.language` is a `let` fixed
  at creation (`shell/Sources/OpenVCADShell/Documents.swift:5`) by the New
  command or by extension (`DocumentLanguage.of`, `DocumentLanguage.swift:23-26`),
  and Convert to OpenVCAD opens a *new* tab rather than retyping the open one
  (`AppDelegate.swift:661-662`). So nothing ever migrates between the `.scad`
  vocabulary and the `.ocad` vocabulary, and a converted Model's tab starts with
  an empty record of its own.
- Clear (View ▸ Clear Console, ⌘K) empties the whole record, including entries
  for closed Documents. It does not touch the editor's error markers
  (`error-markers.md`), which are cleared by a successful render.

### The status line is unchanged

The status line keeps every string and every colour it has today, including the
orange-when-degraded rule of ADR-0011 (`AppDelegate.swift:558-570`). The console
is additive: it is where an entry survives the next keystroke.

## Where it lives

Per ADR-0011 this is Kit logic with thin AppKit wiring.

`OpenVCADKit`:

- `ConsoleEntry` (severity, source, optional position, message, document name,
  sequence) and the severity/source enums.
- `Console` — the ordered list, `append`, `clear`, the per-render cap and the
  truncation entry.
- The `--diagnostics json` line decoder, and the mapping from a `Render` plus a
  thrown error to entries, including the `wrong_geometry` escalation and the
  fidelity-with-no-degradation case.
- The `Pipeline`/`ScadImporter` changes that carry diagnostics out of the
  subprocess instead of dropping stderr on success
  (`ScadImport.swift:64-74`, `Pipeline.swift:44-76`).

`OpenVCADShell`:

- The pane: a scroll view of one row per entry, with severity colouring. It is
  visible by default — a warning nobody sees is the bug this exists to fix — and
  the toggle's state is not persisted, since neither is the record.
- The View menu items — `Console` (a checkbox item like `Show Axes`,
  `AppDelegate.swift:319-332`) and `Clear Console` (⌘K) — and the wiring that
  appends on the main queue.
- Nothing else: no formatting decisions, no severity logic.

## Not in this feature

- **No `echo` in the Modelling DSL.** Adding one is out of scope by decision; a
  Model's console entries are diagnostics and status only.
- **No console for a dropped render.** A render that finishes after the user has
  switched away appends nothing, because nothing was reported.
- **No persistence.** The console lives for the session and is not saved; the
  Shell's only persisted state stays the recents list (`RecentFiles`, ADR-0012).
- **No total-history cap and no paging.** Growth is bounded only per render.
- **No filtering, searching, severity toggles or per-tab consoles.**
- **Warnings collected before a failed import are not shown.** `import()` returns
  only a `Diag` on failure (`crates/scad-import/src/lib.rs:22-25`), so
  `Imported::warnings` is dropped when evaluation aborts, and
  `main.rs:98-101` never reaches its warning loop. The console therefore shows
  the error alone, plus any `ECHO` lines emitted before it. Fixing this means an
  error type that carries the warnings.
- **The Kernel's and the Engine's stderr are not console sources.** The Kernel's
  is read only to build a failure message (`Kernel.swift:73-77`) and the
  Engine's is `/dev/null` (`Engine.swift:77`). Making the Engine's stderr a
  source is a change to the Engine's process wiring, not to this feature.
- **No structured importer warnings.** ADR-0009 records the follow-up: the
  warning is a plain `String` on `Imported::warnings` (`eval.rs:18`), so a
  fidelity loss cannot be told from a problem in machine-readable form. The
  console treats every importer warning as `warning` and shows its text; the
  structured distinction is not here.
- **No save/export/undo entries.**

## Validation

Headless, in `shell/Tests/OpenVCADKitTests/` against the real binaries, and in
`crates/scad-import/tests/`:

- `crates/scad-import/tests/diagnostics_json.rs`: `--diagnostics json` on a
  source with an `ECHO`, a `$fn` deviation and a parse error emits one NDJSON
  object per event with the right `kind`, `phase`, `line` and `col`; the
  **stdout** of the same invocation is byte-identical to the run without the
  flag; the exit status is unchanged.
- `ConsoleTests.swift`: a `.scad` render containing `echo` yields an `info`
  entry whose message matches and whose position is the `echo` call; a `.scad`
  with `text("hi")` throws and yields exactly one `error` entry with a position
  (and the `Pipeline` error still carries the same text); a `.scad` with `$fn`
  set on a `cylinder` yields a `warning` entry with a position; an analytic
  `.ocad` render appends nothing; a degraded `.ocad` render appends one entry
  per degradation, and one at `error` severity when `wrong_geometry` is set;
  two renders accumulate and `clear()` empties.
- `DiagnosticStreamTests.swift`: the decoder drops a truncated final line,
  turns a malformed line into an `info` entry carrying the raw text rather than
  throwing, and caps a large `ECHO` burst with the truncation entry; a render
  still succeeds when the front-end writes more than 64 KiB to stderr (the
  deadlock regression, `ScadImport.swift:64-65`).

Human, at the screen:

- The pane is readable in the dark editor, and severity colouring is
  distinguishable.
- `ECHO` from a `.scad` appears as it is typed, after the debounce.
- View ▸ Console toggles the pane; ⌘K clears it and the record does not come
  back.
- A degraded Model shows an orange status line and a `warning` entry that names
  the same degradation.
