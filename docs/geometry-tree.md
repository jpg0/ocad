# The Geometry tree

Status: **implemented** (`crates/kernel-host`), per **ADR §Tree**. It is a declared
subset of vcad-ir's `CsgOp` vocabulary in the same flat, `NodeId`-keyed DAG
shape. The earlier nested-tree spike shape is gone.

Per `CONTEXT.md`, the Geometry tree is the immutable, content-hashable value a
Model evaluates to; the single description of a shape that every front-end
produces and the Kernel consumes.

## Why a subset, not vcad's `Document`

`vcad_ir::Document` already is a declarative, mesh-free, serializable CSG DAG —
but it also carries materials, assemblies, ECAD and timelines, which are not "a
shape". Shipping it whole would leak non-geometry state across the boundary and
make every upstream variant our protocol change. Instead the node vocabulary and
semantics are the *same* as `CsgOp`, and the mapping (`Op::to_csg_op`, covered by
a test) is mechanical, so the two cannot drift silently.

Ops that read external data (`StepImport`, `MeshImport`, `PartInstance`) are
excluded by construction: their result is not a pure function of the serialized
tree, so it could not be content-addressed.

## Shape

A tree is a flat map of nodes plus a root id. Flat, not nested, because the same
node can be referenced more than once (DAG sharing) and because subtree
hashing needs it. `nodes` is ordered (`BTreeMap`) so serialization is
deterministic.

```jsonc
{
  "nodes": {
    "1": { "type": "Cube", "size": [20, 20, 20] },
    "2": { "type": "Translate", "child": 1, "offset": [-10, -10, 0] },
    "3": { "type": "Cylinder", "radius": 5, "height": 40, "segments": 0 },
    "4": { "type": "Difference", "left": 2, "right": 3 }
  },
  "root": 4
}
```

Ops (each mirrors the identically named `vcad_ir::CsgOp` variant):

| op | fields |
|---|---|
| `Cube` | `size: [x, y, z]` |
| `Cylinder` | `radius`, `height`, `segments` (0 = auto) |
| `Sphere` | `radius`, `segments` (0 = auto) |
| `Union` / `Difference` / `Intersection` | `left`, `right` (node ids) |
| `Translate` | `child`, `offset: [x, y, z]` |
| `Rotate` | `child`, `angles: [x, y, z]` (degrees, X→Y→Z) |
| `Scale` | `child`, `factor: [x, y, z]` |

A vector is spelled `[x, y, z]` where vcad-ir writes `{x, y, z}`; that is a
serialization detail, not a semantic difference.

## Anchoring (ADR §Placement)

vcad's primitives do not share a local frame, and the tree keeps vcad's
semantics:

- `Cube` is **corner at the origin**, occupying `[0,sx] × [0,sy] × [0,sz]`.
- `Cylinder` rides **+Z, xy-centred**, spanning `z ∈ [0, height]`.
- `Sphere` is **centred at the origin**.

This is a footgun — two spike fixtures were silently wrong before it was
understood. Per ADR §Placement the *Engine* owns the fix: it centres every primitive
on its own bounding-box centre (lowering a centred `cube` to `Cube` + a
`Translate`) and expresses placement with BOSL2-style named **anchors** and
`attach`. None of that reaches the Kernel; by the time a tree arrives here it is
plain `CsgOp`-shaped.

## Requests and responses

A request is a whole tree plus per-request tessellation quality. Quality is
**never** stored in the tree (`CONTEXT.md`, *Tessellation quality*).

```jsonc
// request
{ "tree": <tree>, "tessellation": { "deg": 15 } }

// response — geometry plus fidelity
{
  "ok": true,
  "vertices": 324, "triangles": 648, "stl": "out.stl",
  "fidelity": "analytic",            // analytic | triangle-soup | mesh-only | empty
  "why_not_brep": null,
  "degradations": []                 // [{ op, node, kind, wrong_geometry, message }]
}
```

Fidelity is the load-bearing part. A boolean can *succeed* yet drop to triangle
soup, or fail and silently skip the cut; the infallible operators report
nothing. Booleans here go through `try_boolean_reported`, so a failed boolean is
an error and a degraded one shows up in `degradations` with the responsible
node attached.

## Example (the spike fixture)

`fixtures/cube-minus-cylinder.json`: a 20³ cube moved to `x,y ∈ [-10,10]`,
`z ∈ [0,20]`, bored by a r5/h40 cylinder — signed volume 6429.6 mm³ against an
analytic 6429.2 mm³.
