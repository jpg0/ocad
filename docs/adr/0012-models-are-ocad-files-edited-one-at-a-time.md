# The Shell edits one Model file at a time; a Model is an `.ocad` file

> Amended by [ADR-0014](0014-editable-openscad-documents-in-tabs.md): the Shell
> now holds several documents, one per tab, and edits OpenSCAD (`.scad`) as well
> as a Model. The `.ocad` extension and the non-`NSDocument` approach below
> still stand.

The Shell now needs New, Open, Save, Save As and Open Recent. Two decisions
were open: what a Model *is* on disk, and whether the Shell becomes a
document-based (`NSDocument`) app to get those for free.

A Model is written in the Modelling DSL, which is OCaml (ADR-0007), and its
contents are ordinary OCaml source. On disk it is an **`.ocad` file, UTF-8
encoded** — OpenVCAD's own extension, the way OpenSCAD names its sources
`.scad`. The extension is the whole difference: the bytes are plain OCaml, so
evaluation (ADR-0003) is unchanged, and the Shell's highlighting is by content,
not by name. Saving as `.ml` would have made a Model indistinguishable from any
other OCaml module in the user's tree; `.ocad` says what it is. The Engine's
bundled fixture Models under `engine/examples/*.ml` keep the `.ml` suffix — they
are Engine test material, not Shell documents — and the Shell opens them anyway,
since `.ml` is offered alongside `.ocad` in the Open and Save panels.

The Shell stays a **plain, non-document app** (ADR-0001). It holds one Model per
window, tracks the current file URL and an edited flag, and offers the usual
File operations itself. It does not adopt `NSDocument`/`NSDocumentController`.
That framework assumes a bundled `.app` with declared document types
(`CFBundleDocumentTypes`, a UTI), autosave-in-place and a document-centric
responder chain; ADR-0001/0011 keep the Shell a single `swift run` executable
built in code with no `Info.plist`, so introducing a bundle purely to inherit
the framework is out of proportion to the feature. In practice the Shell
reimplements the small part that matters: it sets the window's `representedURL`
(so the title bar shows the file name and an edited dot), prompts before
discarding unsaved changes, and lists Recents.

Recent Models are stored as **absolute paths** in `UserDefaults`, most-recent
first, deduplicated and capped, through a small `RecentFiles` value in
`OpenVCADKit` (injectable, so it is tested against a throwaway suite rather than
the user's real defaults). Paths are simple and honest: a Model that has since
moved or been deleted is greyed out in the menu instead of failing on click, and
is dropped the first time it does. Bookmarks — which is what
`NSDocumentController` stores, and which survive a move — buy little here for a
good deal more machinery. The Shell also registers each Model with
`NSDocumentController.shared.noteNewRecentDocumentURL(_:)` so the system's own
recent lists (the Dock menu, Apple ▸ Recent Items, the Open panel's sidebar)
stay in step, and calls `clearRecentDocuments(_:)` when its list is cleared.

## Consequences

- The Shell is single-window: one Model open at a time. Editing several Models
  at once — tabs, or many windows — means revisiting this decision (an actual
  `NSDocument` app, or an explicit multi-document model), not extending it.
- A Model's identity is its file URL. New/Open/Close/Quit prompt when the
  buffer has unsaved changes and save first if asked.
- `.ocad` is a convention, not yet a registered type. The Shell is unbundled, so
  it can claim no UTI: it will open any plain-text file, and a `.ocad` file is
  not double-clickable *into* OpenVCAD until the app ships as a bundle that
  declares the extension. Until then the Shell sets the extension on Save and
  filters the panels, which is all a `.swift run` build can do.
