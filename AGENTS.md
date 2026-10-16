# AGENTS.md

OpenVCAD is a code-first desktop CAD app: OCaml **Models** evaluate to a
**Geometry tree**, the Rust **Kernel** (vcad) tessellates it to a **Mesh**, and a
macOS AppKit **Shell** shows a live preview.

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
`third_party/opencascade-rs/crates/occt-sys/OCCT`, about five minutes cold.

The Shell needs the Engine and Kernel built first:

```sh
(cd engine && dune build)               # Engine (OCaml)
cargo build -p scad-import
CMAKE_POLICY_VERSION_MINIMUM=3.5 cargo build -p kernel-host --features occt-builtin
(cd shell && swift run OpenVCAD)
```

Build the OCCT-enabled `kernel-host` **last**: `target/debug/kernel-host` is one
binary, so a later `cargo build -p kernel-host` without the feature overwrites it,
and then `--backend occt` fails and the Shell's OpenCascade e2e test is silently
skipped rather than failed. `CMAKE_POLICY_VERSION_MINIMUM=3.5` is required or
CMake refuses OCCT's minimum-version declaration.

## Layout

| path | what |
|---|---|
| `crates/kernel-host` | Rust: Geometry tree → Mesh via the vcad kernel |
| `crates/scad-import` | Rust: `.scad` → Geometry tree front-end |
| `engine/` | OCaml: the Modelling DSL + the warm evaluator pool |
| `shell/` | Swift/AppKit app; `OpenVCADKit` is AppKit-free and headless-testable |
| `third_party/vcad` | pinned submodule (the kernel); its own workspace |
| `docs/adr/` | architecture decisions — read before changing a design |
