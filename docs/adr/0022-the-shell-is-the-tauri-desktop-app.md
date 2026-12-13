# The Shell is the Tauri desktop app; the Swift Shell is removed

The Shell used to be a macOS-only Swift package (`shell/`, ADR-0001, ADR-0011).
The Tauri port in `desktop/` (a Rust backend linking `kernel-host`, and a
TypeScript/CodeMirror frontend) runs on macOS and Windows, which AppKit cannot,
and now has the chat (`desktop/src-tauri/src/chat.rs`, ADR-0021) and the
bundled Engine. Keeping two Shells meant every feature was built twice, so
`shell/` is deleted and `desktop/` is the Shell.

## Consequences

- `OCADKit`, `probe` and the `swift test` job are gone, along with the headless
  end-to-end suite that exercised the real Engine and Kernel. The Rust and OCaml
  suites remain; the desktop app has a frontend build in CI but no equivalent
  end-to-end tests yet.
- ADR-0011's rule that new behaviour be AppKit-free Kit logic no longer applies.
- `docs/specs/` and the ADRs written against the Swift Shell stay as history.
  Where they cite `shell/` paths, `OCADKit`, AppKit or `swift test`, they describe
  the former implementation, and not every feature has been re-checked in the
  desktop app. Features the Swift Shell had that the desktop app may lack include
  a Kernel backend selector (ADR-0015).
- Chat session ids saved by the Swift app under its bundle id are not read by the
  desktop app.
- `desktop/bundle.sh` is the release packager. It builds `OCAD.app` under
  `target/release/bundle/macos/`.
