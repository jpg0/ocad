# The Kernel is a selectable backend behind one trait

`CONTEXT.md` fixes the Kernel's *contract* — a Geometry tree in, a Mesh plus fidelity out — not its *implementation*. ADR-0001 chose vcad for that implementation and ADR-0004 wrapped it in `kernel-host`; ADR-0002 made the Engine↔Kernel boundary a stateless JSON protocol, so the Kernel is already a replaceable process to every other component. This ADR makes the replacement both possible and switchable. `kernel-host/src/kernel.rs` defines a `Kernel` trait plus backend-neutral `Evaluation`, `Fidelity`, and `Degradation` values, implemented by `backends::vcad::Vcad` and `backends::occt::Occt`. A Cargo feature decides which backends are *compiled in* — `vcad` is the default, `occt` adds OpenCascade — so a vcad-only build stays as cheap as before; a binary carrying more than one chooses per invocation with `--backend <name>`, lists them with `--backends`, and defaults to vcad. That is what the Shell's View ▸ Kernel menu drives, so the engine can be switched at runtime without a rebuild. `kernel_host::realize` and `realize_with` are the entry points. The Geometry tree vocabulary (`geometry.rs`), the Engine, and the `scad-import` front-end are unchanged, exactly as ADR-0003/0005 predicted; the only vcad-specific code left in the shared crate is the `Op::to_csg_op` drift check, behind `#[cfg(feature = "vcad")]`. The Kernel response gains a `backend` field so the Shell can show which engine produced a Mesh. The OCCT backend binds `opencascade-sys`, the FFI layer of opencascade-rs, rather than its high-level crate: the tree's `Scale` and `Mirror` need a general affine transform (`gp_GTrsf` via `BRepBuilderAPI_GTransform`) that the high-level wrapper does not expose, and its `Shape` will not hand back a raw `TopoDS_Shape`, so the two layers cannot be mixed. `Mirror` is a Householder reflection built as a `gp_GTrsf`, and `Rotate` composes Z→Y→X to reproduce `vcad_kernel::Solid::rotate` so the backends agree. Rejected: an in-process backend (ADR-0002 keeps the Kernel a separate process), and replacing vcad outright (vcad is the incumbent that provably passes the golden mesh tests; OCCT is added beside it, not swapped in).

## Amendment (2026-10-16): OCCT is the default when it is compiled in

Superseded by ADR-0018: the sentences "`vcad` is the default", "a binary carrying
more than one … defaults to vcad", and the rejected alternative "replacing vcad
outright" no longer hold. `default_backend()` prefers OCCT when the `occt` feature
is compiled in and still returns vcad when it is not, so `default = ["vcad"]`
remains and a vcad-only build is unchanged. Nothing else in this ADR moves: vcad
stays compiled and selectable, the `Kernel`/`Evaluation`/`Fidelity`/`Degradation`
seam is unchanged, `available()` still lists `[vcad, occt]`, `--backend` and
`--backends` behave as described, and the response still carries `backend`. What
changed is not the seam but which side of it a multi-backend binary reaches for by
default, and the tree's growth since this ADR has gone almost entirely to the side
vcad refuses.
