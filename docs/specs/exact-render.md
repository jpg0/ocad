# Exact render

A one-shot command that re-tessellates the document at the quality export uses, and holds
that Mesh in the viewport until the next edit.

## Why

The preview and the exported STL are the same computation at two tessellation qualities:
`previewTessellationDeg = 15.0` and `exportTessellationDeg = 2.0`
(`shell/Sources/OpenVCADKit/Pipeline.swift:33-34`), with export re-rendering at 2.0
(`:93-102`). Both go through the same `render` (`:44-76`), so the preview already runs the
real Kernel B-rep and reports its fidelity — there is no fast-but-approximate mode to
escape from. The gap is one of smoothness only: at 15° a cylinder is visibly faceted, and
what the printer receives is not quite what the user was looking at.

So this is **re-tessellation, not a correctness split**. It is not OpenSCAD's F5/F6, and
nothing here claims the preview is wrong. It says: show me the Mesh I am about to export,
and hold it there while I look at it.

## Behaviour

### The action

**R1.** View ▸ Exact Render (⌘⇧R) is a one-shot command. It renders the active document's
current buffer at `Pipeline.exportTessellationDeg` (`:34`) — the same constant export uses,
so "exact" and "exported" cannot drift apart — and replaces the viewport's Mesh with the
result.

**R2.** The Mesh it produces is **held**: the viewport keeps showing it, and the live
preview does not run again until the document is next edited.

**R3.** The held Mesh *is* the document's Mesh. `Document.mesh`
(`shell/Sources/OpenVCADShell/Documents.swift:8`) becomes the exact Mesh, and a per-document
quality flag records that it is exact. One Mesh per document, one flag: the viewport, the
axes, Export STL and tab switching all see the same thing with no second code path. The
axes are rebuilt from the new Mesh as usual (`AppDelegate.swift:576`); the bounds are the
same shape at a finer tessellation, so nothing visibly moves.

**R4.** The camera is untouched. Exact Render does not frame, fit, reorient or change the
projection (`view-presets.md` R6).

**R5.** The result is applied to the document it was requested for, even if the user has
switched tabs while it ran. This differs deliberately from `present`'s active-document guard
(`AppDelegate.swift:559`, `:581`): the held render is per-document state, and an inactive
document's source cannot change — the debounce is keyed to the active document (`:535`) and
only the focused text view takes keystrokes — so the result is still current when it lands.

**R6.** The command is not cancellable, consistent with the pool's synchronous round-robin
(ADR-0010; `docs/research/shell-spike.md`, "Deferred"). It runs on the existing serial
`renderQueue` (`:109`) with the rendering off the main thread, so the window stays
responsive; an edit made while it runs queues its preview behind it.

### What the status line says

**R7.** The status line gains a leading field naming which quality produced the Mesh on
screen: `preview` or `exact`. Every field after it is unchanged — latency, triangle count,
fidelity, backend, degradations (`:563-567`):

```
preview · 12 ms · 3402 triangles · analytic · OpenCascade
exact · 61 ms · 84118 triangles · analytic · OpenCascade
```

**R8.** The distinction is a word, not a colour. Colour already means fidelity — the line
turns orange when the render is not analytic or reports degradations (`:569`, ADR-0005) —
and overloading it would put two different statements on one channel.

**R9.** Latency and triangle count are not the distinction either, though they differ
sharply: they are numbers the user has to interpret and compare. The requirement is that
the state is readable without comparing anything.

**R10.** The line is remembered with the Mesh. Activating a tab that holds an exact render
restores the Mesh and its line, including the latency it originally took — the line means
"this Mesh took 61 ms", which stays true.

**R11.** The fidelity field does not change with the tessellation, and that is expected. For
OCCT it is always `analytic` with no degradations
(`crates/kernel-host/src/backends/occt/mod.rs:26-35`); for vcad the fidelity is read from the
solid and the Mesh is tessellated from it (`crates/kernel-host/src/backends/vcad.rs:16-35`).
So an `exact` line will normally read `analytic`, exactly as the preview does. What changes is
the triangle count and the surface.

**R12.** The line's text is produced by a Kit function taking the quality, milliseconds,
triangle count, fidelity, degradations and backend and returning the string, so the marker
is unit-tested. The AppKit side keeps only the label and its colour (`.systemOrange` for
degraded or not-analytic, `:569`). ADR-0011 asks for the logic to be where a headless test
can reach it.

### Invalidation

**R13.** **An edit clears the held state.** The debounced preview (`:527-540`, 0.35 s)
renders at `previewTessellationDeg` as it does today, and its result replaces the exact Mesh
and the line. The exact render is not re-run automatically, and a second edit does not bring
it back. That is the whole of "held until the next edit": the live preview resumes and stays.

