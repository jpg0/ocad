# 3MF export

The Shell writes the Mesh it already holds as a minimal, conformant 3MF — a
hand-rolled stored ZIP, a welded mesh, one default colour, three metadata values
— and when the mesh is not manifold it writes the file anyway and says so
loudly.

## Why

STL is a dead end for the file you hand a printer. It has no unit, no colour and
no provenance, and every slicer in use prefers 3MF. Our users come from OpenSCAD,
which writes 3MF: an inspected export from the OpenSCAD 2026.03.01 installed at
`/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD` is three **deflated** parts,
`unit="millimeter"`, a single `<object type="model">` with a direct `<mesh>`, a
`basematerials` colour `#F9D72CFF`, `Title`/`Application`/`CreationDate`
metadata, and production UUIDs. It has no thumbnails, no PrintTicket and no
components tree. That is the bar: a file a slicer accepts, from a Shell that
today can only offer `exportSTL`
(`shell/Sources/OpenVCADShell/AppDelegate.swift:845`).

**ADR-0004 defers 3MF export, so shipping this requires an amendment.** ADR-0004
reads: "Operations vcad lacks (e.g. 2D offset, hull, minkowski, 3MF export) are
deferred from v1 rather than reimplemented; fork only if a deferred gap becomes
necessary." The amendment must record four things.

1. The deferral is about the **Kernel** producing 3MF from a Geometry tree, and
   it stands: `crates/kernel-host` gains nothing and the protocol is unchanged.
2. The Shell's export is a different operation on a different value — packaging
   a Mesh the Kernel has already returned. It does not reimplement a vcad
   operation, so the "fork only if a deferred gap becomes necessary" clause is
   untouched.
3. The container is hand-rolled in Swift with no new dependency, so ADR-0004's
   "thin helper crate" boundary is unchanged. `shell/Package.swift` declares no
   external dependencies, and Foundation has no ZIP writer: its only compression
   is the raw codecs of `NSDataCompressionAlgorithm`, whose Zlib case is
   documented as raw DEFLATE per RFC 1951 — a stream, not a container. The
   precedent for writing one by hand is the ~55-line stored ZIP in the pinned
   submodule (`third_party/vcad/apple/VcadApp/Sources/VcadApp/UsdzExport.swift:104-164`),
   a file we may read and may not modify.
4. The consequence: an exported file can carry nothing the Mesh does not have —
   one object, one colour, no components tree, no materials. A 3MF that wants
   those is the deferred vcad gap and would need the Kernel.

Without the amendment, ADR-0004 contradicts the code in the one place a future
reader looks before adding a Kernel-side export.

The second half of the problem is fidelity. Our `Mesh` is **not welded**:
`Mesh(binarySTL:)` appends three fresh vertices per triangle
(`shell/Sources/OpenVCADKit/Mesh.swift:33-49`), so no edge is shared and no
manifold test is possible. 3MF Core §4.1 requires a `type="model"` mesh to have
manifold edges, consistent triangle orientation and outward-facing normals, so
the export must weld before it can even ask the question. And when the answer is
"no", the right move is neither refusal nor silence: refusing strands a user
whose mesh the Kernel says is fine, and silence is the lie ADR-0005 exists to
forbid. The export welds, tests, and — when the test fails — writes the file and
surfaces the failure.

## Behaviour

### The parts, exactly three

The package is a ZIP with exactly three entries, in this order:

| entry | part |
|---|---|
| `[Content_Types].xml` | OPC content types |
| `_rels/.rels` | package relationships |
| `3D/3dmodel.model` | the 3D Model part |

Entry names are **relative** (`3D/3dmodel.model`); part names inside XML are
**absolute** (`/3D/3dmodel.model`). Getting that backwards is the classic 3MF
bug, so both spellings are pinned here.

