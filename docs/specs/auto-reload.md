# Auto-reload

When the open document's file changes on disk and the buffer has **no unsaved
edits**, the Shell reloads it and re-renders; when there **are** unsaved edits it
keeps the work and shows a quiet, non-modal notice instead.

## Why

A Model is code, and the Shell is rarely the only thing writing it. A script, a
formatter, another editor, a `git checkout`, a code generator or an agent
rewrites the file while the tab is open. Today the Shell never notices: nothing
watches files — a search of `shell/` for
`autoreload|fsevent|dispatchsource|watcher` finds nothing — and ADR §Documents makes the
in-memory buffer the source of truth, with the file read only on an explicit Open
(ADR §Documents:24-29, `docs/specs/README.md:39-40`). So the buffer silently diverges
from the file, the preview stops matching what is on disk, and nothing says so.
The only remedy is to close the tab and reopen it, which prompts to discard work
precisely when the user did not want to.

This feature introduces the **opposite** rule to ADR §Documents, so it requires an
ADR §Documents amendment. See [The ADR amendment](#the-adr-amendment).

## Behaviour

### What is watched

- Every document with a file URL is watched. A document with `url == nil`
  (`shell/Sources/OCADShell/Documents.swift:6`) — a New tab that has never
  been saved — has nothing on disk to watch and is skipped entirely. A document
  gains a URL on Open (`AppDelegate.swift:703-717`) or on Save As (`setURL`,
  `Documents.swift:58-62`); watching starts then.
- Watching is by **polling**, not filesystem events. One `Timer` on the main run
  loop, app-wide, at **200 ms**, walks `documents` (`AppDelegate.swift:90`) and
  checks each document that has a URL. One timer rather than one per tab: the tab
  count is small, a poll is a single `stat`, and one timer is the thing that can
  be suspended and resumed coherently. The interval matches OpenSCAD, which polls
  its files' mtime every 200 ms — the workflow this one comes from, so the latency
  a user expects is the same. (That is upstream OpenSCAD behaviour; there is no
  OpenSCAD source in this repository, so it is **unverified here**.)
- Filesystem events (`FSEvents`, `DispatchSource`) are rejected. They report
  changes to a directory tree we do not own, need their own coalescing and
  debouncing, deliver on a queue the Shell must then hop from, and are awkward to
  drive in a headless test. Polling one known path is simpler, bounded, and —
  because the decision is a pure function — testable without a clock.
- Polling is suspended while the app is inactive (`NSApplication.isActive`), so an
  editor sitting in the background costs nothing, and it resumes with an
  **immediate** poll on activation, so a change made while the user was away is
  caught at once rather than up to 200 ms later.

### What counts as a change

- A file's **identity** is its modification date (nanosecond precision on APFS)
  together with its size. The baseline identity is captured when the document is
  opened, when it is saved, and after every reload. A poll reports one of:
  unchanged, changed, missing, unreadable.
- Modification date **and** size, not a content hash: hashing re-reads the whole
  document five times a second to answer a question `stat` already answers. The
  accepted limit is stated rather than hidden: **a change that preserves both the
  modification date and the size is not detected.** Writing the same content with
  a new date *is* detected, and produces a reload that changes nothing, which is
  harmless.
- The Shell must not reload its own save. `ModelFile.write` writes atomically
  (`shell/Sources/OCADKit/ModelFile.swift:27-29`), so saving replaces the file
  and moves its date. After `write` returns, the document's baseline is reset to
  the file's new identity (`AppDelegate.swift:743-761`). Both the save and the
  poll run on the main thread — `write` is called from menu actions
  (`AppDelegate.swift:719-761`) and the timer fires on the main run loop — so
  there is no window in which a poll can observe our own half-finished write.

### The decision

- **Reload when the identity changed and the buffer has no unsaved edits.**
  Reloading means: read the file, replace the buffer, re-apply highlighting,
  reset the baseline, and re-render. The buffer is then the file again and the tab
  is not edited.
- "No unsaved edits" is exactly `!document.isEdited`. That flag lives on
  `Document` (`Documents.swift:7`); it is set true by `markEdited` on the first
  `textDidChange` for the document (`AppDelegate.swift:531`, `799-803`) and set
  false by a successful `write` (`AppDelegate.swift:748`). It is the same flag
  that draws the tab's edited dot (`Documents.swift:55`) and the window's edited
  dot (`AppDelegate.swift:612`), so the reload rule and what the user sees cannot
  disagree.
- The flag is coarse, and the consequence is named: it is never recomputed from
  the text, so undoing back to the saved text still counts as edited, and
  retyping the file's exact content still counts as edited. Such a document is
  **not** auto-reloaded. That is the safe direction — the Shell declines to
  overwrite a buffer it believes the user has touched — and it is existing
  behaviour, not something this feature changes.
- **With unsaved edits, nothing is discarded.** The file is not read into the
  buffer, the buffer is untouched, and the Shell shows the notice below. The
  user's next Save resolves it: the buffer becomes the file, the baseline resets,
  and the notice clears.

### The notice

- The notice is **per document**, held on `Document` beside `isEdited` and `url`
  (`Documents.swift:4-12`), so it survives tab switches and belongs to the
  document that is out of date rather than to the window.
- It is **quiet and non-modal**: a small label in the editor pane. Not an alert,
  not a sheet, not a `runModal` — compare the save prompt
  (`AppDelegate.swift:819-832`) and `report` (`AppDelegate.swift:834-843`), which
  are modal and are explicitly *not* the model here. It sits with the language
  badge, which is already a floating view in the editor pane
  (`AppDelegate.swift:399-414`), and it shows only for the active document, like
  the badge.
- It says what happened and what to do — the file changed on disk, the buffer has
  unsaved edits — and it names **Save** as the way to resolve it. It has **no
  control that discards edits.** A user who wants the disk version closes the tab,
  which already prompts per document (`AppDelegate.swift:763-773`, `805-817`). A
  one-click "discard my edits" in a floating notice is exactly the accident this
  decision exists to avoid.
- It clears when the document is reloaded, when it is saved (baseline reset, the
  buffer is the file), and when the tab is closed. It does **not** clear on a tab
  switch, on undo, or because the buffer happens to match the file again — the
  edited flag does not recompute.
- The notice never uses the status line. That line already carries render latency,
  triangle count and fidelity (`AppDelegate.swift:442-445`, `562-569`) and is
  single and window-wide; a disk notice overwriting it would hide a fidelity
  warning (ADR §Tree).

### Deleted, replaced, unreadable

- **Deleted**: the poll reports missing. The Shell does **not** clear the buffer,
  does not clear the URL, and does not close the tab — the work in the buffer is
  still the user's. It shows the notice ("the file is no longer there") and keeps
  polling: if the file reappears with a new identity the normal rule applies, so a
  tool that deletes and rewrites a file is handled by the same path. A Save
  recreates the file and resolves the notice.
- **Replaced** — a save by another editor, or any atomic write: the replacement
  has a new modification date and usually a new size, so it is an ordinary change
  and reloads. A replacement that preserves both is missed, as above.
- **Unreadable**: if the file cannot be read, or is no longer UTF-8,
  `ModelFile.read` throws — `Data(contentsOf:)` for unreadable,
  `Failure.notUTF8` for non-UTF-8 (`ModelFile.swift:19-25`). The buffer is left
  exactly as it was, the baseline is **not** advanced, and the notice says the
  file could not be read. Not advancing the baseline matters: the next poll
  retries, so a permission that is fixed or a file that was caught mid-write is
  picked up without user action. A failed read is never partially applied.
- A path that is now a directory, or otherwise not a regular readable file, fails
  the same read and is treated as unreadable.

### Reload and the render

- Reloading **re-renders**, and rendering is already debounced 350 ms
  (`AppDelegate.swift:535-539`), so a reload costs one render at most — cheap for
  a Model (~3 ms on the warm pool, ADR §Workers) and one subprocess pair for a `.scad`
  (ADR §Documents).
- Reload goes through the **same debounce as an edit**: it invalidates the
  pending timer (`AppDelegate.swift:108`) and schedules one render
  (`AppDelegate.swift:542-556`). A render that has not yet fired is therefore
  **coalesced away** — the reload's buffer supersedes the edit that queued it.
- A render already running on `renderQueue` **cannot** be cancelled:
  `Pipeline.render` has no cancellation (`shell/Sources/OCADKit/Pipeline.swift:44-76`)
  and the queue is serial (`AppDelegate.swift:109`), so the in-flight render is
  **queued** behind and its result arrives first. To keep the viewport honest, the
  Shell stamps each render request with a monotonically increasing generation per
  document and `present` drops a result whose generation is not the document's
  current one (`AppDelegate.swift:558-570`). Without that, a slow `.scad` render
  could present a Mesh of the pre-reload text after the buffer has already
  changed.
- A reload of a **background** document does not render: it replaces the buffer
  and resets the baseline only, mirroring `textDidChange`'s active-document guard
  (`AppDelegate.swift:535`). It does not need to, because `activate` already
  re-renders on every tab switch (`AppDelegate.swift:609-616`), so the fresh
  buffer is rendered when the user gets there.
- After a reload the tab's edited dot is clear (the baseline is the file) and the
  document is eligible for the next reload.
- Reload is not a Save and never writes to disk. A reload of a `.scad` document
  re-reads the `.scad`; it does not convert it (ADR §Documents:24-29).

## The ADR amendment

This feature reverses the sentence "The in-memory buffer is the source of truth
and the file is not re-read" (`docs/specs/README.md:39-40`, from ADR §Documents's "the
buffer is the `.scad` itself", ADR §Documents:24-29). **ADR §Documents must be amended**, in
the same PR as the implementation, and the amendment must record:

1. The new rule: the buffer remains the source of truth **for editing**, and the
   file is re-read when its identity changes on disk **and** the document has no
   unsaved edits.
2. The guard, by name: `Document.isEdited` (`Documents.swift:7`), the same flag as
   the tab's edited dot.
3. What a reload does: replaces the buffer, re-applies highlighting, resets the
   baseline, re-renders. And what it does not do: never writes to disk, never
   converts a language.
4. The refusal: with unsaved edits the file is not read into the buffer and the
   Shell shows a per-document, non-modal notice; no edit is discarded, and the
   notice offers no way to discard one.
5. Deletion and unreadable files: buffer kept, notice shown, baseline **not**
   advanced, retried on the next poll.
6. The mechanism, so a later reader knows the cost: polling, 200 ms, one app-wide
   timer, modification date and size, suspended while the app is inactive.
7. That the Shell's own save is not an external change (baseline reset in `write`,
   `AppDelegate.swift:743-761`).