**R14.** **A tab switch does not clear it.** The held Mesh and line are per document, and
while a document holds one the Shell does not render that document in the background.
Activating it restores the Mesh, the line and its camera, and nothing re-renders. This is a
carve-out from today's `activate` → `scheduleRender` (`:615`), which exists because `present`
drops results for non-active documents (`:559`); a document that holds an exact render has
nothing in flight to redo.

**R15.** **A Kernel backend change clears it, for every document.** The backend is one
app-wide setting (ADR-0015; `selectedBackend`, `:97` and `:142-151`) and `selectKernel`
re-renders the active document at preview quality (`:1075-1080`). A held Mesh produced by
OpenCascade must not be shown beside a status line naming vcad — `present` prints the
backend from the render itself (`:564`) — so a backend change discards every held render,
not only the active one, and the active document re-renders at preview quality exactly as
today.

**R16.** **Closing the tab discards it**, along with the rest of the document's view state
(`view-presets.md` R7). Reopening renders at preview quality.

**R17.** Nothing else invalidates it: not moving the camera, not applying a view preset, not
View All, not changing the projection, not toggling the axes or the orientation gizmo, not
saving. A held Mesh is a statement about the buffer and the backend, and only those two can
change it.

### Export

**R18.** **Export reuses the held Mesh when the active document holds one, and otherwise
re-renders at `exportTessellationDeg` exactly as today (`:93-102`).** By R13-R16 the held
Mesh is an export-quality render of the current buffer with the current backend, so
re-rendering would produce the same triangles and pay for a second full tessellation. Reuse
also makes "what you see is what you export" literally true rather than approximately true,
and the `exact` marker in the status line is the promise that it is.

**R19.** Reuse writes the held Mesh as a binary STL through the Kit (`Mesh.binarySTL()`,
`shell/Sources/OpenVCADKit/Mesh.swift:77-98`), as a `Pipeline` overload taking a Mesh, so the
write stays on the Kit side rather than moving into the AppKit shell (ADR-0011). The bytes
are the same as a fresh export would write: the Kernel writes f32 vertices into the STL
(`crates/kernel-host/src/stl.rs:18-22`, called from `crates/kernel-host/src/main.rs:51`) and
the Shell reads them back as f32 (`Mesh.swift:33-49`), so the round trip is exact.

**R20.** The status line after export is unchanged: `exported N triangles to <name>`
(`:874-875`). On the reuse path N is the held Mesh's triangle count, which is the count
already on screen.

**R21.** The export path for a document with no held render does not change, so the feature
is additive.

### Failure

**R22.** **A failed exact render does not touch the viewport.** The Mesh on screen, the
camera and the axes stay exactly as they were; the failure is reported as a red status line
naming the action — `exact render failed: <error>` — and no held state is recorded. No
alert: a failed render is the ordinary case of a half-typed Model, and today it is a red line
and nothing else (`present(error:)`, `:580-584`).

**R23.** A failure does not re-render at preview quality either. The Mesh already on screen
*is* the preview, so the red line names the action while the viewport still shows the preview
Mesh, and the next edit produces a normal `preview` line.

**R24.** The failures that can happen are the Kernel's and the front-end's, and none of them
are new: a `.scad` construct outside the importer's declared subset (ADR-0013), a Model
diagnostic, the Kernel exiting non-zero (`KernelError.failed`,
`shell/Sources/OpenVCADKit/Kernel.swift:75-77`), or an OCCT mesher failure. A finer request
can fail where the preview succeeded, and that is exactly what this rule is for.

**R25.** An exact render cannot succeed with an empty Mesh: `kernel-host` refuses to write
one (`crates/kernel-host/src/main.rs:47-49`), so "succeeded but empty" is not a state the
Shell has to handle.

**R26.** The evaluation deadline is unchanged. `deadlineMS` is the Engine's Model-evaluation
timeout, sent in the `EVAL` frame (`shell/Sources/OpenVCADKit/Engine.swift:91-96`; default
2000 ms at `Pipeline.swift:45`), and it exists to stop a runaway Model (ADR-0010).
Tessellation happens in the Kernel, which has no deadline (`KernelClient.run`,
`Kernel.swift:59-83`), and the tessellation quality does not reach the Engine's timeout at
all. Exact Render therefore does not raise the deadline.

### Availability

**R27.** Enabled when there is an active document that holds a Mesh — meaning its last render
succeeded — and no exact render is currently held for it. Disabled with no document open (the
last tab closing closes the window, `AppDelegate.swift:780-781`), disabled for a document
that has never rendered, and disabled while the document already holds an exact render, where
the state is already what the command asks for.