3MF Core §2.1.1 Table 2-1 makes the 3D Model part REQUIRED and everything else
OPTIONAL; §2.2.3 recommends the model part's name be `/3D/` plus a `.model`
segment. Three parts is therefore the minimum conformant 3MF, and it is what we
write. Verified on this machine: a hand-built package with exactly these three
entries, a stored-only ZIP, and a model part declaring only the core namespace
was read back by OpenSCAD 2026.03.01 as `Convex: yes`, 12 triangles.

Every entry is **stored** (method 0). §1.1 permits it: "Files within the ZIP
archive that represents a 3MF document MUST use the compression method `Deflate`
… or be `stored uncompressed`". Stored keeps the writer to one code path, and
OpenSCAD's importer accepts a stored package (verified by repacking OpenSCAD's
own deflated export as stored and importing it).

The ZIP carries no ZIP64, no extra fields, no data descriptors and no archive
comment: each part is built in memory, so its size and CRC-32 are known before
the header is written. Timestamps are fixed at DOS `date = 0x0021` (1980-01-01)
and `time = 0`, so the same mesh and the same creation instant produce a
**byte-identical** file — the property the round-trip test compares, and the
reason the writer takes the creation instant as a parameter rather than reading
the clock itself.

### The model XML

This is the whole model part, with the mesh elided:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<model xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" unit="millimeter">
  <metadata name="Title" preserve="1">cube.scad</metadata>
  <metadata name="Application" preserve="1">OpenVCAD</metadata>
  <metadata name="CreationDate" preserve="1">2026-10-15T03:07:30Z</metadata>
  <resources>
    <basematerials id="1">
      <base name="Default" displaycolor="#217399FF"/>
    </basematerials>
    <object id="2" name="cube.scad" type="model" pid="1" pindex="0">
      <mesh>
        <vertices>
          <vertex x="-5.0" y="-5.0" z="-5.0"/>
        </vertices>
        <triangles>
          <triangle v1="6" v2="5" v3="7"/>
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="2"/>
  </build>
</model>
```

Each `<vertex>` and `<triangle>` is on its own line. Rules, and the reason for
each:

- **One namespace only**, the core namespace of §C.3. We declare no extension
  namespace, because we write nothing from one. In particular we do **not**
  declare the production extension and write no `p:UUID`, unlike OpenSCAD: a
  production UUID identifies a build chain we are not part of, and §2.3.1 makes
  a namespace declaration a statement that the extension is used.
- `unit="millimeter"`. §3.4 gives `unit` the default `millimeter`, so omitting
  it would mean the same thing; we write it because a unit that is only implied
  is exactly the silent assumption this project rejects. Our Mesh is in
  millimetres: the corpus comparisons are mm³ (`docs/openscad-corpus.md:268`) and
  a `cube ~size:(v 20. 20. 20.)` renders to bounds ±10
  (`shell/Tests/OpenVCADKitTests/PipelineTests.swift:63-65`).
- No `xml:lang`. §2.3.5 makes it optional and the only free-text values are a
  file name and two fixed strings.
- `<metadata>` for `Title`, `Application` and `CreationDate`, in that order,
  each with `preserve="1"`. All three are well-known names in §3.4.1 Table 3-1,
  and §3.4.1 forbids two elements with the same name, so these are the only
  three.
  - `Title` is the document's name (`Document.name`,
    `shell/Sources/OpenVCADShell/Documents.swift:50`): the file's last path
    component, or the suggested name, or `Untitled.ocad`/`Untitled.scad`
    (`shell/Sources/OpenVCADKit/DocumentLanguage.swift:21`).
  - `Application` is exactly `OpenVCAD` — never a string that names or
    impersonates OpenSCAD, which is what §3.4.1's `Application` is for. It
    carries no version suffix: the value must be identical whether the Shell
    runs from `OpenVCAD.app` or as the bare binary `swift run` starts
    (`shell/README.md:45-49`), and only the bundle has
    `CFBundleShortVersionString` (`shell/Info.plist`).
  - `CreationDate` is the moment of the export, UTC, ISO-8601, second precision,
    no fractional seconds — the same shape OpenSCAD writes.
- `<resources>` then `<build>`, the two children §3.4 requires, with `<build>`
  last and `<item objectid>` referencing an object defined above it (§3.4
  requires forward-only definition; §3.4.3.1 requires `objectid` and forbids
  outputting an object no `<item>` references).
- One `<basematerials id="1">` with one `<base name="Default" displaycolor="#217399FF"/>`.
  §5.1 requires both attributes on `<base>` and §5.1.1 the `#RRGGBBAA` form. The
  colour is the OpenVCAD badge blue — `Badge.openvcad`, sRGB
  (0.13, 0.45, 0.60) at `shell/Sources/OpenVCADShell/Documents.swift:126`,
  rounded per channel to 8-bit hex — so the exported default material is the
  same blue the editor badge uses for a Model, not OpenSCAD's yellow.