8. That the summary line at `docs/specs/README.md:39-40` needs the same
   correction, since it currently states the rule this feature reverses.

ADR §Documents's "A Model's identity is its file URL" (ADR §Documents:52-53) is unaffected:
a reload keeps the URL and replaces the contents, so the document's identity is
still the path.

## Where it lives

Per ADR §Shell the logic is `OCADKit` and the wiring is AppKit.

- **Kit.** A file-watcher value that owns the poll: given a URL and the last
  identity it returns unchanged / changed / missing / unreadable, plus the
  identity type itself (modification date + size). And the **decision** as a pure
  function: given whether the buffer is edited and the watcher's report, the
  answer is reload, notice, or nothing. Both are Foundation-only and injectable,
  so `swift test` drives them against real temporary files, and the pure half is
  asserted over every combination without a clock. The read reuses
  `ModelFile.read` (`ModelFile.swift:19-25`), so the unreadable and non-UTF-8
  rules have one implementation. The **render generation comparison** also belongs
  here rather than in `present`, so that "a stale render is dropped" is testable.
- **Shell.** The `Timer`; the walk over `documents`; suspend and resume on
  activation; the notice view; the buffer replacement with re-highlighting
  (`SyntaxHighlighting.apply`, `SyntaxHighlighting.swift:47-61`); the baseline
  reset in `write` (`AppDelegate.swift:743-761`) and `open`
  (`AppDelegate.swift:703-717`); and the generation stamp in
  `scheduleRender` / `present` (`AppDelegate.swift:542-570`). Each is thin: a call
  into the Kit and an AppKit object.

