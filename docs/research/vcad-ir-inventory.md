# `vcad_ir::CsgOp` inventory

Anchors in `third_party/vcad/crates/vcad-ir/src/lib.rs` (3343 lines): `enum CsgOp`
**759** (variants 766–1372); `child_ids` **1385** ("the one authoritative child
list"); `reads_external_data` **1482**; `Document` **2097** (`parameters`
2157–2161, `bindings` 2162–2166, `datums` 2167–2172). Serialized internally
tagged: `#[serde(tag = "type")]` (755). `NodeId = u64` (310), `Vec2` (316),
`Vec3` (392).

**39 variants total; 13 are `#[tool(hidden)]`.**

## Primitives
| Variant | Fields | Line |
|---|---|---|
| `Cube` | `size: Vec3` | 766 |
| `Cylinder` | `radius, height: f64, segments: u32` | 776 |
| `Sphere` | `radius: f64, segments: u32` | 786 |
| `Cone` | `radius_bottom, radius_top, height: f64, segments: u32` | 795 |
| `Torus` | `major_radius, minor_radius: f64, segments: u32` | 810 |
| `Wedge` | `size: Vec3` | 823 |
| `Prism` | `sides: u32, radius, height: f64` | 832 |

`segments = 0` means auto. No `NodeId` children.

## Booleans / transforms
| Variant | Fields | Line |
|---|---|---|
| `Union` / `Difference` / `Intersection` | `left, right: NodeId` | 845/855/865 |
| `Translate` | `child: NodeId, offset: Vec3` | 875 |
| `Rotate` | `child: NodeId, angles: Vec3` (Euler deg, X→Y→Z) | 884 |
| `Scale` | `child: NodeId, factor: Vec3` | 893 |
| `Mirror` | `child: NodeId, plane_origin, plane_normal: Vec3` | 905 |

## Sketch / extrude family (\(\text{sketch\_op}\))
`Sketch2D {origin,x_dir,y_dir:Vec3, segments:Vec<SketchSegment2D>, holes}` (922);
`Text2D` (1065); `Extrude {sketch:NodeId, direction:Vec3, twist_angle, scale_end}` (946);
`Revolve {sketch, axis_origin, axis_dir, angle_deg}` (963);
`Sweep {sketch, path:PathCurve, …}` (1095); `Loft {sketches:Vec<NodeId>, closed}` (1129, N-ary).
`SketchSegment2D` = `Line`\|`Arc` (504); `PathCurve` = `Line`\|`Helix`\|`Cylindrical` (530).

## Patterns / modifiers
`LinearPattern {child,direction,count,spacing}` (976);
`CircularPattern {child,axis_origin,axis_dir,count,angle_deg}` (989);
`Shell {child,thickness}` (1007); `Fillet {child,radius}` (1019);
`Chamfer {child,distance}` (1031);
`EdgeBlend {child, edges:EdgeQuery, profile:BlendProfile}` (1051).
`EdgeQuery` = `All`\|`Near`\|`Direction`\|`Named` (431); `BlendProfile` (469).

## Hidden / orthogonal
`Empty` (842); `ImportedMesh` (1140, inline data → pure);
`StepImport` (1157); `MeshImport` (1178); `PcbBoard` (1190);
`EmbroideryPattern` (1193); `PartInstance` (1207, library part);
`SheetMetalBaseFlangeRect` (1227), `…Polygon` (1254), `SheetMetalEdgeFlange` (1279),
`SheetMetalJog` (1308), `SheetMetalHem` (1333), `SheetMetalBendRelief` (1359).

## External data (`reads_external_data`, 1482)
`true` for exactly **three**: `StepImport` (file on disk), `MeshImport` (file on
disk), `PartInstance` (engine/library resolution + `params`). `ImportedMesh`,
`PcbBoard`, `EmbroideryPattern` are **false** — their data is embedded, so they
are pure functions of the serialized IR. This is why OpenVCAD excludes the three
(ADR §Tree).

## DAG edges (`child_ids`, 1385)
Binary: `Union`/`Difference`/`Intersection`. Unary child: `Translate`, `Rotate`,
`Scale`, `Mirror`, `LinearPattern`, `CircularPattern`, `Shell`, `Fillet`,
`Chamfer`, `EdgeBlend`. Unary sketch: `Extrude`, `Revolve`, `Sweep`.
N-ary: `Loft`. Sheet-metal parent: the four `SheetMetal*` chains. Leaves: all
primitives, `Sketch2D`, `Text2D`, all imports, ECAD/embroidery, empty.
Extra edge sources *outside* `child_ids`: `PartDef.root`, `PartDef.colliders`,
`SceneEntry.root`, `Document.roots` — relevant only if walking the whole graph.

## Parametric features (Document level)
- `parameters: HashMap<String, Parameter>`; `Parameter { value: Expr, unit, min,
  max, description }` (`parameters.rs:104`). `min`/`max` are slider/scrub bounds.
- `Expr` is untagged: `Number(f64)` or `Formula(String)` (`parameters.rs:35`).
  Formulas are parsed, free-variable-analysed, topo-sorted, cycle-checked and
  evaluated in dependency order; constants `pi`/`tau`/`e` (`parameters.rs:332`).
- `bindings: Bindings` = map `BindingKey{node_id, field_path}` → `Expr`,
  serialized `"42:size.x"` (`parameters.rs:164/218`). `resolve_document`
  (`resolve.rs:68`) patches concrete fields in place before the kernel runs, so
  the kernel never sees expressions. Special prefixes patch instances/PCB.
- `datums: HashMap<String, Datum>`; `Datum` = `Plane`\|`Axis`\|`Point`, all
  coordinates `Expr` (`datum.rs:75`), so datums share the parameter environment.
- Zero-cost when empty; old documents deserialize unchanged.

## Conventions
Millimetres (`Vec3` "conventionally millimeters", 388; `CLAUDE.md:467`); Z-up
(`CLAUDE.md:457-464`). Primitive frames are **inconsistent** (cube corner-at-origin;
cylinder/cone z∈[0,height] xy-centred; sphere/torus centred — see ADR §Placement).
Angle units are **mixed**: degrees for `Rotate`/`Revolve`/`CircularPattern`,
radians for `Extrude.twist_angle`, `Sweep.*`, sheet-metal bend angles.

## v1 subset recommendation
Core: `Cube`/`Cylinder`/`Sphere` + `Union`/`Difference`/`Intersection` +
`Translate`/`Rotate`/`Scale`, plus `Mirror` (near-free), plus DSL-level anchors
(not an IR variant). Cheap next: `Cone`/`Torus`. Defer: sketch/extrude/revolve/
sweep/loft, patterns (expressible as repeated transforms), fillet/chamfer/shell/
edge-blend (edge selection), text, sheet-metal, ECAD, embroidery, imports.
Tier order: (1) core + anchors; (2) `Mirror` + `Sketch2D`/`Extrude`;
(3) `Revolve`/patterns/blends; (4) the rest.