- One `<object id="2" type="model" pid="1" pindex="0">` with a direct `<mesh>`
  and no components: the object carries the material, which §4 requires
  (`pid` is REQUIRED when `pindex` is present). `id="2"` with the material at
  `id="1"` mirrors OpenSCAD's own numbering, and ids need only be unique and
  positive (§3.4.2, `ST_ResourceID` < 2^31). `name` repeats `Title`, so a
  slicer's object list shows the document's name rather than a fixed string.
- `<build>` has no `<item transform>`, so the mesh is written in the Model's own
  coordinates even when it lies outside the positive octant. §3.3 says a model
  SHOULD be in the positive octant; translating it would silently move the
  geometry away from what the viewport shows, which ADR-0005 forbids. The
  coordinates are right-handed with z up, which §3.1 requires and the Shell
  already assumes.

Coordinate formatting: each coordinate is Swift's `Float` description — the
shortest decimal that reads back as the same `Float`, which is exactly what
§4.1 means by "SHOULD NOT use more precision than the error generated in their
calculations". It is locale-independent, and §2.3.2 rule 5 requires en-US
decimal data. Exponent notation is legal (`ST_Number` is `xs:double` restricted
by a pattern that accepts `1e-05`) and `-0.0` is legal; `nan` and `inf` are
**not** — the pattern rejects them. A Mesh with a non-finite coordinate is
therefore not exportable: the writer throws rather than emit a document that
violates §2.3.2 rule 3, and the Shell reports it through the existing export
error path.

The XML is UTF-8 with an encoding declaration, no DTD (§2.3.2 rules 1 and 2).

### Welding

Welding is pure mesh logic and lives in the Kit, next to the other Mesh
properties, in `shell/Sources/OpenVCADKit/Mesh.swift` — not in the 3MF file —
because it is a property of a Mesh, not of a container.

Two vertices are the same vertex when their three `Float` coordinates have
identical **bit patterns**. The key is the raw 32-bit pattern triple, not a
rounded or epsilon-compared position.

