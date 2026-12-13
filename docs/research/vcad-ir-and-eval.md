# Does vcad already have our Geometry tree?

**Question.** `CONTEXT.md` defines the Geometry tree as "the immutable,
content-hashable value a Model evaluates to; the single description of a shape
that every front-end produces and the Kernel consumes." We provisionally
invented our own JSON tree (`docs/geometry-tree.md`). Does `vcad` already have
such a type we should adopt instead?

**Short answer.** Yes, and it is `vcad_ir::Document` / `vcad_ir::CsgOp` in
`crates/vcad-ir` — a serializable, declarative, DAG-shaped feature/CSG IR that
is exactly the value vcad's own evaluator consumes. vcad also already does
per-subtree content-addressing (`vcad-eval`'s root fingerprint cache), so
ADR §Boundary's big assumption is not novel. The main structural difference from our
spike is that vcad's IR is a **DAG keyed by `NodeId`**, not a nested tree. The
recommendation at the end is **wrap/compile to it rather than invent a parallel
type**, with the wire format being a declared subset of vcad-ir.

All paths below are relative to
`/Users/jpg/src/openvcad/third_party/vcad/`. Version: v0.10.0 (branch `main`).

---

## (a) What `vcad-ir` is

**It is a declarative, serializable feature/CSG DAG — not a B-rep.** Its own
module doc says so outright:

`crates/vcad-ir/src/lib.rs:1-7`
```rust
//! Intermediate representation for the vcad CAD ecosystem.
//!
//! This crate defines the DAG-based IR that represents parametric CAD models.
//! It is shared between the Rust and TypeScript sides of the vcad ecosystem.
//!
//! The IR is purely declarative — no mesh data, just a graph of operations.
//! Evaluation (meshing) is handled separately by the engine.
```

**It is separable and light.** `crates/vcad-ir/Cargo.toml:13-20` depends only
on `serde`, `serde_json`, an internal `vcad-tool-derive` proc-macro, and an
*optional* `ts-rs` (TypeScript binding generation). It does **not** depend on
the kernel, so adopting it does not drag in `vcad-kernel`.

### Top-level types

- **`Document`** (`lib.rs:2094-2221`) — "the `.vcad` file format." Holds the
  whole IR DAG plus everything beside it:
  - `version: String`, `nodes: HashMap<NodeId, Node>` (`lib.rs:2099-2102`),
    `materials`, `part_materials`, `roots: Vec<SceneEntry>`;
  - optional scene/lighting (`scene`), assembly (`part_defs`, `instances`,
    `joints`, `mates`, `ground_instance_id`), ECAD (`schematic`, `pcb`),
    molecule, `parameters`/`bindings`/`datums`, `clearance_specs`,
    `constraints`, `analysis_studies`, `drawing`, `timeline`, `hardware`,
    and `source: Option<DocumentSource>`.
- **`Node`** (`lib.rs:1589-1601`) — `{ id: NodeId, name: Option<String>, op: CsgOp }`.
- **`CsgOp`** (`lib.rs:750-1373`) — the operation enum, `#[serde(tag = "type")]`,
  i.e. JSON is `{"type":"Cube", ...}`. Variants include primitives (`Cube`,
  `Cylinder`, `Sphere`, `Cone`, `Torus`, `Wedge`, `Prism`), booleans (`Union`,
  `Difference`, `Intersection`), transforms (`Translate`, `Rotate`, `Scale`,
  `Mirror`), sketch/extrude family (`Sketch2D`, `Text2D`, `Extrude`, `Revolve`,
  `Sweep`, `Loft`), patterns (`LinearPattern`, `CircularPattern`), modifiers
  (`Shell`, `Fillet`, `Chamfer`, `EdgeBlend`), imports (`ImportedMesh`,
  `StepImport`, `MeshImport`), `PartInstance`, PCB, embroidery and sheet-metal
  ops. **This is a parametric feature tree AND a CSG tree at once** — the two
  are not distinguished; booleans are ops like any other.
- **`NodeId = u64`** (`lib.rs:309-310`); operands are referenced by id
  (`#cfg_attr(ts, type="number")] child/left/right/sketch/parent: NodeId`).

**So it is neither a B-rep IR nor an AST.** B-rep lives in
`vcad_kernel::Solid`; the IR is the declarative description the kernel is asked
to realize.

### Serializable? Yes — via serde, with helpers

Every type carries `#[derive(... Serialize, Deserialize)]`. There are explicit
round-trip helpers and a round-trip test:

`crates/vcad-ir/src/lib.rs:2544-2553`
```rust
/// Serialize to JSON string.
pub fn to_json(&self) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(self)
}
/// Deserialize from JSON string.
pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
    serde_json::from_str(json)
}
```

There is also `#[cfg(feature = "ts-rs")]` generating TypeScript bindings for
every IR type (`lib.rs:3291-3342`), which is direct evidence the type is
already used as a wire format across a language boundary (Rust ⇄ TS).

### The DAG vs tree distinction (important for us)

Our `docs/geometry-tree.md` builds a **nested tree** (`{"union":{"of":[...]}}`).
vcad-ir is a **flat map of nodes referencing each other by `u64` id**. The
crate is explicit that DAG sharing is a feature, and it exposes one
authoritative operand walk:

`crates/vcad-ir/src/lib.rs:1382-1384`
```rust
/// This is the one authoritative child list: the match is exhaustive on
/// purpose (no wildcard arm), so adding a variant that references another
/// node is a compile error until it is listed here. Consumers that walk
/// the DAG for correctness — the evaluation cache's structural
/// fingerprint in particular — must use this rather than a local match,
/// because a missed operand there is a silently stale result.
```

There is also `CsgOp::child_ids_mut` (`lib.rs:1433`) for renumbering a
subgraph, and `CsgOp::reads_external_data` (`lib.rs:1482-1527`) which marks
ops (`StepImport`, `MeshImport`, `PartInstance`) whose result is **not a pure
function of the serialized IR** — a direct statement of the content-addressing
precondition.

---

## (b) The vcad evaluation pipeline

Documented pipeline: **source → `Document` (IR) → `Solid` (B-rep) → mesh**.

1. **Front end: `vcad-loon` — source text → `Document`.**
   `crates/vcad-loon/src/lib.rs:1-4`:
   ```rust
   //! Bridge between loon programs and vcad-ir Documents.
   //! Evaluates `.vcad` loon source files and converts the resulting
   //! `Value::Adt` tree into a `vcad_ir::Document`.
   ```
   `eval_vcad` (`lib.rs:33`) and `eval_vcad_parametric` (`lib.rs:55`) return a
   `Document` (the latter also recovers `parameters`/`datums`/`bindings`).
   Note: `vcad-loon` is `publish = false` and pins an unpublished `loon-lang`
   git rev (`crates/vcad-loon/Cargo.toml:9-16`).

2. **Evaluator: `vcad-eval` — `Document` → `Solid` → mesh.**
   `crates/vcad-eval/README.md` calls it the "Canonical document evaluator for
   vcad IR." `crates/vcad-eval/src/lib.rs:1-5`:
   ```rust
   //! This crate provides a single, authoritative implementation of the vcad
   //! document evaluator. It walks the IR DAG, calls vcad-kernel operations,
   //! and produces triangle meshes ready for rendering.
   ```
   `evaluate_document(doc, opts) -> EvaluatedScene` is the entry point
   (`lib.rs:37-40`, `evaluate.rs:67`). It resolves parameters/bindings, then
   walks the DAG (`evaluate_op_timed` in `evaluate.rs:578`), calling kernel ops
   (`Solid::union`/`difference`/`intersection` at `evaluate.rs:702/734/744`,
   transforms, fillets, etc.), and tessellates each root with `s.to_mesh(segments)`
   (`evaluate.rs:189`, `evaluate.rs:299`). `EvalOptions.mesh_segments`
   (`lib.rs:101-105`) is the per-request tessellation knob — it is **not** in
   the IR, matching our Geometry-tree rule.
   For exact exports there is `evaluate_root_solids(doc) -> Vec<RootSolid>`
   (`evaluate.rs:465`), which never tessellates and preserves the B-rep "where
   the operation chain allows it".

3. **Kernel: `vcad-kernel` — `Solid` (B-rep).** The facade's own doc
   (`crates/vcad-kernel/src/lib.rs:3-16`) describes `Solid` as "the primary
   interface for creating and manipulating 3D geometry using B-rep
   representation."

There is no separate hand-written design doc beyond the crate docs above, but
the pipeline is unambiguous from the code: loon → `Document` → per-node kernel
`Solid`s → per-root mesh. The spike note
`docs/research/spike-1-kernel-boundary.md:34-36` already flagged the one
mismatch with our protocol: vcad tessellates by **segment count**
(`to_mesh(segments)`), not an angular tolerance.

---

## (c) The on-disk `.vcad` document format

**A `.vcad` file is the IR itself** (or a source form that evaluates to it).
`crates/vcad-ir/src/file_io.rs:1-7` documents three formats:

```rust
//! - v0.1 JSON — direct JSON `Document`
//! - v0.2 VCode — token-efficient text format
//! - v0.3 loon — loon language source code
```

`file_io.rs:22-29` defines `VcadFormat { Json, VCode, Loon }`, detected by
content (`file_io.rs:380-389`): `{` → JSON, `[`/`;` → loon, else VCode.

The committed `.vcad` files in the repo are the **v0.1 JSON `Document`**
directly. E.g. `usb_3v3_regulator_board.vcad` begins:

```json
{"version":"0.1","nodes":{"1":{"id":1,"name":"PCB Board","op":{"type":"PcbBoard",...
```

The CLI loader confirms it (and that a newer CRDT form exists):
`crates/vcad-cli/src/main.rs:1705-1737` (`load_vcad_document_raw`):
`FileFormat::V1Json` → `vcad_ir::Document::from_json(json)`;
`FileFormat::V2Crdt` → `CrdtDocument::load` then
`vcad_app::materializer::materialize(&crdt).document`; `Unknown` → VCode.
(There is also a v0.4 CRDT op-log format in `crates/vcad-crdt`, but its
materialized output is still a `Document`.)

The `vcad export in.vcad out.stl` path is `main.rs:977-1027`
(`export_file`): load a `Document`, `evaluate_document` to meshes, then write
STL/GLB/STEP/URDF by extension; `.loon` output is `Document → to_loon`
(`main.rs:1029-1033`). `vcad import-step` writes a `Document` too.

**Caveat for us.** Raw `Document` JSON is *not* byte-canonical: `Document`
holds `HashMap`s (notably `nodes: HashMap<NodeId, Node>`, `lib.rs:2102`), whose
iteration order is randomized per map instance. The vcad team hit and fixed
exactly this — `docs/native-sim-m0.md:166-170`:

> **`document_hash` must not hash a `HashMap`'s iteration order.** … hashing a
> plain `to_string` made a document hash differently from *itself*.

So "the `.vcad` file" is not a content hash of itself; vcad layers
canonicalization on top (see (d)).

---

## (d) Does vcad content-address subtrees?

Yes — **in `vcad-eval`'s cache, per scene root**, which is exactly the
subtree-addressing ADR §Boundary wants. It is *not* in `vcad-ir` itself.

**Per-root fingerprint.** `crates/vcad-eval/src/cache.rs:1-34` is explicit:

```rust
//! Content-addressed cache of evaluated root geometry.
//! A scene root's tessellated mesh is a pure function of three things: the
//! IR subgraph under the root, the tessellation settings, and the kernel
//! build that evaluated it. [`root_fingerprint`] hashes exactly those ...
```

`root_fingerprint(root, nodes, settings) -> Option<RootKey>`
(`cache.rs:97-168`):

- Walks the subgraph in **canonical post-order**, **renumbering nodes to their
  position in the walk** (`cache.rs:109-132`), so node ids and names do not
  perturb the key. It deliberately reuses `CsgOp::child_ids` (the "one
  authoritative child list") and refuses any subgraph containing a
  `reads_external_data` op.
- Hashes with **SHA-256** (`cache.rs:38`, `134-167`) over: a domain tag, the
  `KERNEL_ID`, the tessellation `segments` and sheet-metal flag, `VCAD_NO_*`
  env knobs, and each op re-serialized via `serde_json::to_vec`
  (`cache.rs:153-159`).
- `KERNEL_ID` (`cache.rs:47-54`) is `vcad-eval/<version>/<target arch>/<source
  hash>`, the source hash computed by `build.rs` over the kernel/IR/evaluator/
  `tang` sources.
- `RootKey` is the hex SHA-256; `RootMeshCache`/`DiskMeshCache`/`MemoryMeshCache`
  store meshes under it (`cache.rs:61-92`, `336-499`). There is even a portable
  bundle + import path (`cache.rs:790-856`).

This is precisely "the Kernel caches subtrees by content hash, cache
disposable" from ADR §Boundary. Note the documented limit (`cache.rs:31-34`): only
the **mesh** is cached, never the B-rep (`Solid` has no serialized form).

**Document-level hash.** Separately, `crates/vcad-ffi/src/train.rs:237-293`
has `document_hash(doc) -> String`, "a stable content hash of a document"
(FNV-1a over a **key-sorted** canonical JSON rendering of the `Document`;
`canonicalize` at `train.rs:263-293`). It is semantic (parse-then-reserialize),
not textual, and has a test that it is independent of `HashMap` iteration order
(`train.rs:1161-1186`). It is used to detect "the model was edited under a
trained policy," not for kernel caching.

**Takeaway.** Content-addressing exists, but *not* as canonical bytes of the
IR. vcad canonicalizes structurally (renumber + canonical post-order + sorted
keys) at the point of hashing. Our spike's "same tree must serialize to the
same bytes" (`docs/geometry-tree.md:14-17`) is one way to get there; vcad's
structural canonicalization is another, and it is field-proven.

---

## (e) Boolean fidelity / silent degradation

**Yes — a boolean can silently degrade a real B-rep `Solid` to mesh-only or
triangle-soup, and the primary high-level path does not surface it.**

`crates/vcad-kernel/src/provenance.rs:14-25` states it plainly:

| Tier | `can_export_step()` | What STEP export writes |
|---|---|---|
| `SolidFidelity::Analytic` | `true` | Real analytic faces |
| `SolidFidelity::TriangleSoup` | **`true`** | Thousands of one-triangle planar facets |
| `SolidFidelity::MeshOnly` | `false` | Nothing — `NotBRep` |

The middle row is "the one that bites": a mesh-CSG fallback is re-wrapped as a
topologically valid triangle-soup B-rep, so `can_export_step()` returns `true`
and STEP export *succeeds* with facet soup. Degradation is also contagious
(`provenance.rs:27-29`; `DegradeReason::SoupOperand`, `api.rs:149-154`).

The `Fidelity` enum itself lives in `vcad-kernel-booleans`
(`crates/vcad-kernel-booleans/src/api.rs:106-124`): `Analytic` vs
`TriangleSoup`. `BooleanResult` is always a `BRep` variant (`api.rs:66-77`), so
**"is it a B-rep?" no longer distinguishes real from degraded** — `Fidelity`
does.

### How a caller detects it

The **infallible** methods swallow errors into geometry: `Solid::union`
degrades a failed boolean to a mesh merge; `Solid::difference`/`intersection`
on failure **return the target unchanged** (the cut silently does not apply) —
`crates/vcad-kernel/src/lib.rs:505-530`, `596-634`.

The **fallible/reported** API is where detection lives:

- `Solid::try_union`/`try_difference`/`try_intersection` (`lib.rs:532-555`);
  the docs warn: *"`Ok` is not a promise the result is still a real B-rep."*
- `Solid::try_boolean_reported(...) -> Result<(Solid, Option<DegradeEvent>), BooleanError>`
  (`lib.rs:566-577`): `Ok((solid, None))` = true B-rep; `Ok((solid, Some(event)))`
  = succeeded but degraded.
- On any returned `Solid`: `Solid::fidelity() -> SolidFidelity`
  (`lib.rs:1925-1948`), `Solid::degradations() -> &[DegradeEvent]`
  (`lib.rs:1954-1956`), `Solid::wrong_geometry_events()`
  (`lib.rs:1964-1968`, filters `LossKind::is_wrong_geometry` — skipped cuts,
  mesh merges, mesh-operand concat), and `Solid::why_not_brep() -> Option<String>`
  (`lib.rs:1978-2000`). `LossKind`/`DegradeEvent` are in `provenance.rs:82-197`.

**What vcad's own evaluator does with it.** `vcad-eval` evaluates booleans with
the *infallible* methods (`evaluate.rs:702/734/744`), so `evaluate_document`
does **not** return an error on degradation. It does record provenance: after
each node, `attribute_losses(node_id, &mut result)` calls
`Solid::attribute_to(node_id)` (`evaluate.rs:2501-2505`, `507-508`), stamping
the responsible node onto each loss so a warning can name *which* of 30 nodes
degraded. `EvaluatedPart.solid: Option<Solid>` (`lib.rs:288-295`) is the escape
hatch — a caller that wants fidelity must inspect `part.solid` (and gets
`None` on a cache hit, where the B-rep isn't retained). The CLI's STEP writer
is the consumer that actually checks:
`write_step_strict` (`crates/vcad-cli/src/main.rs:1432-1513`) refuses
mesh-only roots by name, then warns (or, with `--strict-brep`, errors) on every
root whose `why_not_brep()` is `Some`. Our spike note already flagged this gap
(`docs/research/spike-1-kernel-boundary.md:37-39`).

**Implication for OpenVCAD.** If the Kernel returns only a mesh, boolean
degradation is invisible to us — a Ø12 bore can arrive as faceted triangle
soup with no signal. The Engine↔Kernel response needs a fidelity field
(per-part `fidelity` + `why_not_brep`), or boolean ops must be evaluated via
`try_boolean_reported` and the resulting `DegradeEvent`s serialized.

---

## Recommendation: should OpenVCAD's Geometry tree BE vcad-ir, wrap it, or stay independent?

**Wrap / compile to it; do not define a second geometry type, and do not
re-export `vcad_ir::Document` directly as our wire type.** Concretely: keep a
small, front-end-neutral Geometry-tree type of our own whose node vocabulary
and semantics are *the same* as vcad-ir's `CsgOp`, and treat every difference
as a serialization detail of a mapping layer in the helper crate.

### Why not "stay independent"

- **vcad-ir already is the thing we defined.** Declarative, mesh-free,
  serde-serializable, front-end-neutral, with a per-request tessellation knob
  held outside the tree — this is `Document` + `CsgOp` exactly
  (`lib.rs:1-7`, `2094-2221`, `cache.rs:1-34`). Maintaining a parallel type
  means maintaining a parallel mapping anyway, plus every future op we add
  twice.
- **vcad already does subtree content-addressing** the way ADR §Boundary wants
  (`cache.rs:97-168`), including the canonical post-order that makes it
  order- and id-independent. We would be reimplementing a solved problem.
- **The op coverage is far richer than our spike** (sketches/extrude/revolve/
  sweep/loft, patterns, fillets/edge-blend, sheet metal, imports). Diverging
  forces us to either lose those or write conversions per op.

### Why not "BE it" (re-export `Document` as our Geometry tree)

- **`Document` is more than a shape.** It carries materials, scene/lighting,
  assemblies, joints, ECAD, molecules, constraints, drawings, timelines,
  hardware, provenance. A Geometry tree is "the single description of a shape";
  a `Document` is a whole project. Shipping the whole `Document` across the
  boundary re-introduces exactly the coupling ADR §Boundary's "nothing but data"
  boundary is meant to keep clean.
- **It is variant-heavy and unstable.** `CsgOp` includes `PcbBoard`,
  `EmbroideryPattern`, `ImportedMesh`/`StepImport`/`MeshImport` (which
  `reads_external_data` says are *not* pure functions of the IR —
  `lib.rs:1482-1527`), and hidden variants. A content-addressed Geometry tree
  must exclude the external-data ops by construction; `Document` includes them.
- **Boundary stability.** `Document`/`CsgOp` is a large evolving surface. If we
  adopt it wholesale, every upstream variant addition is our protocol change.
  A declared subset we control is safer, and ADR §Kernel already frames vcad as a
  pinned third-party behind *our* helper crate.
- **Our spike's nested-tree shape is the wrong data model to push.** vcad-ir is
  a flat `NodeId`-keyed DAG with sharing and one authoritative operand list
  (`lib.rs:1382-1384`); a nested `{"union":{"of":[...]}}` tree cannot express
  DAG sharing and makes subtree hashing awkward. If we adopt vcad's vocabulary,
  adopt the DAG shape too.

### The shape I recommend

1. **Geometry tree = the `CsgOp` vocabulary in a flat, id-keyed DAG**, with the
   same `serde(tag="type")` tagging and the same units (mm), plus the same
   "one authoritative child list, exhaustive match" discipline. That makes the
   mapping to `vcad_ir::CsgOp` mechanical and testable.
2. **Declare the subset.** v1 needs the primitive/boolean/transform/sketch-op
   variants; exclude external-data ops (`StepImport`/`MeshImport`) or model
   them as an explicit, non-cacheable escape. Record *why* the excluded ops are
   excluded (they break purity, per `reads_external_data`).
3. **Adopt structural content-addressing, not byte-canonical JSON.** Either
   mirror vcad's recipe (canonical post-order + node renumbering + sorted keys
   + SHA-256, `cache.rs:97-168`/`train.rs:237-293`) or, simpler, hash the
   Engine-produced bytes but obtain them from a canonicalizing serializer.
   `docs/native-sim-m0.md:166-170` is a cautionary tale: hashing a Rust
   `HashMap`'s iteration order makes a document hash differ from *itself*.
4. **Keep tessellation quality out of the tree** (already our rule, matches
   `EvalOptions.mesh_segments`, `lib.rs:101-105`).
5. **Add fidelity to the response.** Have the Kernel evaluate booleans via
   `try_boolean_reported` and return each part's `fidelity` + `why_not_brep`
   (or the `DegradeEvent` list), so ADR §Boundary's "Mesh back" does not silently
   hide a degraded B-rep (`lib.rs:557-577`, `provenance.rs:14-34`). This is the
   one place vcad gives us useful machinery we should absolutely reuse.

### Honest uncertainties

- **I did not find a formal spec doc for the Geometry tree in vcad**; the
  crate docs, `file_io.rs`, and the `Document` doc comment are the
  authoritative descriptions. There may be prose under `packages/docs` or
  `docs/` I did not exhaust (I searched `docs/*.md` for hash/IR/cache terms;
  results were design notes, not a format spec).
- **The `.vcad` format has at least four on-disk shapes** (v0.1 JSON, v0.2
  VCode, v0.3 loon, v0.4 CRDT), all materializing to `Document`. I did not
  verify whether CRDT's materialization is byte-stable; if we ever consume
  CRDT, treat that as an open question.
- **Subtree addressability is per *root*, not per arbitrary interior node, in
  the shipping cache.** `root_fingerprint` hashes a whole root's subgraph; vcad
  does not expose a public "hash any node's subtree" API that I found. Our
  "cache subtrees by hash" ambition is achievable with the same technique but
  is not something we can call today.
- **I did not read `vcad-app`'s materializer**, which sits between CRDT and
  `Document`; I am inferring its role from `main.rs:1711-1720` only.

---

### Citation index

- `crates/vcad-ir/src/lib.rs` — `Document` (2094), `CsgOp` (750), `Node`
  (1589), `NodeId` (309), `child_ids` (1385), `reads_external_data` (1482),
  `to_json`/`from_json` (2544).
- `crates/vcad-ir/Cargo.toml` — deps (13-20).
- `crates/vcad-ir/src/file_io.rs` — formats (1-7, 22-29), detection (380).
- `crates/vcad-loon/src/lib.rs` — source→Document (1-4, 33, 55).
- `crates/vcad-eval/src/lib.rs` — evaluator contract (1-5),
  `evaluate_document` (37-40), `EvalOptions.mesh_segments` (101-105),
  `EvaluatedMesh`/`EvaluatedPart` (247-295).
- `crates/vcad-eval/src/evaluate.rs` — booleans (702/734/744),
  `evaluate_root_solids` (465), `RootSolid` (446), `attribute_losses`
  (2501), `blend_result` (554).
- `crates/vcad-eval/src/cache.rs` — content-addressed cache (1-34),
  `root_fingerprint` (97-168), `KERNEL_ID` (47-54), `RootKey` (61-92),
  bundles (790-856).
- `crates/vcad-cli/src/main.rs` — `export` (80-91, 977-1027), loader
  (1694-1737), `write_step_strict` (1432-1513).
- `crates/vcad-kernel/src/lib.rs` — `Solid` (311), infallible booleans
  (505-530), fallible/reported (532-577), provenance accumulation (596-719),
  `can_export_step` (1911), `fidelity` (1925), `degradations` (1954),
  `wrong_geometry_events` (1964), `why_not_brep` (1978), `attribute_to` (2008).
- `crates/vcad-kernel/src/provenance.rs` — tiers (14-34), `SolidFidelity`
  (42-74), `LossKind` (82-138), `DegradeEvent` (165-197).
- `crates/vcad-kernel-booleans/src/api.rs` — `BooleanError` (20), `Fidelity`
  (116-134), `DegradeReason` (142-188).
- `crates/vcad-ffi/src/train.rs` — `document_hash` (237-293).
- `crates/vcad-crdt/src/lib.rs` — CRDT doc model (1-13).
- `docs/native-sim-m0.md:166-170` — HashMap-order hashing pitfall.
- `docs/research/spike-1-kernel-boundary.md:34-39` — prior known gaps
  (segment-count tessellation; hidden boolean degradation).
