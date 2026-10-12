# The Shell

The native macOS app (ADR-0001): a Swift/AppKit window with an OCaml **editor**
on the left, a live 3D **viewport** on the right, and a **status bar** showing
latency, triangle count and — crucially — fidelity.

```
editor (NSTextView) ──debounced──▶ OpenVCADKit ──▶ Engine pool (warm) ──▶ Kernel ──▶ Mesh
                                         ▲                                            │
                                         └────────────── fidelity/degradations ───────┘
```

## Build and run

The Engine and Kernel must be built first:

```sh
(cd engine && dune build && cargo_dir=.. ; cargo build -p kernel-host)   # Engine (OCaml) + Kernel (Rust)
cd shell && swift run OpenVCADShell
```

The Shell finds the binaries by convention (run it from `shell/`) or via
`OPENVCAD_ENGINE`, `OPENVCAD_LIB`, `OPENVCAD_KERNEL`.

## Layout

| path | what |
|---|---|
| `Sources/OpenVCADKit/Mesh.swift` | binary-STL decode; bounds; volume |
| `Sources/OpenVCADKit/Engine.swift` | warm Engine pool client (framed protocol) |
| `Sources/OpenVCADKit/Kernel.swift` | one-shot Kernel client |
| `Sources/OpenVCADKit/Pipeline.swift` | Model → Engine → Kernel → `Render` |
| `Sources/OpenVCADShell/` | the AppKit app (editor, SceneKit viewport, status) |
| `Sources/probe/` | a tiny CLI over the pipeline, for headless debugging |
| `Tests/OpenVCADKitTests/` | headless end-to-end tests against the real binaries |

`OpenVCADKit` has no AppKit, so its pipeline is fully testable headlessly —
which is how the Shell is verified in CI-like conditions. `swift test` drives
the real warm Engine pool and the real Kernel.

## Notes

- The Engine is a **warm pool** (ADR-0010); one `Pipeline` holds it for the app's
  lifetime, so an edit costs ~3 ms, not a process spawn.
- **Fidelity is shown, not hidden.** A Model that looks right but degraded to
  triangle soup turns the status bar orange and names the degradation (ADR-0005).
- The viewport is SceneKit with a fixed three-quarter camera; `allowsCameraControl`
  gives free orbit.
- The GUI window itself is not verified here (no display); the app compiles and
  its pipeline passes the headless tests. See `../docs/research/shell-spike.md`.
