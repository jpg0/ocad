# OpenVCAD

A code-first desktop application for designing 3D objects with an OpenSCAD-like workflow: edit a Model as OCaml code, see a live 3D preview.

## Language

**Model**:
A user-authored OCaml program, written in the Modelling DSL, that evaluates to a Geometry tree; saved as a UTF-8 `.ocad` file.
_Avoid_: Script, design, project file

**Modelling DSL**:
The OCaml-embedded vocabulary (primitives, transforms, booleans, extrusions) in which a Model is written.
_Avoid_: SCAD, scripting language

**Geometry tree**:
The immutable, content-hashable value a Model evaluates to; the single description of a shape that every front-end produces and the Kernel consumes.
_Avoid_: Scene graph, CSG tree, AST

**Kernel**:
The geometry engine (in Rust) that turns a Geometry tree into a Mesh. Two implementations are compiled in selectably — vcad and OpenCascade (ADR-0015) — and a build carrying both uses OpenCascade by default (ADR-0018).
_Avoid_: Backend, CAD engine

**Engine**:
The OCaml process that evaluates Models and brokers requests to the Kernel.
_Avoid_: Server, backend

**Shell**:
The native macOS application (editor, viewport, controls) that the user sees.
_Avoid_: Frontend, GUI process

**Mesh**:
The tessellated triangle result of evaluating a Geometry tree, used for preview and export.
_Avoid_: Render, model output

**Tessellation quality**:
The resolution at which the Kernel approximates curved surfaces when producing a Mesh; chosen per request (preview vs export), never stored in the Geometry tree.
_Avoid_: $fn, resolution, facets

**shape**:
The abstract, pure value the Modelling DSL builds; the pre-flattening form of a Geometry tree, one value per Model.
_Avoid_: solid, object, part, node

**Anchor**:
A named point on a Geometry-tree node (BOSL2's `TOP`, `BOTTOM`, `LEFT`, `CENTER` family) that a child is placed against.
_Avoid_: handle, port, attachment point

**Ink box**:
  The union of a string's glyph outlines, each placed at its pen position — the box `Anchor` places text by, rather than the advance or em box. The Engine computes it from the font's metrics table and translates the node; the Kernel is never asked where anything is.
  _Avoid_: bounding box, em box, advance box

**Metrics table**:
  The bundled font's per-glyph advance and ink box, generated from the font by the Kernel's `gen-text-metrics` binary and checked in as `engine/lib/text_metrics.ml` (ADR-0020). Its numbers are FreeType's 26.6 values at `ppem = 4800`, so the Engine's arithmetic reproduces the Kernel's pen positions.
  _Avoid_: font cache, glyph table

**Attach**:
The operation that places a child at a parent's named Anchor, with spin and orient; it compiles to a transform and never reaches the Kernel.
_Avoid_: snap, mount

**Document**:
A tab in the Shell: either a Model (`.ocad`) or an OpenSCAD script (`.scad`), edited and rendered in its own language. The Shell holds one or more, one per tab.
_Avoid_: buffer, file

**OpenSCAD front-end** (scad-import):
The front-end that converts `.scad` source into a Geometry tree (or a Modelling DSL Model); a standalone Rust tool the Shell drives to render an OpenSCAD document and, on request, to convert one to a Model. It supports a declared subset and refuses the rest by name, never silently.
_Avoid_: SCAD compatibility mode
