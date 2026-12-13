# Spike 1 — does vcad mesh a Geometry tree behind our boundary?

**Question this answers.** ADR §Kernel assumes `vcad` can be consumed behind a thin
helper crate, and ADR §Boundary assumes an immutable Geometry tree can cross that
boundary in place of handles. Neither had ever been built. This spike builds the
thinnest end-to-end path — hand-written Geometry tree (JSON) → helper crate →
vcad B-rep kernel → triangle mesh → binary STL — to find out.

## Pieces

- `third_party/vcad` — vcad pinned as a shallow submodule (ADR §Kernel).
- `crates/kernel-host` — our helper crate. Reads a `Request` on stdin, realizes
  the tree against `vcad_kernel::Solid`, writes STL.
- `docs/geometry-tree.md` — provisional JSON shape of the tree + request/response.
- `fixtures/cube-minus-cylinder.json` — the fixture: one primitive, one boolean.

## Run it

```bash
cargo build -p kernel-host
cargo run -p kernel-host -- out.stl < fixtures/cube-minus-cylinder.json
```

Expect a JSON summary on stdout (vertex/triangle counts) and `out.stl` on disk.

## Results

**The spike passes.** `cargo test -p kernel-host`:

- The vendored `vcad-kernel` **builds from a shallow submodule with no sibling
  `tang`/`phyz` checkouts**. `tang` resolves from crates.io; `phyz` is not in
  `vcad-kernel`'s dependency closure at all. It does hard-pull the physics
  crates (acoustics, EM, neutronics, QCD, photonics, …), so the build is heavy
  but self-contained.
- `fixtures/cube-minus-cylinder.json` (built-in `cargo run`) yields a mesh whose
  signed volume is **6429.6 mm³ against an analytic 6429.2 mm³ (0.006%)**, with a
  bounding box of exactly `x,y ∈ [-10,10]`, `z ∈ [0,20]`, and **zero
  non-manifold edges** — the surface is closed.
- The boundary is data-only end to end: JSON in, STL out, no handles.

## Open questions this spike surfaces

- **Primitive anchoring is not uniform** (see `docs/geometry-tree.md` → *Anchoring*).
  Two wrong fixtures in a row — one lost a quarter-cylinder in XY, the next lost
  the bottom half in Z — both from assuming a centred cube. This is the single
  most likely source of silent wrong geometry in the DSL and needs a decision.
- **Booleans degrade silently** (addressed in ADR §Tree). The infallible
  `union`/`difference`/`intersection` fall back to mesh-CSG (union) or "return
  the target unchanged" (difference/intersection) on a kernel error.
  `crates/kernel-host` now evaluates booleans through `try_boolean_reported`, so
  a failed boolean is an error and a degraded one is reported: the response
  carries `fidelity`, `why_not_brep` and a `degradations` list. The fixture
  reports `analytic` with no degradations.
- **`to_mesh` takes segments, not an angle.** vcad's facade tessellates by
  segment count; `geometry-tree.md`'s `deg` is converted in `segments_for`. The
  per-request quality knob (preview vs export) is real but indirect.
- **The process is one-shot here.** ADR §Boundary's long-lived process is a transport
  change on top of an unchanged, data-only boundary.

## Files

- `crates/kernel-host/src/geometry.rs` — the tree + request/mesh types.
- `crates/kernel-host/src/realize.rs` — tree → `Solid` → `Mesh`.
- `crates/kernel-host/src/stl.rs` — binary STL writer.
- `crates/kernel-host/tests/spike.rs` — volume + closure regression test.
- `fixtures/cube-minus-cylinder.json` — the fixture.

