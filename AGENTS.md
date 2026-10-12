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

The Shell needs the Engine and Kernel built first:

```sh
(cd engine && dune build)               # Engine (OCaml)
cargo build -p kernel-host -p scad-import
(cd shell && swift run OpenVCAD)
```

## Layout

| path | what |
|---|---|
| `crates/kernel-host` | Rust: Geometry tree → Mesh via the vcad kernel |
| `crates/scad-import` | Rust: `.scad` → Geometry tree front-end |
| `engine/` | OCaml: the Modelling DSL + the warm evaluator pool |
| `shell/` | Swift/AppKit app; `OpenVCADKit` is AppKit-free and headless-testable |
| `third_party/vcad` | pinned submodule (the kernel); its own workspace |
| `docs/adr/` | architecture decisions — read before changing a design |
