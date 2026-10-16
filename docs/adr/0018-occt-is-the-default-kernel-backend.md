# OCCT is the default Kernel backend when it is compiled in

ADR-0001 chose vcad as the Kernel's implementation and ADR-0004 wrapped it in
`kernel-host`; ADR-0015 made the Kernel a seam with two backends and made vcad the
one a multi-backend binary prefers. Since then the Geometry tree has grown almost
entirely on the side vcad refuses: 2D shapes, both extrusions, `offset`, `resize`,
`projection`, `hull`, `edge_blend`, `affine`, `sweep`, `loft` and `polyhedron` all
fail on the vcad backend with one catch-all error that tells the user to run
`kernel-host --backend occt` (`crates/kernel-host/src/backends/vcad.rs:97-114`).
Text joins that list (ADR-0019). The consequence is that the default has become
the backend that cannot render most of the Modelling DSL: the first thing a Model
does beyond a cube, sphere, cylinder, cone or torus is to fail and ask for a flag,
and the OpenSCAD corpus is measured through OCCT for the same reason
(`docs/openscad-corpus.md:7-9`). ADR-0015 chose vcad as the default because vcad
was the incumbent that provably passed the golden mesh tests; it is still exactly
that, but "incumbent" is no longer the same thing as "the one that works".

`backends::default_backend()` now prefers `Backend::Occt` when the `occt` feature
is compiled in, and keeps returning `Backend::Vcad` when it is not — a `#[cfg]`
inversion and not an unconditional choice, so a vcad-only build still compiles
and still defaults to vcad, and `Backend::parse` still accepts `"occt"` and
`"opencascade"` either way. `available()` is unchanged, still `[vcad, occt]`, so
the Shell's View ▸ Kernel menu lists the same two engines in the same order; what
changes is which one the menu checks and which one `--backends` reports as
`"default"`. The trait seam, the `--backend` flag, the `backend` field in the
response, and the whole Engine and `scad-import` front-end are untouched, which is
what makes this a configuration change rather than a rewrite.

## Consequences

- **vcad stays compiled, selectable and green.** It remains the second backend,
  `--backend vcad` still works, and it still carries the `Op::to_csg_op` drift
  check against `vcad-ir` behind `#[cfg(feature = "vcad")]`
  (`crates/kernel-host/src/geometry.rs:226-317`). Nothing about vcad is deprecated
  by this ADR.
- **The default build does not change.** `default = ["vcad"]` stays, so a plain
  `cargo build -p kernel-host`, `cargo test --workspace` and `cargo build -p
  scad-import` are unchanged, need no OCCT and no FreeType, and still default to
  vcad. The flip only has an effect in a binary built with `occt` — which is the
  build the Shell is developed and used against.
- **Fidelity on the default path changes with it.** The OCCT backend reports
  `Fidelity::Analytic` with no degradations as a constant
  (`crates/kernel-host/src/backends/occt/mod.rs:25-37`), where the vcad backend
  derives all three from the solid (`backends/vcad.rs:16-35`). This is a
  pre-existing gap, named in `docs/occt-backend-plan.md:80-82`, now sitting on the
  default path; it is not fixed here and it is not made invisible: the status line
  still shows the `analytic` it is told, and the gap is recorded as work rather
  than papered over (ADR-0005 rests on that channel being honest).
- **A user's saved backend choice still wins.** The Shell persists
  `openvcad.kernelBackend` and validates it against `available()`; a user who has
  chosen vcad keeps vcad, and this ADR deliberately does not migrate or clear that
  key. Text and the other OCCT-only ops fail loudly for them, and the failure
  names OpenCascade and View ▸ Kernel so the remedy is in the message.
- **The build-order trap gets worse, so it needs a guard rather than a
  paragraph.** `target/debug/kernel-host` is one binary and `AGENTS.md` already
  warns that a later build without the feature overwrites it. Today that only
  removes an option; after this ADR it silently changes what the app renders by
  default and disables every OCCT-only op, which is precisely the "silently
  skipped rather than failed" failure the Shell's OpenCascade test is guarded
  against. The flip therefore ships with a loud guard — something that reports
  that the running Kernel has no OCCT — instead of relying on build order, and
  `AGENTS.md` is rewritten to say what a stale binary now costs.
- **The doc record has to move with it.** `CONTEXT.md`'s Kernel entry,
  `AGENTS.md`'s two descriptions of the Kernel, `shell/README.md`, the status
  block and `--backends` example in `docs/occt-backend-plan.md`, the "needs
  `--backend occt`" sentence in `docs/openscad-corpus.md`, the backend examples in
  `docs/specs/exact-render.md`, and the vcad-only framing of
  `docs/research/vcad-capability-matrix.md` all state or imply the old default.

Rejected: making `occt` a default Cargo feature, so that text and 2D work in a
plain build (every build becomes an OCCT build — about five minutes cold, plus a
FreeType prerequisite — and the cheap incremental path the seam exists to preserve
is gone; ADR-0015's `default = ["vcad"]` is the property being kept, not the
preference order); auto-selecting the backend per tree in the Shell (it hides
which engine produced a Mesh, which is the opposite of the `backend` field's
purpose, and would make `--backend` and its menu control appear not to work);
leaving vcad the default until vcad grows 2D (that is the project ADR-0001 declined
to start, and until it lands the default is the wrong answer for most Models);
deleting the vcad
backend instead of demoting it (ADR-0015's rejected alternative, and it would cost
the drift check that keeps the tree a declared subset of `vcad-ir`).
