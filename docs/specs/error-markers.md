# Error markers

A `.scad` error is marked in the editor at the position the front-end reported —
a tint on the line and on the character, the message as a tooltip — and
View ▸ Jump to Error takes the caret there, because the position arrives as
`line`/`col` fields rather than as text the Shell has to parse.

## Why

The OpenSCAD front-end knows exactly where a problem is. `ast::Pos { line, col }`
(`crates/scad-import/src/ast.rs:1-5`) rides every token, statement and
expression, and `diag::Diag { phase, pos, message }`
(`crates/scad-import/src/diag.rs:24-29`) carries it out of parse and evaluation,
with `Display` rendering `"{phase} error at line {line}, column {col}: {message}"`
(`:49-53`). ADR-0013 makes positions part of the contract: everything outside the
declared subset is refused *by name with a source position*.

None of that reaches the Shell as data. The CLI flattens the `Diag` to a string
(`crates/scad-import/src/main.rs:98`, `:140-142`) and prefixes it
(`:73`); `ScadImporter.run` throws the whole string
(`shell/Sources/OpenVCADKit/ScadImport.swift:67-71`); `Pipeline` wraps it as
`OpenVCADError.openSCAD(message:)` (`shell/Sources/OpenVCADKit/Pipeline.swift:20-21`);
`present(error:for:)` puts it in the status line
(`shell/Sources/OpenVCADShell/AppDelegate.swift:580-584`).

So today the position **is** visible — as text, in one red line at the bottom of
the window, replaced by the next keystroke — and never as a value the editor can
act on. The user reads "line 37, column 9" and finds it by hand. The fix is not
to parse that string back out; it is to stop flattening it in the first place.

## Behaviour

### Scope: `.scad` only

Markers are for OpenSCAD documents. `.ocad` is excluded, and not by oversight —
see *Why `.ocad` is not marked* below for what it would take. A `.scad` error
with no position gets a console entry and no marker.

### The protocol change

Today, on stderr, one text line per event:

```
ECHO: hi
scad-import: warning: line 4, column 9: cylinder() resolves to 8 facets from `$fn`=8, ...
scad-import: parse error at line 3, column 5: expected `)`, found `;`
```

The `ECHO` prefix is literal (`crates/scad-import/src/builtins.rs:141`); warnings
are printed by the CLI's loop (`main.rs:99-100`) and already carry a position
because the callers bake it into the message (`crates/scad-import/src/facets.rs:95-103`,
`eval.rs:661`); the error is the `Diag`'s `Display` behind a `scad-import: `
prefix (`main.rs:73`, `:140-142`). Line and column exist only inside that prose.

**Required:** `scad-import` gains `--diagnostics json`. With the flag, stderr
carries one JSON object per line — newline-delimited JSON, one line per event,
never a pretty-printed object — and each object is:

```json
{"kind":"error","phase":"parse","line":3,"col":5,"message":"expected `)`, found `;`"}
{"kind":"warning","phase":null,"line":4,"col":9,"message":"cylinder() resolves to 8 facets from `$fn`=8, ..."}
{"kind":"echo","phase":null,"line":7,"col":5,"message":"hi"}
```

- `kind` is `error`, `warning` or `echo`.
- `phase` is `parse` or `eval` for an error (the two variants of `Phase`,
  `diag.rs:3-16`), and `null` for a warning or an echo.
- `line` and `col` are 1-based integers, or `null` when the producer has no
  position. `col` counts **Unicode scalar values**, matching the front-end's
  `src.chars()` indexing (`crates/scad-import/src/lexer.rs:93-103`) — not UTF-16
  units and not grapheme clusters.
- `message` is the producer's own text with the position prefix and the severity
  prefix removed. For an error that is already `Diag.message`; for a warning it
  is the message with `"{pos}: "` stripped, which is why warnings must become
  structured too (below); for an echo it is the joined arguments, without
  `ECHO: `.
- stdout is **untouched** — still exactly the Geometry-tree request — and the
  exit status is unchanged (zero on success, non-zero on failure). The render
  path (`--to json` piped to the Kernel) and the STL path must not move a byte.