**R28.** The gate is the document's own Mesh (`Document.mesh`, `Documents.swift:8`), not the
viewport's shared `lastMesh` (`AppDelegate.swift:88`), which can belong to another document:
`activate` calls `show` only when the document has a Mesh (`:614`), so `lastMesh` survives a
tab switch and is not evidence about the active document. That `lastMesh` is what gates Export
STL (`:214-215`) is out of scope here.

**R29.** Unavailability is a greyed-out menu item through the same `validateMenuItem`
mechanism Export STL uses (`:208-220`), not an error message.

## Where it lives

**Kit** (`OpenVCADKit`):

- `RenderQuality` (preview | exact), naming the two existing constants in `Pipeline`
  (`:33-34`) rather than defining new numbers.
- The status line's text as a Kit function (R12).
- `Pipeline.exportSTL(mesh:to:)` for the reuse path (R19). No new render method is needed:
  `Pipeline.render` already takes `tessellationDeg` (`:44-47`).
- `Render` already carries everything the line needs (`:3-10`).

**AppKit** (`OpenVCADShell`): the menu item and its `validateMenuItem` (`:208-220`); the
per-document quality flag beside `Document.mesh` (`Documents.swift:4-8`); running the render
on `renderQueue` (`:109`) and applying it to the requesting document (R5); the status label's
colour (`:569`).

## Not in this feature

- **No third quality and no quality control.** Two tessellation qualities exist and they stay
  the two export already had: no slider, no per-document quality, no user-set degrees.
- **No unbounded precision.** "Exact" means `exportTessellationDeg` (2.0) under the Kernel's
  existing caps: vcad tessellates at `ceil(360 / deg)` segments clamped to 6…512
  (`crates/kernel-host/src/backends/vcad.rs:169-173`), so 2° is 180 segments, and OCCT turns
  the same degrees into a chord tolerance from the shape's bounding diagonal
  (`crates/kernel-host/src/backends/occt/mod.rs:622-630`). Neither projection puts a B-rep on
  screen.
- **Not a mode, and not a correctness claim.** The command does not switch the app into a
  slower-but-correct state, and the preview is not the "fast" mode: both run the same Kernel
  B-rep and report fidelity (`Pipeline.swift:70-75`, ADR-0005). It is not OpenSCAD's F5/F6
  and must not be described as one.
- **No "resume preview" command.** The ways back to the live preview are an edit (R13), a
  Kernel backend change (R15), or closing the tab (R16). The held state is a check made while
  working, not a mode left by a menu.
- No automatic exact render on save, on export, or when idle.
- No progress indicator or cancellation for the exact render (R6).
- No change to `previewTessellationDeg` or to what the preview shows.
- No comparison or diff between the preview Mesh and the exact Mesh, and no report of how far
  apart they are.
- No change to the export file format and no new export format.

## Validation

Headless (`swift test`):

- **Exact means more triangles at the same fidelity.** `Pipeline.render` with
  `tessellationDeg: Pipeline.exportTessellationDeg` returns a Mesh with more triangles than the
  preview and a volume closer to the analytic one. The existing
  `testExportSTLWritesAFinerMeshThanThePreview`
  (`shell/Tests/OpenVCADKitTests/PipelineTests.swift:79-100`) already asserts exactly this for
  the export path, and the exact render is that path with the Mesh held.
- **The reuse path writes what the render path writes.** Render at export quality, write the
  Mesh with `Pipeline.exportSTL(mesh:to:)`, and compare against
  `Pipeline.exportSTL(source:language:to:)`: the same triangle count, the same volume, the same
  bytes (R19).
- **The status line distinguishes the states.** For one render, the `preview` and `exact` lines
  differ only in the first field; a degraded render still names its degradations; the backend
  appears only when the render reports one (`:564`) (R7-R12).
- **The quality value carries the right constant.** `exact` maps to
  `Pipeline.exportTessellationDeg` and `preview` to `previewTessellationDeg`, so the two cannot
  drift apart (R1).
- **An OpenSCAD document can be exact-rendered.** An exact render of a `.scad` goes through
  `scad-import` with `--deg 2` (`shell/Sources/OpenVCADKit/ScadImport.swift:28-32`) and
  renders, so the action is not Model-only.

Needs a person at the screen (the GUI has no headless tests, `shell/README.md:122-123`):

- That the viewport holds the finer Mesh after the action and does not flick back.
- That typing resumes the preview and the marker flips to `preview`.
- That switching tabs and back restores the held Mesh and its line.
- That changing View ▸ Kernel discards the held state and re-renders at preview quality.
- That Export STL after a held render writes the triangle count the status line showed.
- That a failed exact render leaves the viewport alone and shows a red line naming the action.