The reason is that this weld is not inventing sharing, it is *recovering* it.
The Kernel's own Mesh is indexed — `Mesh { vertices: Vec<[f64; 3]>, triangles:
Vec<[u32; 3]> }` (`crates/kernel-host/src/geometry.rs:339-340`) — and the STL
writer de-indexes it by looking up the same vertex for every triangle that
shares it (`crates/kernel-host/src/stl.rs:13-16`). The identical `f64` therefore
becomes the identical `Float` bytes every time, so an exact-bit weld
reconstructs the Kernel's indexing and nothing more. A tolerance weld in the
Shell would be a *second*, invisible tolerance applied after the Kernel's, able
to merge a genuinely thin wall that the Kernel deliberately kept apart. §4.1
does say a producer SHOULD collapse "very closely proximal" vertices, and we
decline: the OCCT backend already does that in Rust at 1e-6
(`crates/kernel-host/src/backends/occt/mod.rs:579`), and the Shell cannot know
which tolerance the Kernel applied.

Measured on this machine with the real binaries, exact-bit welding of the
de-indexed STL reproduces closed surfaces with zero open edges:

| mesh | triangles | welded vertices | open edges |
|---|---|---|---|
| `fixtures/cube-minus-cylinder.json`, vcad | 648 | 324 | 0 |
| `fixtures/cube-minus-cylinder.json`, occt | 120 | 60 | 0 |
| sphere r=10, `deg 15`, vcad | 528 | 266 | 0 |
| sphere r=10, `deg 2`, vcad | 32,040 | 16,022 | 0 |
| sphere r=10, `deg 2`, occt | 38,044 | 19,024 | 0 |

Welding also drops triangles whose three indices are not distinct after the
weld — the same rule the OCCT backend already applies in Rust
(`crates/kernel-host/src/backends/occt/mod.rs:605-609`) — and counts them. That
makes welding **idempotent**: welding a welded mesh changes neither the vertices
nor the triangle count, and drops nothing further. The vertices and triangles in
the file are the welded ones; the Mesh the viewport holds is untouched, because
the preview and STL export have no use for sharing and would pay for it on every
keystroke.

The Kit exposes this as one call on `Mesh`, returning the welded mesh plus the
counts the export needs to talk about:

```swift
public struct MeshTopology {
    public let welded: Mesh
    public let droppedDegenerateTriangles: Int
    public let openEdges: Int
    public let overusedEdges: Int
    public let inconsistentEdges: Int
    public var isManifold: Bool
}