Without the flag, stderr stays exactly as it is today, so the CLI, its README
(`crates/scad-import/README.md:35-36`) and any script keep working.

Two consequences the front-end has to accept:

- **Warnings need a position to emit one.** `Evaluator::warn` takes only a
  `String` (`crates/scad-import/src/eval.rs:819-823`) and every caller formats
  `"{pos}: "` into the message itself (`facets.rs:95-103`, `eval.rs:661`). To
  emit `line`/`col` as fields, `warn` takes a `Pos` and the callers stop
  prefixing. The text is otherwise unchanged, so the human-readable output is
  the same string reassembled.
- **`ECHO` needs one too, and has it.** The `echo` arm has `pos` in scope
  (`builtins.rs:134-143`) and does not print it today. It must.

The Shell must never regex a position out of a message. The structured fields
are the only source of a marker.

### One marker, and what it is

- A marker is exactly one character: the character at (`line`, `col`), with the
  message attached as its tooltip. `Pos` carries a start and nothing else — no
  end, no length (`ast.rs:1-5`) — and `Diag` carries no span (`diag.rs:24-29`),
  so there is no honest way to mark a range yet. A one-character caret is what
  the position actually supports.
- One marker per failed render, because there is one error per render:
  `import()` returns a single `Diag` (`crates/scad-import/src/lib.rs:22-25`),
  parsing stops at the first error (`crates/scad-import/src/parser.rs:5-10`) and
  evaluation short-circuits on the first `Err`.
- The marker stores `line`/`col`, **not** a character range. The range is derived
  from the current buffer every time the marker is drawn, so it can never address
  a stale range after an edit.

### Rendering in a plain text view with no gutter

The editor is a plain `NSTextView` in an `NSScrollView` with no ruler and no
line numbers (`shell/Sources/OpenVCADShell/Documents.swift:21-41`), so there is
no margin to put a mark in and nothing to hang one off. The marker is drawn in
the text:

- a faint tint over the whole of the error's line, so the eye finds it while
  scrolling;
- a stronger tint over the single character at the position;
- the error's message as a tooltip on that character.

Both tints are `NSLayoutManager` **temporary** attributes, not `textStorage`
attributes. Syntax highlighting rewrites every attribute of the whole buffer on
every keystroke (`AppDelegate.swift:532-534`, `SyntaxHighlighting.swift:55-60`),
so a mark kept in the `textStorage` is erased the moment the user types. A mark
the Shell owns belongs in the layout manager's temporary layer, which the
highlighter never touches, and the Shell re-applies it whenever the marker
changes or the buffer is edited. The tooltip is likewise not a `.toolTip`
attribute on the `textStorage` — for the same reason — but the existing
`EditorTextView` subclass's tooltip hook (`Documents.swift:65-68`).

The mapping from (`line`, `col`) to a range walks the buffer by Unicode scalar
value, matching the front-end's `chars()` indexing (`lexer.rs:93-103`), and only
then converts to the UTF-16 `NSRange` AppKit wants. The editor's lexers work
directly in UTF-16 (`ScadLexer.swift:18-29`), so the marker mapper is a
different walk; a buffer containing a multi-byte scalar must not shift the mark.

### Several errors, and which one Jump to Error visits

Only one error exists per render today, so a jump has one destination: the
**most recent failed render** for the active Document. A failed render replaces
the marker rather than adding to it, so there is never more than one. The rule
is stated for the day a render reports several, so the behaviour does not have
to be invented then:

- markers are ordered in source order — lowest `line`, then lowest `col`;
- Jump to Error (View ▸ Jump to Error, ⌘J) visits the first of them;
- each further press visits the next, wrapping at the end.

The console is a different surface with a different reach. It can hold several
errors, from successive renders, and clicking an error or warning **row** jumps
to that entry's stored position — which may be from an older render, and may be
stale. A row whose entry has no position is inert; a row whose Document has been
closed is inert.

