# AGENTS.md

OpenVCAD is a code-first desktop CAD app: OCaml **Models** evaluate to a
**Geometry tree**, the Rust **Kernel** (vcad or OpenCascade) tessellates it to a
**Mesh**, and a macOS AppKit **Shell** shows a live preview.

- Vocabulary: `CONTEXT.md`. Decisions: `docs/adr/`.
- Component notes: `engine/README.md`, `shell/README.md`, `crates/*/README.md`.

## No comments

**Write no code comments.** No `//`, `///`, `//!`, `(* … *)`, `#`, or block
comments in any source we own — Rust, OCaml, Swift, shell. Names and structure
carry the *what*; the READMEs and ADRs carry the *why*.

Directives are not comments: keep shebangs and `// swift-tools-version:`. Python
docstrings are strings, not `#` comments — leave them.

`third_party/vcad/` is a pinned submodule, not ours — leave it alone.

## Commands

```sh
cargo test --workspace                  # Rust crates
cargo clippy --workspace -- -D warnings
(cd engine && dune test)                # OCaml DSL golden/property tests
(cd shell && swift test)                # headless e2e against real Engine + Kernel
```

Clone with `--recursive` (or `git submodule update --init --recursive`): the
OCCT-enabled kernel builds OCCT 8.0.1 from a nested submodule under
`third_party/opencascade-rs/crates/occt-sys/OCCT`, and FreeType 2.14.3 from
`third_party/freetype` (named to the fork by `OCCT_FREETYPE_DIR` in
`.cargo/config.toml`), which OCCT's text needs and which the build refuses to go
without. About five minutes cold.

The Shell needs the Engine and Kernel built first:

```sh
(cd engine && dune build)               # Engine (OCaml)
cargo build -p scad-import
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build -p kernel-host --features occt-builtin
(cd shell && swift run OpenVCAD)
```

Build the OCCT-enabled `kernel-host` **last, and keep it that way**:
`target/debug/kernel-host` is one binary, so a later `cargo build -p kernel-host`
without the feature overwrites it. That no longer merely removes an option — OCCT
is the default backend when it is compiled in (ADR-0018), so a stale binary
silently renders everything through vcad, fails every 2D op, and makes the Shell's
OpenCascade e2e test skip rather than fail, which is exactly what hides it. The
Shell records a Console warning when the Kernel it launched has no OpenCascade
backend, so that is the symptom to look for.
`CMAKE_POLICY_VERSION_MINIMUM=3.5` is required or CMake refuses OCCT's
minimum-version declaration. `shell/bundle.sh` handles all of this itself when
packaging: it builds `kernel-host` with `--features occt-builtin` and fails
unless the Kernel it is about to bundle reports `occt` in `--backends`, so an
app bundle cannot ship vcad-only.

## Layout

| path | what |
|---|---|
| `crates/kernel-host` | Rust: Geometry tree → Mesh via the selected Kernel backend (vcad or OpenCascade; ADR-0015, ADR-0018) |
| `crates/scad-import` | Rust: `.scad` → Geometry tree front-end |
| `engine/` | OCaml: the Modelling DSL + the warm evaluator pool |
| `shell/` | Swift/AppKit app; `OpenVCADKit` is AppKit-free and headless-testable |
| `third_party/vcad` | pinned submodule (the kernel); its own workspace |
| `third_party/freetype` | pinned submodule: the FreeType OCCT's text is built against |
| `docs/adr/` | architecture decisions — read before changing a design |