extension Mesh { public func topology() -> MeshTopology }
```

### The manifold test

The test is the definition in §4.1, counted rather than asserted, so the failure
can be described:

1. Weld, and drop degenerate triangles.
2. Walk the welded triangles and count **directed** edges: for `(a, b, c)` add
   `(a, b)`, `(b, c)`, `(c, a)`, and keep each undirected edge's total.
3. `openEdges` — undirected edges seen exactly once. These are the holes, gaps
   and open edges §4.1 says a model mesh must not have.
4. `overusedEdges` — undirected edges seen three or more times. These are the
   non-manifold junctions.
5. `inconsistentEdges` — among the undirected edges seen exactly twice, those
   **not** traversed once in each direction. This is §4.1's "Consistent Triangle
   Orientation": "if Triangle1 has vertices ABC and Triangle2 has vertices DEF
   and Triangle1 and Triangle2 share the AB/DE edge, then it MUST be the case
   that vertices A=E and vertices B=D".

Keeping step 5 to edges used by exactly two triangles is what makes the three
counts say three different things: a missing triangle produces open edges and no
orientation complaint, a flipped triangle produces orientation complaints and no
open edges, and a duplicated triangle produces overused edges. Measured on the
welded unit cube of `shell/Tests/OpenVCADKitTests/STLTests.swift:5-23`:

| cube | open | overused | inconsistent |
|---|---|---|---|
| intact | 0 | 0 | 0 |
| one triangle removed | 3 | 0 | 0 |
| one triangle flipped | 0 | 0 | 3 |
| one triangle duplicated | 0 | 3 | 0 |

`isManifold` is true when all three counts are zero. It is a **necessary** test,
not a certificate: §4.1 also wants outward-facing normals, and an unfused union
of two overlapping closed solids passes all three counts while being wrong
geometry. Outward-facing normals are covered separately and cheaply by the sign
of `Mesh.volume` (`shell/Sources/OpenVCADKit/Mesh.swift:63-75`), because §4.1
says meshes with negative volume "will not be printed (or will become voids)".
Self-intersection is a §4.1 SHOULD and is not tested.

Cost: one pass over the triangles, a dictionary of at most 3 × triangles keys
for the weld and another for the edges — O(T) time and O(T) memory, run once per
export on the render queue (`AppDelegate.swift:870`), never per keystroke. For
scale, the interview records a corpus model at 27,498 triangles — not verifiable
in this checkout, where the corpus is absent — and the repo's own largest
recorded model is 44,516 (`docs/openscad-corpus.md:268`). As an upper bound, the
identical algorithm in Python welded and orientation-checked a 32,040-triangle
sphere in 46 ms and a 38,044-triangle one in 59 ms; Swift's typed `Dictionary`
is expected to be faster, which is unverified here.

### The degradation

The writer returns the file, the triangle count and a list of plain-string
degradations, the same shape as `Render.degradations`
(`shell/Sources/OpenVCADKit/Pipeline.swift:6`). The strings are exact:

| condition | string |
|---|---|
| open or overused edges | `the Mesh is not manifold: <o> open edges and <x> edges shared by more than two triangles` |
| inconsistent orientation | `the Mesh is not consistently oriented: <i> edges are traversed the same way by both of their triangles` |
| negative volume | `the Mesh is inside-out (volume <v> mm³)`, `<v>` at 4 decimal places |
| degenerate triangles dropped | `37 degenerate triangles were dropped` / `1 degenerate triangle was dropped` |
| no triangles | `the Mesh has no triangles` |

The render's own degradations — the Kernel's messages, which are what
`Render.degradations` carries today (`Pipeline.swift:71-75`) — are appended after
these, unchanged, so the list describes the whole file and not just its
packaging. Note what is *not* in that list: the OpenSCAD front-end's ADR-0009
warnings never reach `Render.degradations`, and the Shell drops them entirely
(no reference to `warnings` exists under `shell/Sources`). Carrying them is not
this feature; making them visible is the console's.

Where it surfaces, and in what words. The Kit owns the sentences above; the
Shell composes one line from them, exactly as it composes the render line today
(`AppDelegate.swift:562-569`):

- clean: `exported 648 triangles to cube.3mf`
- degraded: `exported 648 triangles to cube.3mf — degraded: the Mesh is not
  manifold: 12 open edges and 6 edges shared by more than two triangles`

The clean line has the same shape as the STL export's status text
(`AppDelegate.swift:874-875`), so the two exports read alike. The degraded line
goes to the **console** as an error-severity entry, one per export, and to the
one-line status field (`AppDelegate.swift:442-464`) in `.systemOrange` — the
surface ADR-0005 and ADR-0011 already turn orange for a degraded render. A
degraded export is never reported with the clean line. The file itself is always
written; the degradation says what is wrong with it, not that it failed.

One note of honesty about the console. `docs/specs/console.md` now specifies it —
its widget, its retention and its severity vocabulary — so this spec does not
decide those; it decides only that this message reaches the console at error
severity, in the entry shape that spec defines. Nothing under `shell/Sources`
matches `console` yet, so the requirement is testable today against the status
field, where degradations already live, without waiting for the console to
arrive.

### Naming and the save panel

File ▸ Export 3MF…, with key equivalent ⌥⇧⌘E (Export STL… is ⇧⌘E,
`AppDelegate.swift:299`; nothing else in the menus uses ⌥⇧⌘E). It opens its own
`NSSavePanel`, a sheet on the window, constructed exactly as the STL panel is
(`AppDelegate.swift:853-861`):

```swift
panel.title = "Export 3MF"
panel.nameFieldStringValue = "model.3mf"
panel.allowedContentTypes = [UTType(filenameExtension: "3mf") ?? .data]
panel.canCreateDirectories = true
```

**The two exports do not share a panel.** A panel's `allowedContentTypes` pins
the format, and one panel whose format depended on what the user typed into the
name field would make the bytes in the file a consequence of a text field — the
silently-wrong pattern ADR-0005 rejects. Two commands, two panels, one shared
private helper for the parts they genuinely have in common (present the sheet,
write, report).

The suggested name is `model.3mf`, mirroring STL's `model.stl`
(`AppDelegate.swift:855`); it is not derived from the document name, and neither
is STL's — changing STL's naming is out of scope here. We also do **not** adopt
the `.model.3mf` double extension that §2.2.1 recommends for design models. It
is a SHOULD, the ecosystem in practice still uses plain `.3mf` (OpenSCAD writes
it, and it is what a slicer's file dialog expects), and §2.2.1 itself notes the
single extension "remains common in the field".

`UTType(filenameExtension: "3mf")` resolves to a **dynamic** identifier on this
machine (`dyn.ah62d4rv4ge8xg5pg`, unlike `stl`, which resolves to
`public.standard-tesselated-geometry-format`). A dynamic type carries no
filename tag, so a panel given it cannot enforce the extension and would happily
write 3MF bytes into a name the user typed as `.stl`. This feature therefore
also declares the type: `shell/Info.plist` gains a `UTImportedTypeDeclarations`
entry for extension `3mf` conforming to `public.data`, so the panel resolves a
declared type with a real tag. Nothing else about `Info.plist` changes, and the
document types it claims for opening (`.ocad`, `.scad`) are untouched — we
export 3MF, we do not claim it.

The toolbar keeps one Export button, and it keeps exporting STL
(`AppDelegate.swift:371-376`); a format picker in the toolbar is not in this
feature.

### What the export re-renders

`Pipeline.export3MF(source:language:to:)` mirrors `exportSTL`
(`Pipeline.swift:93-107`): it re-renders from the document's source and language
at `Pipeline.exportTessellationDeg` (2.0°, versus the preview's 15.0°,
`Pipeline.swift:33-34`) and then writes the file. So the two exports agree on
geometry and the saved facets are printer-ready while the viewport stays fast,
and a Model and an OpenSCAD script take the same path — the export does not know
which language it shows, exactly as the STL export does not
(`shell/README.md:105-109`).

### Edge cases

- **Nothing has rendered, or the mesh is empty.** The same guard STL uses
  (`AppDelegate.swift:846-852`): the export is refused, no panel appears, and
  the status field reads `nothing to export yet` in `.systemOrange`. The menu
  item is already disabled in this state by `validateMenuItem`
  (`AppDelegate.swift:214-215`), so the guard is the belt to that braces.
- **The document rendered, then its text broke.** `lastMesh` is only set by a
  successful render (`AppDelegate.swift:572-578`) and is not cleared by a failed
  one, so the guard can pass while the current source does not render. The panel
  appears, the export's own re-render fails, and the failure surfaces through
  the existing `report(_:while:)` alert with `while: "export"` and a red status
  field (`AppDelegate.swift:878-880`). This is exactly STL's behaviour today and
  it is deliberately unchanged: an export that fails to render is an error, not
  a degradation, and nothing is written.
- **A successful render that the Kernel refuses.** Unreachable: `kernel-host`
  fails with `kernel produced an empty mesh` rather than returning one
  (`crates/kernel-host/src/main.rs:49-51`), so a `Render` always has triangles.
  The writer is still total for an empty Mesh — it emits a well-formed package
  with an empty `<mesh>` and reports `the Mesh has no triangles` — because a
  writer that traps on an input its own tests can construct is a landmine.
- **A non-finite coordinate.** Throws; reported as an export error. See above.
- **A part larger than 4 GiB.** Throws rather than truncating a `UInt32` size
  field. Practically unreachable — a 32,040-triangle model is a couple of
  megabytes of XML — but silent truncation is the failure mode that must not
  exist.
- **A Model in either language.** Nothing in the export depends on the language;
  the only difference is which front-end produced the Geometry tree.

## Where it lives

Per ADR-0011, all of the logic is `OpenVCADKit`, and the AppKit side is wiring.

| piece | home | what |
|---|---|---|
| welding, the manifold counts, `MeshTopology` | `shell/Sources/OpenVCADKit/Mesh.swift` | pure mesh logic beside `bounds` and `volume`; testable without a file, a Kernel or a container |
| the stored ZIP | `shell/Sources/OpenVCADKit/Zip.swift` | CRC-32 and the local/central/end headers; knows nothing about 3MF |
| the parts, the XML, the verdict | `shell/Sources/OpenVCADKit/ThreeMF.swift` | `ThreeMF.write(_ mesh:title:created:) throws -> ThreeMFExport`, carrying `data`, `triangles` and `degradations` |
| the re-render | `shell/Sources/OpenVCADKit/Pipeline.swift` | `export3MF(source:language:to:)`, beside `exportSTL` |
| the command, the panel, the line | `shell/Sources/OpenVCADShell/AppDelegate.swift` | a menu item, an `NSSavePanel`, one `status.stringValue` and one console entry |

`Zip.swift` is written fresh rather than lifted from the submodule precedent: it
takes a list of entries instead of one, and it has no 64-byte alignment padding,
because that padding is USDZ's requirement and not 3MF's. `VcadApp` is not
linked and not modified.

The Shell's part is small enough to be verified by reading it, which matters
because `OpenVCADShell` has no tests (`shell/README.md:122-123`).

## Not in this feature

- **The Kernel writing 3MF.** `crates/kernel-host` is untouched and ADR-0004's
  deferral stands, as amended. Nothing in the protocol changes.
- **Thumbnails**, package or object (§6.1, optional in Table 2-1). Also the
  `jpeg`/`png`/`texture` defaults in `[Content_Types].xml` that only exist to
  serve them.
- **PrintTicket.** Optional, device-specific, and nothing in the Shell has an
  opinion about a printer.
- **The OPC Core Properties part** (`docProps/core.xml`). Optional in Table 2-1;
  the same facts are in `<metadata>`, which §3.4.1 defines for exactly this.
- **Components, assemblies, multiple objects, and build arrangement.** One
  object, one build item, no `<item transform>`.
- **Materials beyond one default colour**: no textures, no material extension
  namespace, no per-triangle or per-vertex properties (`p1`/`p2`/`p3`), and no
  colour from the Model. The Geometry tree is a shape (ADR-0005 excludes the
  materials that `vcad_ir::Document` carries), and the Mesh holds only vertices
  and triangles (`Mesh.swift:4-15`), so there is no colour to carry.
- **The production extension and `p:UUID`**, which OpenSCAD writes and we
  deliberately do not.
- **Deflate.** Stored only. §1.1 permits it and it removes a whole code path.
- **ZIP64**, streaming archives and archive comments.
- **Reading 3MF.** Import is a different feature, and it would need a
  Geometry-tree op for imported meshes, which ADR-0005 excludes on purpose.
- **Unit conversion.** Millimetres, declared, no scaling.
- **The `.model.3mf` double extension** of §2.2.1.
- **A shared panel or a toolbar format picker**, and any change to the STL
  export's behaviour, naming or panel.
- **Welding outside the export path.** The preview Mesh and the STL export keep
  the unwelded Mesh they have today.

## Validation

Headless, in `swift test`, in a new
`shell/Tests/OpenVCADKitTests/ThreeMFTests.swift` (the existing `STLTests.swift`
keeps its cases). The Engine and Kernel must be built, skipped with a message
otherwise, as `PipelineTests` does (`PipelineTests.swift:19-22`).

1. **Round trip.** Export a known mesh, unzip the data in the test, and assert:
   exactly three entries with the names in the table above and no others; each
   entry's compression method is 0 (read the local headers); `[Content_Types].xml`
   has exactly the two `Default` elements and the content-type strings from
   §C.1 and OPC; `_rels/.rels` has one `Relationship` with Id `rel0`, the
   StartPart type of §C.2 and Target `/3D/3dmodel.model`; the model part parses,
   its root is `<model>` with `unit="millimeter"` and only the core namespace,
   its three `<metadata>` elements have the pinned names, values and `preserve`,
   the `basematerials` colour is `#217399FF`, the object is `type="model"` with
   `pid="1" pindex="0"`, and `<build>` has one item referencing it. Spot-check a
   vertex and a triangle against the input.
