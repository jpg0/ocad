# AGENTS.md

OCAD is a code-first desktop CAD app: OCaml **Models** evaluate to a
**Geometry tree**, the Rust **Kernel** (vcad or OpenCascade) tessellates it to a
**Mesh**, and a Tauri desktop **Shell** shows a live preview.

- Vocabulary: `CONTEXT.md`. Decisions: `docs/adr/`.
- Component notes: `engine/README.md`, `crates/*/README.md`.

## No comments

**Write no code comments.** No `//`, `///`, `//!`, `(* … *)`, `#`, or block
comments in any source we own — Rust, OCaml, shell. Names and structure
carry the *what*; the READMEs and ADRs carry the *why*.

Directives are not comments: keep shebangs. Python
docstrings are strings, not `#` comments — leave them.

`third_party/vcad/` is a pinned submodule, not ours — leave it alone.

## Commands

```sh
cargo test --workspace                  # Rust crates
cargo clippy --workspace -- -D warnings
(cd engine && dune test)                # OCaml DSL golden/property tests
(cd desktop && npm ci && npm run build) # typecheck and build the frontend
```

Clone with `--recursive` (or `git submodule update --init --recursive`): the
OCCT-enabled kernel builds OCCT 8.0.1 from a nested submodule under
`third_party/opencascade-rs/crates/occt-sys/OCCT`, and FreeType 2.14.3 from
`third_party/freetype` (named to the fork by `OCCT_FREETYPE_DIR` in
`.cargo/config.toml`), which OCCT's text needs and which the build refuses to go
without. About five minutes cold.

The Shell bundles the Engine, so build it first, then package the app:

```sh
(cd engine && dune build)               # Engine (OCaml)
(cd desktop && ./bundle.sh)             # target/release/bundle/macos/OCAD.app
```

`kernel-host` builds with `occt-builtin` by default (ADR-0018), so plain builds
include both OpenCascade and vcad with OCCT as the default backend. To build
vcad-only as the exception, pass `--no-default-features --features vcad`.
The Shell links `kernel-host` with `occt-builtin` (`desktop/src-tauri/Cargo.toml`),
so an app bundle always carries OpenCascade.

## Layout

| path | what |
|---|---|
| `crates/kernel-host` | Rust: Geometry tree → Mesh via the selected Kernel backend (vcad or OpenCascade; ADR-0015, ADR-0018) |
| `crates/scad-import` | Rust: `.scad` → Geometry tree front-end |
| `engine/` | OCaml: the Modelling DSL + the warm evaluator pool |
| `crates/mcp` | Rust: the `ocad-mcp` server the chat uses to render, verify and slice, plus `dsl_guide` and `request_feature` |
| `desktop/` | Tauri app (Rust backend, TypeScript/CodeMirror frontend): the Shell |
| `third_party/vcad` | pinned submodule (the kernel); its own workspace |
| `third_party/freetype` | pinned submodule: the FreeType OCCT's text is built against |
| `docs/adr/` | architecture decisions — read before changing a design |
