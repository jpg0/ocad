# Shell spike — the macOS app and its headless verification

**Question.** ADR §Parts names the Shell as native Swift/AppKit. Does it connect to
the Engine and Kernel cleanly, and can the non-GUI half be *verified* rather than
merely written?

**Short answer.** Yes. A Swift package (`shell/`) builds an AppKit app over an
`OpenVCADKit` client, and the client is verified headlessly: `swift test` drives
the real warm Engine pool and the real Kernel end to end — 5 tests, all passing.

## What was built

```
shell/Sources/OpenVCADKit/     Mesh (STL decode), Engine pool client, Kernel client, Pipeline
shell/Sources/OpenVCADShell/   AppKit app: NSTextView editor + SceneKit viewport + status bar
shell/Sources/probe/           a tiny CLI over the pipeline, for headless debugging
shell/Tests/OpenVCADKitTests/  end-to-end tests against the real binaries
```

`OpenVCADKit` has no AppKit dependency, which is what makes the pipeline testable
without a display. The app wires it to a window: edit → debounce 350 ms → render
on a background queue → update the SceneKit geometry and the status line.

## Results

| check | result |
|---|---|
| `swift build` | builds (Swift 6.3, tools 5.9) |
| render cube-minus-cylinder | 6429.6 mm³ vs analytic 6429.2, `analytic` fidelity |
| warm Engine reuse across 5 edits | ok (~3 ms each) |
| invalid primitive | `OpenVCADError.model(phase: "eval")` |
| malformed source | `OpenVCADError.model(phase: "parse")` |
| runaway Model (600 ms deadline) | `OpenVCADError.model(phase: "timeout")` |

## Bugs the verification caught

1. **`FileHandle.read(upToCount:)` blocks for the full count on a pipe**, so the
   framed reader hung waiting for 65536 bytes that never came — both sides sat in
   `read`, a perfect deadlock. `availableData` returns as soon as bytes are
   available. This was invisible in the Python smoke test (which reads
   differently) and only showed up when the real Shell drove the Engine.
2. **A stale example.** After the centring lowering (ADR §Placement), `translate
   ~by:(-10,-10,0)` on an already-centred cube moved it *off* centre — the
   documented fixture was producing a quarter-bore (7607 mm³) instead of a
   through-hole (6429 mm³). The Swift test caught it because it asserts the
   *volume*, which the DSL golden tests (structure only) did not.
3. **SceneKit's default `zFar` of 100 clipped the model.** The fixed camera sat
   ~105 mm from a 20 mm cube, so the far half was cut off and vanished as you
   rotated it — a bug that only appears when you *look at it*. Framing is now
   computed from the mesh's bounding sphere, lives in `OpenVCADKit.CameraFraming`
   (unit-tested, `showsEntirely` for sizes 0.5 mm to 5 m), and the geometry now
   carries per-facet normals so the lighting is right.

## Not verified here

- **The window itself.** This environment is headless, so the AppKit UI compiles
  but its appearance and interaction are unchecked. Everything below the UI is
  tested.
- Rendering quality (materials, camera framing) is a visual judgement.

## Deferred, consistently with ADR §Workers

Memory and capability limits for Models; concurrent/cancellable edits (the pool
is synchronous round-robin); STEP/GLB export from the UI; and the OpenSCAD-import
front-end (CONTEXT.md calls it possible-future).
