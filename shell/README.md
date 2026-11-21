# The Shell

The native macOS app (ADR-0001): a Swift/AppKit window with an OCaml **editor**
on the left, a live 3D **viewport** on the right, and a **status bar** showing
latency, triangle count and — crucially — fidelity.

The editor holds **tabs**, one per document (ADR-0014). A document is either an
**OpenVCAD Model** (`.ocad`, the Modelling DSL) or an **OpenSCAD script**
(`.scad`); a language **badge** floating in the editor pane's top-right corner
names the active one. Both front-ends target the one Geometry tree, so only the
step to it differs:

```
editor (tab: .ocad / .scad) ─debounced─▶ OpenVCADKit ─┬─ .ocad ─▶ Engine pool (warm) ─┐
                                                       └─ .scad ─▶ scad-import ─────────┴─▶ Kernel ─▶ Mesh
                                          ▲                                                    │
                                          └──────────────── fidelity/degradations ─────────────┘
```

## Build and run

The Engine and Kernel must be built first:

```sh
(cd engine && dune build)                # Engine (OCaml)
cargo build -p scad-import               # OpenSCAD import (ADRs/0013)
cargo build -p kernel-host               # Kernel (Rust) — vcad only
cd shell && swift run OpenVCAD
```

The Shell finds the binaries by convention (run it from `shell/`) or via
`OPENVCAD_ENGINE`, `OPENVCAD_LIB`, `OPENVCAD_KERNEL`, `OPENVCAD_SCAD`; a bundle
built by `bundle.sh` carries its own copies and needs neither.

The Kernel carries whichever backends it was built with (ADR-0015). A default
`cargo build` compiles only vcad, so **View ▸ Kernel** lists only vcad. To make
OpenCascade selectable, build the Kernel with the OCCT backend too — vendored
OCCT 8.0.1, no system install:

```sh
CMAKE_POLICY_VERSION_MINIMUM=3.5 \
  cargo build -p kernel-host --features occt-builtin
```

A Kernel carrying both renders with **OpenCascade by default** (ADR-0018); vcad
stays selectable from the menu and with `--backend vcad`. Build that one **last**:
`target/debug/kernel-host` is a single binary, so a later plain `cargo build`
replaces it with a vcad-only one, and every Model that needs OpenCascade stops
rendering. The Shell says so in the Console when the Kernel it launched has no
OpenCascade backend.

### The app bundle

`swift run` starts a bare executable: macOS names the menu bar from the binary
(which is why the product is `OpenVCAD`), but a bare binary has no icon and no
bundle for Finder or the About panel to read. Wrap it in an app bundle for the
full identity — the menu bar, the Dock, Finder and the About panel reading
**OpenVCAD**, with its icon:

```sh
cd shell && ./bundle.sh          # → shell/OpenVCAD.app, then: open OpenVCAD.app
```

`bundle.sh` builds the executable and assembles `OpenVCAD.app` from
`Info.plist` (`CFBundleName` = OpenVCAD, which is what names the menu bar),
`Resources/AppIcon.icns`, and copies of the Engine (`serve.exe`, `worker.exe`,
its libraries and the OCaml stdlib signatures), the Kernel and `scad-import`
under `Contents/Resources`. The bundle runs from `/Applications` without a
checkout or an OCaml install. `OPENVCAD_*` overrides still win; an unbundled
`swift run` falls back to the checkout.

The Kernel in the bundle always carries OpenCascade: `bundle.sh` builds it
itself with `--features occt-builtin` (OCCT and FreeType statically linked, so
nothing to install; ~5 minutes cold, and `CMAKE_POLICY_VERSION_MINIMUM` defaults
to 3.5) and then refuses to assemble the bundle unless the Kernel's `--backends`
lists `occt` — checked once on the built binary and once on the signed copy that
ships. A vcad-only Kernel cannot reach a bundle, so a bundle cannot start
without the backend every 2D op, text and both extrusions need (ADR-0018).

## Layout

| path | what |
|---|---|
| `Sources/OpenVCADKit/Mesh.swift` | binary-STL decode/encode; bounds; volume |
| `Sources/OpenVCADKit/Engine.swift` | warm Engine pool client (framed protocol) |
| `Sources/OpenVCADKit/Kernel.swift` | one-shot Kernel client |
| `Sources/OpenVCADKit/Pipeline.swift` | document (`.ocad`/`.scad`) → Geometry tree → Kernel → `Render` |
| `Sources/OpenVCADKit/DocumentLanguage.swift` | which language a document is, by extension |
| `Sources/OpenVCADKit/ScadImport.swift` | OpenSCAD importer client (request, Model, or convert) |
| `Sources/OpenVCADKit/OCamlLexer.swift`, `ScadLexer.swift` | editor tokenisers (AppKit-free) |
| `Sources/OpenVCADKit/ModelFile.swift` | read/write a document's UTF-8 source |
| `Sources/OpenVCADShell/` | the AppKit app (tabbed editor, SceneKit viewport, badge, status) |
| `Sources/OpenVCADKit/ClaudeSession.swift` | one chat turn through the `claude` CLI; stream-json decoding |
| `Sources/OpenVCADKit/ChatMarkdown.swift` | the chat's Markdown → styled spans (inline markup, fenced code kept verbatim) |
| `Sources/OpenVCADKit/RecentFiles.swift` | the Open Recent list, persisted in `UserDefaults` |
| `Sources/probe/` | a tiny CLI over the pipeline, for headless debugging |
| `Tests/OpenVCADKitTests/` | headless end-to-end tests against the real binaries |
| `Info.plist` | the app bundle's identity (name, icon, `.ocad`/`.scad` document types) |
| `Resources/AppIcon.icns` | the app icon, generated by `tools/make-app-icon.py` |
| `bundle.sh` | wraps the built executable in `OpenVCAD.app`, Engine and Kernel included; builds the Kernel with `occt-builtin` and refuses one without OpenCascade |