2. **Byte determinism.** Two exports of the same mesh with the same `created`
   instant are byte-identical, and the same mesh with a different instant
   differs only in the `CreationDate` element.
3. **Welding.** A hand-built cube of 36 unwelded vertices welds to 8, with
   `isManifold` true and all three counts zero. Welding is idempotent:
   `mesh.topology().welded.topology()` has the same welded mesh, the same counts
   and nothing further dropped. The unwelded input keeps 36 vertices — the weld
   does not mutate it.
4. **Degradations fire, on purpose.** A cube with one triangle removed reports
   open edges, `isManifold == false`, and the exact `the Mesh is not manifold: …`
   sentence with the right counts — and the file is still written, still unzips,
   and still holds the surviving triangles. A cube with one triangle's winding
   flipped reports inconsistent orientation, not open edges. A mesh with a
   repeated vertex index reports the dropped-degenerate sentence with the right
   singular or plural wording. An empty Mesh reports `the Mesh has no triangles`
   and still produces a well-formed package. Each case asserts the sentence
   exactly, not a prefix.
5. **A real model is clean.** Through the `Pipeline`, render and export the Model
   `cube ~size:(v 20. 20. 20.) () -- cylinder ~radius:5. ~height:40. ()` — the
   source `PipelineTests` already uses (`PipelineTests.swift:27-30`), and the
   same shape as `fixtures/cube-minus-cylinder.json` — and assert `degradations`
   is empty. This is the case measured above at 648 (vcad) and 120 (occt)
   triangles with zero open edges; it is the regression that catches an
   exact-bit weld that stops reproducing the Kernel's indexing.
