# Product specs

One file per feature: `docs/specs/<feature>.md`. Each is a **PRODUCT.md** — the
behaviour we want and how we would know we got it — written before the code, and
kept true afterwards. Decisions of record live in `docs/adr/`; this directory
holds what the app should *do*.

**Status (2026-12-13).** These specs were written against the Swift Shell, which
ADR §Shell removed. Their behaviour rules still describe what we want, but their
"Where it lives" and "Validation" sections name `OCADKit`, AppKit and
`swift test`, and nobody has checked every feature against the Tauri app. Check
the desktop app before treating a spec as shipped.

A spec is not a plan. It describes behaviour an engineer could implement without
having been in the conversation that produced it, and it says what the feature
deliberately does **not** do, by name.

## Structure

1. **Title and one-line summary.**
2. **Why** — the user-facing problem, in terms of daily-driver usability.
3. **Behaviour** — the detailed rules. Prefer a rule to a description. Cover the
   edge cases: what happens when something is missing, when a document is the
   wrong language, when the user does the thing in the wrong order.
4. **Where it lives** — which part is Rust backend and which is the TypeScript
   frontend in `desktop/`.
5. **Not in this feature** — scope exclusions, named explicitly.
6. **Validation** — how we would know it works: the headless tests that should
   exist, plus any check that genuinely needs a human at the screen.

## The system, so a spec can be grounded

OCaml **Models** (`.ocad` files) evaluate to a **Geometry tree**, the Rust
**Kernel** tessellates it to a **Mesh**, and a Tauri desktop **Shell** shows a live
preview. OpenSCAD `.scad` documents go through a Rust front-end (`scad-import`)
which produces the same Geometry tree, skipping the Engine.

- `desktop/` is the Shell: a Tauri app with a Rust backend in `desktop/src-tauri`
  and a TypeScript frontend in `desktop/src`.
- **ADR §Documents** puts documents in tabs, each with a language decided by extension.
  A `.scad` document renders by running `scad-import --to json` and handing the
  tree to the Kernel. The buffer is the source of truth for *editing*; since the
  2026-10-15 amendment the file is also re-read when its identity changes and the
  document is unedited.
- **ADR §Documents**: a Model is an `.ocad` file, edited one at a time.
- **ADR §Kernel**: the Kernel backend is a seam. The Swift Shell had View ▸ Kernel to
  pick it; the desktop app shows the backend in use but has no selector yet.
- **ADR §Kernel**: OCCT is the default Kernel backend when it is compiled in; vcad
  stays compiled and selectable, and a vcad-only build still defaults to vcad.
- **ADR §Tree**: fidelity is explicit. A Model that renders degraded says so;
  nothing is silently wrong.
- **ADR §Facets** (amended): `$fn`/`$fa`/`$fs` are read for curved primitives and the
  importer warns when the deferral would change the shape. Those warnings are
  plain strings on `Imported::warnings`.

Vocabulary is fixed by `CONTEXT.md`: **Model**, **Modelling DSL**, **Geometry
tree**, **Kernel**, **Engine**, **Shell**, **Mesh**, **Tessellation quality**
(never `$fn`, "resolution" or "facets" as our own concept), **Anchor**,
**Attach**, **Document**, **OpenSCAD front-end**.

## Ground rules

- **No code comments** anywhere in the repo. Names carry the *what*; specs and
  ADRs carry the *why*.
- **Ground every claim in the code.** Cite the file for behaviour you assert. If
  you cannot verify something, write that it is unverified rather than guessing —
  a spec that asserts something false is worse than one that admits a gap.
- **State a decision as a requirement**, not as an option. Where a decision was
  made in interview it is settled; work out its consequences rather than
  reopening it.
- **Name the exclusions.** A feature's boundaries are as much of the spec as its
  behaviour.