## Not in this feature

- **Watching directories, `include`/`use` targets, or any file but the open
  document's own.** A `.scad` that `include`s a library (ADR §Documents:26-28) is not
  reloaded when that library changes; the open document is what is watched.
- **Watching files that are not open.** No reloading of the recents, no watching
  a directory for new Models.
- **Reloading with unsaved edits, in any form.** No prompt, no auto-merge, no
  diff view, no "the file changed — keep mine or theirs?". The notice is the whole
  interaction.
- **Filesystem events.** Polling only, as decided above.
- **Autosave.** This is not the Shell writing the buffer on a timer; nothing here
  writes to disk.
- **A separate "reload on activation" path.** Activation resumes the poll
  immediately, but the rule that decides a reload is the same one.
- **A preference or toggle for the feature.** It is on.
- **Detecting a change that preserves modification date and size.**
- **Reopening a document whose language changed.** The language is fixed when the
  document is created and decided by extension when it is opened (ADR §Documents:10-14),
  and a reload cannot change the URL.

## Validation

Headless, `swift test`, against real temporary files:

1. A new file reports unchanged; rewriting it (different size, or the same size at
   a later date) reports changed; touching it with no content change reports
   changed.
2. An atomic replace — write a temporary file, rename it over the original, which
   is what `ModelFile.write` does (`ModelFile.swift:27-29`) — reports changed.
3. Deleting the file reports missing; recreating it reports changed; neither
   throws.
4. A non-UTF-8 file reports unreadable through `ModelFile.read`'s
   `Failure.notUTF8`, and a `chmod 000` file reports unreadable
   (`ModelFile.swift:19-25`); neither advances the baseline, and both report
   changed once the obstacle is removed.
5. The decision function: for each of unchanged / changed / missing / unreadable
   against edited / not edited, assert the expected outcome (nothing / notice /
   reload) directly, with no timer involved.
6. The render generation: a stale generation is dropped and the current one is
   presented — which is why the comparison lives in the Kit.

At the screen, because no test can:

1. Open a file; change it with another editor; the preview updates within about
   200 ms plus the 350 ms debounce and the tab stays unedited.
2. Type in the Shell so the tab is edited; change the file externally; nothing
   reloads, the notice appears, and the buffer is intact. Save; the notice clears.
3. Delete the file externally; the buffer stays and the notice appears. Recreate
   it; the buffer reloads on its own.
4. `chmod 000` the file externally; the notice says it could not be read.
   `chmod 644`; it reloads without further action.
5. A never-saved tab is never reloaded and shows no notice.
6. Two tabs on two files: an external change to the background tab does not
   disturb the active one, and switching to it shows the reloaded buffer and
   renders it.
7. Reload during a slow `.scad` render: the viewport ends up matching the
   reloaded text, not the pre-reload text.
