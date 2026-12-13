# Three-part architecture: Rust Kernel, OCaml Engine, Swift Shell

**Superseded (2026-12-13)** by ADR-0022: the Shell is now the Tauri app in `desktop/`, and the Swift package is removed.

The Kernel is the existing vcad B-rep library (Rust), not a new OCaml kernel; writing robust B-rep booleans is a multi-year effort. OCaml owns the Modelling DSL and evaluation (the Engine). The Shell is native macOS (Swift/AppKit), chosen for platform fit over a single-language OCaml GUI.