`OpenVCADKit` has no AppKit, so its pipeline is fully testable headlessly —
which is how the Shell is verified in CI-like conditions. `swift test` drives
the real warm Engine pool and the real Kernel.

## Notes

- The Shell edits documents in **tabs** (ADR-0014). A **Model** is an OCaml
  **`.ocad` file** (ADR-0012); an **OpenSCAD script** is a `.scad` file. File ▸
  New Model (⌘T) / New OpenSCAD Script (⇧⌘T) open a tab; Open (⌘O) opens a
  `.scad` or `.ocad` (or the Engine's `.ml` examples) in a new tab, and a file
  that is already open is selected rather than duplicated. Save (⌘S) / Save As
  (⇧⌘S) keep the document's own extension; Close Tab (⌘W) closes one tab — the
  last one closes the window. Unsaved changes are asked about per tab before
  close/quit. Every tab also draws its own **✕**, named with the document it
  closes and closing it through that same path; the strip is the Shell's own
  view (`TabStrip` over a `.noTabsNoBorder` tab view), because `NSTabView` has no
  close button and reports no tab geometry to hang one on. Not an `NSDocument`
  app — the window's `representedURL` gives the title bar its file name (and
  edited dot).
- **Chat with Claude** (ADR-0021). The toolbar's Code | Chat control (View ▸
  Show Chat, ⌘⇧C) swaps the editor for a chat pane, and the viewport stays visible.
  Each message runs your installed `claude` CLI on your own sign-in, with only the
  file tools, web search and fetch, and the `openvcad-mcp` tools allowed. Claude
  edits the file on disk and auto-reload re-renders it. Send stays disabled until the tab is saved.
  The transcript is SwiftUI: replies render their Markdown, and each tool call is
  one foldable row (status, tool, file) that opens onto its input and result.
  Return sends, Option-Return starts a new line.
  `OPENVCAD_CLAUDE` and `OPENVCAD_MCP` override where the two binaries are found.
- The Engine is a **warm pool** (ADR-0010); one `Pipeline` holds it for the app's
  lifetime, so an edit costs ~3 ms, not a process spawn.
- **Fidelity is shown, not hidden.** A Model that looks right but degraded to
  triangle soup turns the status bar orange and names the degradation (ADR-0005).
- **A render in flight says so.** A debounced edit leaves the status bar on the
  *previous* render's line, so once work is actually running the line becomes
  `rendering… the viewport still shows the previous mesh` — the viewport is
  stale, and the line says which way — and is put back when the render settles:
  a new line on success, the error on failure, and the old line when the result
  was superseded or its tab is gone. It appears `RenderIndicator.showDelay`
  (0.15 s) after the render is dispatched, so a ~3 ms preview never flashes one.
  The 0.35 s debounce before that is not announced: nothing is rendering while
  the Shell waits for you to stop typing.
- **The Kernel is selectable.** The status bar names the engine that produced the
  Mesh; **View ▸ Kernel** switches between the backends compiled into
  `kernel-host` and re-renders, and the choice is remembered across launches. A
  build without the `occt` feature does not offer OpenCascade, and a backend the
  binary lacks is a loud error rather than a silent fallback (ADR-0015).
- **STL export** (the toolbar button, or File ▸ Export STL… ⌘⇧E) re-tessellates
  at a finer tolerance than the preview (`Pipeline.exportTessellationDeg`), so
  the saved facets are printer-ready while the viewport stays fast. That
  tolerance is a per-request field on the front-end protocol; preview and export
  share one warm Engine (for a Model) or one importer (for a script).
- The viewport is SceneKit with a fixed three-quarter camera; `allowsCameraControl`
  gives free orbit. It is lit by a **headlight** that follows the camera, a dimmer
  world-space key and a little ambient, over a pale base colour — so a surface
  facing the viewer is never unlit, and the shading does not swing round as you
  orbit. The headlight copies its transform from `SCNView.pointOfView` on every
  redraw, deliberately **not** from the Shell's own `cameraNode`: with
  `allowsCameraControl` on, SceneKit creates its own camera node and leaves the
  camera objects already in the graph alone, so a light parented to `cameraNode`
  stays in world space and reads as a second fixed key no matter how the light is
  aimed.
- **The viewport draws on demand.** Neither `SCNView` plays at rest, so an idle
  window costs no CPU: `requestSceneDisplay()` marks the scene and its gizmo
  overlay for display, and a new Mesh, a camera move, a resize or a visibility
  toggle is what calls it. An orbit, zoom or pan event starts continuous playback
  so the drag and its inertia stay smooth, and a 0.5 s settle timer, invalidated
  when the window closes, stops it again with a final redraw.
- **OpenSCAD scripts** (`.scad`) render their preview *directly*: `.scad` →
  Geometry tree (`scad-import`) → Kernel (ADR-0013/0014), no DSL round-trip. The
  language **badge** floats in the editor pane's top-right corner and names the
  active document; on an OpenSCAD script it is clickable and offers **Convert to
  OpenVCAD**, which opens the converted Modelling DSL Model as a new, unsaved
  tab. Constructs the importer cannot express are refused by name, in an alert;
  nothing is dropped silently.
- **The name and icon come from the bundle.** `Info.plist`'s `CFBundleName`
  names the menu bar and About panel, and `Resources/AppIcon.icns` is the icon;
  the icon is regenerated from `tools/make-app-icon.py` when it changes.
- The GUI window itself is not verified here (no display); the app compiles and
  its pipeline passes the headless tests. See `../docs/research/shell-spike.md`.
