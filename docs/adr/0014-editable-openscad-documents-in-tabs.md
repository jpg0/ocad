# The Shell edits OpenSCAD and OpenVCAD documents in tabs

`CONTEXT.md` and ADR-0013 made OpenSCAD a **one-way import**: a `.scad` file was
converted to a Modelling DSL Model and the conversion was dropped. The Shell now
edits OpenSCAD *natively* — a `.scad` is a document you type in, with a live
preview — alongside the Model. That raised two decisions: what renders an
OpenSCAD document, and how the Shell holds more than one document when ADR-0012
fixed it at one at a time.

A document has a **language**, fixed when it is created and decided by extension
when it is opened (`DocumentLanguage`): an **OpenVCAD Model** (`.ocad`, the
Modelling DSL of ADR-0007) or an **OpenSCAD script** (`.scad`). File ▸ New has a
command for each; Open, Save and Save As keep the language the document was born
with, so saving never silently rewrites a Model as a script or the reverse.

An OpenSCAD document renders **directly**: the Shell runs `scad-import --to json`
and hands the resulting Geometry tree to the Kernel, skipping the Engine. This is
ADR-0003 taken at its word — every front-end targets the one Geometry tree — and
it is the same thing the import already did; only the round-trip through a Model
is gone. A Model still goes through the warm Engine (ADR-0010). Both paths meet
at the Kernel and produce the same `Render`, so the viewport, the fidelity
reporting (ADR-0005) and the STL export do not know which language they show.

Editing OpenSCAD is native, so the buffer is the `.scad` itself, never a
regenerated Model. An unsaved buffer is piped to `scad-import` on stdin, and the
importer gains a `--base-dir` so `include`/`use` resolve against the document's
own directory rather than the process's. A `.scad` that needs a construct outside
the importer's declared subset (ADR-0013) does not preview; the diagnostic names
the construct, as before, and nothing is approximated.

The Shell holds documents in **tabs**. This revisits ADR-0012's "one at a time":
the Shell is still not an `NSDocument` app (ADR-0001/0011), but it now keeps a
list of documents — each with its own text view, undo stack, file URL, edited
flag and language — and shows them as tabs. New and Open add a tab (and opening
an already-open file selects its tab rather than duplicating it); closing the
last tab closes the window. Unsaved-changes prompts are per tab, so a quit or a
close asks about each edited document. Opening a `.scad` *is* the old import,
minus the conversion, so File ▸ Import OpenSCAD… is removed.

A **badge** floating in the editor pane's top-right corner names the active
document's language, in that language's colour — OpenVCAD blue, OpenSCAD
yellow. On an OpenSCAD document the badge is clickable and offers **Convert to
OpenVCAD**, the one-way conversion ADR-0013 built (`--to ml`) that used to be the
Import command: it opens the converted Model as a new, unsaved tab, leaving the
script intact. OpenSCAD documents also get their own editor lexer (`ScadLexer`),
sharing the token kinds with the OCaml lexer so the palette is one.

## Alternatives

- **Convert on load and edit the Model.** What Import did. It hides the source
  of truth behind a lossy round-trip and makes every edit a re-import; the user
  asked to edit OpenSCAD, so the `.scad` is the document.
- **Route a `.scad` through the DSL to the Engine.** `scad-import --to ml` then
  the warm Engine. It works, but it re-serialises the tree to OCaml text and
  parses it back only to reach a request the importer already had; the direct
  path is strictly fewer steps and loses nothing, since the Engine would not be
  type-checking the user's OpenSCAD either way.
- **A window per document.** What an `NSDocument` app would give. ADR-0011/0012
  keep the Shell a single window built in code, so documents are tabs instead.
- **Keep Import as well as native editing.** Redundant once a `.scad` renders as
  itself; the badge is the discoverable, in-context one-way conversion.

## Consequences

- The Shell is multi-document: `resolveUnsavedChanges` walks every edited tab,
  and the window's edited dot (and title) follow the selected one.
- `Pipeline` takes a language and can drive either front-end; `scad-import`
  gains `--base-dir`. Both are covered by headless tests (`swift test` drives a
  real `.scad` straight to the Kernel and through a conversion).
- An OpenSCAD preview is a **cold** subprocess pair per edit, where a Model uses
  the warm pool (ADR-0010). At the debounce this is fine; a warm OpenSCAD pool is
  a separate decision if it ever matters.
- The preview's scope is the importer's scope (ADR-0013). A `.scad` using 2D or
  extrusion, `hull`/`minkowski`, `polyhedron`, `resize` or file imports names the
  construct and will not render until the Geometry tree and Kernel grow an op.
- `.scad` is still OpenSCAD's extension; when the Shell ships as a bundle it may
  claim it with `LSHandlerRank` `Alternate`, never `Owner`.