### Persistence

- A marker **persists** across edits and across further failed renders, where a
  new failure replaces it. Keeping it while the user types the fix is the point:
  the marker is most useful in the seconds after the failure, which is exactly
  when the buffer no longer matches the render that produced it.
- A marker **clears on the next successful render**. Success is the only thing
  that retires it.
- Clear Console (⌘K) does not clear markers; it empties the record
  (`console.md`).

### A position past the end of the buffer

The buffer may have been edited since the render that produced the marker — and
the render itself is computed from a snapshot of `doc.source` on a background
queue (`AppDelegate.swift:546-555`), so the buffer can change before the result
is even presented. Two cases, handled differently:

- **The line still exists.** The marker clamps to the last character of that
  line. The line is the part of the position that matters, and pointing at the
  end of it is honest about the column having moved.
- **The line does not exist any more.** Nothing is drawn: there is no honest
  place to point. The console entry keeps its original `line`/`col` text, and
  Jump to Error moves the caret to the end of the buffer rather than inventing a
  line.

Neither case may crash, throw, or silently move the error to a *different*
line's position as if the front-end had said so.

### A position that is absent

`line`/`col` of `null` — or the front-end's own `Pos::default()` sentinel of
`0, 0` (`ast.rs:1-5`), which is not a real position because the lexer starts at
line 1, column 1 (`lexer.rs:95-96`) and the parser falls back to the default
when it has no token (`parser.rs:35-41`) — means **no marker**. The console entry
is still appended at its severity, with no position shown, and Jump to Error is
not offered for it. Today the only absent position on the error path is a read
failure in `import_file` (`lib.rs:29-34`), which the Shell cannot reach because
it pipes the buffer on stdin (`ScadImport.swift:36-40`); the rule exists so the
sentinel never becomes a marker at line 0.

### Jump to Error

- The caret is placed at the marker's character, the character is selected, and
  the range is scrolled into view.
- Jump to Error acts on the active Document. An entry whose Document is open but
  not active is selected first, then jumped to — that is the console row's
  behaviour; the menu command stays on the active Document.
- The command is a no-op when there is no marker.

### Why `.ocad` is not marked

There is no bespoke AST to project a position from. A Model is parsed by OCaml's
own toplevel parser (`engine/bin/host.ml:12-21`,
`Toploop.parse_toplevel_phrase`), so the Shell's position type has nothing on
the other side of the boundary.

What exists today, and what is missing:

- **Parse errors** carry an `OCaml Location.t` — `Syntaxerr.location_of_error`
  (`host.ml:74-77`) — but only `loc_start.pos_lnum` is kept, and it is written
  into a text buffer, not a field.
- **Typecheck errors** carry a location too, and it is formatted into the same
  text buffer by `Location.report_exception` (`host.ml:79-82`).
- **Evaluation and flattening errors carry no position at all.** The diagnostic
  JSON has only `phase` and `message` (`host.ml:38-40`), and the Shell's
  `Diagnostic` decodes only those two
  (`shell/Sources/OpenVCADKit/Engine.swift:48-51`). A runtime `invalid_arg`
  raised inside the DSL has no location to report, and the phase names — `parse`,
  `eval`, `flatten`, `typecheck`, `error`, `timeout`, `crash` — say only which
  stage failed.

To mark a `.ocad` you would need all three of:

1. The Engine's diagnostic JSON to carry optional `line`/`col` fields — a
   protocol change at `host.ml:38-40` and in `Engine.swift:48-51`, and therefore
   in `Pipeline.swift:51-58`.
2. Parse and typecheck to project `loc_start` into them, remembering that the
   evaluated source is the user's buffer wrapped in a one-line prefix
   (`host.ml:64`, `"let __model = let open Openvcad in (%s)"`) and suffixed with
   `"\n;;\n"` (`host.ml:13`). Line numbers therefore coincide with the buffer's,
   but **columns on the first line are shifted by the length of that prefix** —
   a marker for an error on line 1 would sit to the right of where the user is
   looking unless the shift is subtracted.