6. **Cost at scale.** Export a sphere at the export tessellation — 32,040
   triangles on vcad, 38,044 on occt — with no degradations, inside a wall-clock
   budget generous enough not to be flaky and tight enough to catch an O(T²)
   test or a per-triangle allocation storm. The measured Python upper bound
   above is the floor for the budget, not the target.
7. **Ground truth: the real OpenSCAD reads it back.** Write the file, then run
   the installed OpenSCAD over a generated script that does
   `import("<the file>")` and assert it exits 0, reports the same triangle count
   we wrote, and prints no parse error. Two details verified while writing this
   spec: OpenSCAD **cannot** take a `.3mf` as its input file (`openscad -o
   out.stl model.3mf` fails with `Parser error: syntax error in file …`), so the
   import must go through a `.scad` wrapper; and a stored-only, core-namespace-only
   package is accepted. The test skips with a printed reason when
   `/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD` is absent — it is a
   third-party app, not part of our build — but it must not pass vacuously when
   it is present, and it must compare the triangle count rather than merely
   asserting no crash. A skip must be visible in the test output: AGENTS.md
   already records that the OCCT backend's e2e test is "silently skipped rather
   than failed" when its binary is missing, and that is the failure mode to avoid
   here. This is the check that keeps us honest about interoperability: the real
   OpenSCAD is ground truth this project already trusts over its own output.

Needing a human at the screen, because `OpenVCADShell` has no tests:

- File ▸ Export 3MF… opens a save sheet titled **Export 3MF** with `model.3mf`
  in the name field and a `.3mf` extension enforced.
- A clean export leaves the status field at its normal colour reading
  `exported N triangles to <file>`, and a degraded one turns it orange and names
  the degradation, with the same message on the console.
- The saved file opens in a slicer, sits in the slicer's bed in the same place
  and orientation as the viewport, and prints the same shape — the check that
  catches a silent unit, axis or winding mistake, and the one a headless test
  cannot make.
