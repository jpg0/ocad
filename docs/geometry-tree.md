# The Geometry tree (spike protocol, v0)

> Status: **provisional**. This is the throwaway shape for the first end-to-end
> spike, not the settled protocol. It exists so the Engine↔Kernel boundary can
> be exercised before ADR-0002's final shape is committed.
>
> **Superseded by ADR-0005.** vcad already ships the type this doc hand-rolls:
> `vcad_ir::Document` / `vcad_ir::CsgOp`, a declarative, mesh-free,
> serde-serializable IR — as a **flat `NodeId`-keyed DAG**, not the nested tree
> below. It is what vcad's own evaluator consumes, and vcad already does
> structural, per-root content-addressing over it. ADR-0005 adopts that
> vocabulary and shape in a declared subset. The nested tree below survives only
> as the spike's local fixture and is *not* the settled protocol.

Per `CONTEXT.md`, the **Geometry tree** is the immutable, content-hashable
value a Model evaluates to; it is the single description of a shape that every
front-end produces and the Kernel consumes.

For the spike we serialize it as JSON. Two properties matter and are
deliberately kept cheap here:

1. **Content-addressability** — the same tree must serialize to the same bytes,
   so the Kernel can cache subtrees by hash (ADR-0002). Keys are ordered and
   floats are formatted canonically.
2. **Front-end neutrality** — nothing here is OCaml- or Shell-specific, so the
   later OpenSCAD import and the Engine both target this one type.

## Node shape

Every node is a tagged object. A tree is a node.

```jsonc
// Primitives. NOTE: these anchorings mirror vcad's today and are NOT uniform —
// see "Anchoring" below. The settled DSL must either adopt these or normalize.
{ "cube":     { "size": [20, 20, 20] } }              // corner at origin: [0,sx]x[0,sy]x[0,sz]
{ "cylinder": { "radius": 5, "height": 40 } }         // axis = +Z, XY centred on axis, z in [0,height]
{ "sphere":   { "radius": 8 } }                       // centred at origin

// Booleans (n-ary for union/intersection, base+list for difference)
{ "union":        { "of": [ <node>, <node>, ... ] } }
{ "intersection": { "of": [ <node>, <node>, ... ] } }
{ "difference":   { "base": <node>, "subtract": [ <node>, ... ] } }

// Transforms
{ "translate": { "by": [10, 0, 0], "child": <node> } }
{ "rotate":    { "deg": [0, 0, 45], "child": <node> } }
{ "scale":     { "by": [1, 1, 2], "child": <node> } }
```

## Requests and responses

The Kernel is stateless (ADR-0002): a request carries a whole tree; nothing
but data crosses the boundary.

```jsonc
// request
{ "tree": <node>, "tessellation": { "deg": 15 } }

// response (happy path)
{ "mesh": { "vertices": [[x,y,z], ...], "triangles": [[i,j,k], ...] } }

// response (failure) — a bad tree or a Kernel assertion is per-request, never fatal
{ "error": { "kind": "kernel", "message": "..." } }
```

`tessellation` is per-request (preview vs export) and is **never** stored in the
tree — see the *Tessellation quality* entry in `CONTEXT.md`.

## Anchoring (decided — ADR-0006)

The Kernel's primitives do not share a local frame. Measured from
`vcad-kernel-primitives` and confirmed empirically by the spike:

- `cube` sits **corner at the origin**, occupying `[0,sx] × [0,sy] × [0,sz]`.
- `cylinder` rides the **+Z axis, XY-centred**, spanning `z ∈ [0, height]`.
- `sphere` is **centred at the origin**.

This is a footgun: a cube and a cylinder written with "the same" coordinates do
not overlap the way a user expects, and a boolean silently removes the wrong
volume (the spike's first two fixtures were each wrong for this reason). Per
**ADR-0006**, the Engine normalizes every primitive to be centred on its
bounding-box centre, and placement is expressed with BOSL2-style named anchors
and `attach` rather than raw coordinates. The nested shape above predates that
decision and does not yet model anchors.

## Example (the spike fixture)

Cube minus cylinder — the fixture that proves primitives, a boolean, and
STL/3MF output in one pass:

```json
{
  "difference": {
    "base": { "cube": { "size": [20, 20, 20] } },
    "subtract": [ { "cylinder": { "radius": 5, "height": 40 } } ]
  }
}
```