3. Eval-phase exceptions to have a location at all, which means either recording
   backtraces in the worker (`Printexc.record_backtrace`) and mapping them back
   onto the buffer, or having the Modelling DSL raise located errors — the DSL
   has no such mechanism today.

Until then `.ocad` errors keep the status-line treatment and a console entry
with no position, and this is a named exclusion rather than a gap in the
implementation.

## Where it lives

Per ADR-0011, the logic is in `OpenVCADKit` and the drawing is AppKit.

`OpenVCADKit`:

- `SourcePosition` (`line`, `col`) and the decode of the `--diagnostics json`
  fields, shared with the console (`console.md`).
- `Marker` — position, message, severity — and the rule that the current marker
  comes from the most recent failed render and clears on the next success.
- `SourcePosition.range(in:)`: the scalar-counted, clamped mapping to a UTF-16
  `NSRange`, including the two past-the-end cases and the absent-position case.
  This is pure Foundation over a `String`, so it is covered by `swift test`.

`OpenVCADShell`:

- Applying the two temporary attributes and the tooltip, and re-applying them
  when the buffer or the marker changes.
- View ▸ Jump to Error, and the console row's jump.
- Nothing else: no position arithmetic in the AppKit layer.

## Not in this feature

- **`.ocad` markers.** Excluded above, with what it would take.
- **Markers for warnings.** A warning gets a console entry; only an error marks
  the buffer. A file that warns in twelve places must not litter the editor.
- **Spans.** A marker is one character. `Pos` has no end (`ast.rs:1-5`), and
  inventing one by scanning the text would be guessing.
- **A gutter or line numbers.** The marker lives in the text; the editor stays a
  plain text view (`Documents.swift:21-41`).
- **Squiggles or underlines.** A background tint, chosen because it does not
  fight the lexer's foreground colours.
- **Live re-validation while typing.** Positions come from renders only; the
  editor does not re-run the front-end to move a marker.
- **Several markers at once.** One error per render today; the ordering rule is
  stated for the future, not implemented speculatively.
- **Multi-file positions.** `include`/`use` resolve other files
  (`crates/scad-import/src/eval.rs:790-817`) but a `Diag`'s `Pos` has no file
  field, so an error inside an included file is marked at the `include`
  statement in the buffer, or wherever the position happens to land. Naming the
  file is a change to `Pos` and to the protocol.

## Validation

Headless, in `shell/Tests/OpenVCADKitTests/` against the real binaries, plus the
front-end's own tests:

- `crates/scad-import/tests/diagnostics_json.rs`: a parse error emits
  `{"kind":"error","phase":"parse","line":N,"col":M,...}` with the position of
  the offending token, and an eval error (`assert(false, "boom")`) emits
  `"phase":"eval"` with a position; a `$fn` deviation warning and an `echo` each
  emit their own position; stdout is byte-identical to the unflagged run.
- `MarkerTests.swift`: a position of line 1, column 1 maps to the buffer's first
  character; a tab and a multi-byte scalar before the position do not shift it;
  a position whose line exists but whose column is past the line's end clamps to
  the line's last character; a position whose line does not exist yields no
  range; `line: 0` yields no range; an empty buffer yields no range rather than a
  crash.
- `PipelineTests.swift`/`ScadImportTests.swift`: a failed `.scad` render yields
  an error carrying a `line` and `col` as values — not only inside the message
  text — for both a parse failure and an unsupported construct
  (`text("hi");`).
- A test that the marker clears on the next successful render: render a broken
  `.scad`, assert a marker; render a fixed one, assert none; render a broken one
  again, assert the marker is back and at the new position.

Human, at the screen:

- The error line and the offending character are visible in the dark editor
  without a gutter, and the tooltip shows the message.
- Jump to Error (⌘J) selects the character and scrolls it into view.
- A marker survives typing above the error, and follows the buffer when the
  error's line moves.
- Deleting the error's line leaves no mark anywhere, and Jump to Error does not
  jump into the middle of unrelated text.
