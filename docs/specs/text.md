# Text

`text` and `text3d` draw filled glyph outlines — a 2D shape, and that shape
extruded — from one bundled font, with the Engine placing them exactly and the
Kernel building them as real B-rep faces.

## Why

Lettering is the most common thing a Model wants that the DSL could not say, and
the OpenSCAD front-end refused it for the plainest reason there is: it had no
Geometry-tree op. Four models in the author's corpus call `text()`
(`docs/openscad-corpus.md:138,140,160,166`), BOSL2 wraps `text()` so it can be
attached (`docs/research/bosl2-anchors.md:65`), and the only way to label a printed
part was to build the letters out of `polygon` calls by hand. What was missing was a
font bridge — `docs/openscad-corpus.md:181` recorded `text` as blocked on one, and
ADR-0019 records the decision to build it — and both ends are built now. This spec
is the record of what they do.

## Behaviour

### The two constructors

- **`text ~text:"hi" ~size:10. ()`** is a 2D shape in the z = 0 plane, reading
  along +X with the glyph height along +Y — the same frame as `square` and
  `circle` (ADR-0006, ADR-0017:16-20). `~size` is the font size in millimetres and
  becomes the tree's `Text2D.height`. An optional `~font` names a font; `~anchor`
  and `~orient` place it exactly as they place every other primitive (ADR-0008).
- **`text3d ~text:"hi" ~size:10. ~height:3. ()`** is sugar: `text` placed by
  `~anchor`/`~orient`, extruded by `linear_extrude ~center ~height`. Its tree is
  `LinearExtrude` over the `Translate` that centres the ink over the `Text2D`,
  which is how OpenSCAD spells extruding text (`linear_extrude(text(...))`) and how
  vcad models it (a `Text2D` consumed by its `Extrude`) — with one difference the
  OpenSCAD section comes back to: OpenSCAD's text sits at the pen origin, while
  `text` is centred. It passes `~center` through and takes no `~twist` or `~scale`:
  reshaping the section is `linear_extrude`'s, and a Model that wants it writes
  `linear_extrude ~twist:… (text …)`.
- Note the two meanings of height, and that the DSL keeps them apart: `~size` is
  the font's height, `text3d`'s `~height` is the extrusion.
- Neither constructor is a new tree op. `text` is the op; `text3d` is a spelling of
  an existing one over it, so the Kernel needs nothing new, and the name `text3d`
  lives only in the DSL and in `--to ml`, which prints it for the plain case.

### The node

`Op::Text2D`, mirroring `vcad_ir::CsgOp::Text2D` field for field and serialized
the same way, so the tree stays a declared subset of that vocabulary (ADR-0005)
and the drift check keeps meaning something
(`third_party/vcad/crates/vcad-ir/src/lib.rs:1060-1089`).

| field | type | what the Engine emits |
|---|---|---|
| `origin` | `[f64; 3]` | `[0, 0, 0]` — placement is a `Translate`, as for every primitive |
| `x_dir` | `[f64; 3]` | `[1, 0, 0]` |
| `y_dir` | `[f64; 3]` | `[0, 1, 0]` |
| `text` | string | the string, UTF-8, `\n` separating lines |
| `font` | string | `"Noto Sans"` unless `~font` says otherwise |
| `height` | number | `~size`, the font size in mm |
| `letter_spacing` | number? | omitted — the field is carried, unused, in v1 |
| `line_spacing` | number? | omitted — carried, unused, in v1 |
| `alignment` | `"left"` | serialized lowercase like vcad's `TextAlignment` (`lib.rs:410-421`); the Engine always emits `"left"` |

The frame fields are emitted at their identity values by both front-ends: a Model's
placement is a `Translate`, exactly as it is for a centred `cube`. The Kernel
honours `origin` — it translates the built text — and **refuses a rotated frame by
name**, since text on a plane other than XY is not implemented yet; that is a
refusal rather than a silent drop of the two directions it cannot honour.

```jsonc
{
  "tree": {
    "nodes": {
      "1": { "type": "Text2D", "origin": [0,0,0], "x_dir": [1,0,0], "y_dir": [0,1,0],
             "text": "o", "font": "Noto Sans", "height": 10, "alignment": "left" },
      "2": { "type": "Translate", "child": 1, "offset": [ox, oy, 0] }
    },
    "root": 2
  },
  "tessellation": { "deg": 15 }
}
```

`[ox, oy, 0]` is the centring offset the Engine computes from the generated
metrics table; it is the ink box's centre, negated.

### The box, and why it is the Engine's job

- **The box is the ink box**: the union, over every glyph, of that glyph's ink
  box placed at its pen position. Not the em box, and not OCCT's
  `Font_TextFormatter::BndBox`, which is built from advances and font metrics. A
  user who writes `~anchor:center` means the letters' centre.
- **Placement is the Engine's**, per ADR-0006/0008: the Kernel draws the string at
  a deterministic pen origin — `HTA_LEFT` with `VTA_BOTTOM`, which OCCT defines as
  the left end of the last line's baseline — and the Engine translates the whole
  node. So the Kernel is never asked where anything is, and the Engine always
  emits `"left"`.
- **The numbers come from FreeType**, through the generated table described below,
  because the Engine cannot look at a font: `engine/lib/dune` declares no
  libraries, and writing a TTF parser in OCaml to re-derive what the Kernel
  already knows would be a second implementation of the same arithmetic. The
  table records each glyph's advance and ink box in the units
  `StdPrs_BRepFont` itself uses — FreeType's 26.6 fixed point at the `ppem = 4800`
  configuration OCCT hard-codes, whose scale is `myScaleUnits = size / 4800`
  (`StdPrs_BRepFont.cxx:56-67`) — so the Engine's constants reproduce the Kernel's
  pen positions instead of approximating them.
- **The table is generated from the font, not written by hand, and checked in**:
  `cargo run -p kernel-host --features occt-builtin --bin gen-text-metrics >
  engine/lib/text_metrics.ml` asks the same bridge the Kernel renders through, at
  the `ppem = 4800` configuration where the 26.6 values are exact, for every
  codepoint in the table's range. A Rust test fails if the checked-in module
  differs by a byte, so the table cannot drift from the font the Kernel compiled
  in, and the failure names the command that regenerates it.
- **The table covers U+0020 to U+00FF** — printable ASCII and Latin-1 — which is
  what a v1 label needs. A codepoint outside it is **refused by name** by the
  Engine, naming the codepoint and the range: the Kernel would draw the font's
  `.notdef` marker box instead (measured below), and a Model should not be able to
  ask for a box it did not mean. Widening the table is a regeneration, not a
  rewrite.
- **Kerning is not applied by the Engine's box**, and that is the box's one
  approximation. The Kernel advances by
  `(glyph->advance.x + kern.x) / 64 × myScaleUnits`, with `kern` from
  `FT_Get_Kerning(…, FT_KERNING_UNFITTED)` (`Font_FTFont.cxx:569-585`), while the
  table's advances are unkerned. Measured rather than assumed: the Shell's
  agreement test renders nine pairs chosen for kerning — `AV`, `To`, `Ty`, `WA`,
  `Ta`, `F.`, `V.`, `LT`, `ry` — through the real Engine and the real Kernel, and
  requires each pair's ink to be centred within **0.0001 mm** of the table's
  answer at `size = 10`. All nine are, so as driven here the formatter applies no
  kerning that those pairs reveal, and the test's tolerance is the measured bound
  rather than a guess. A pair that did kern would fail that test, which is why the
  bound is a number in a test and not a hedge in prose.

### Multi-line

- `\n` separates lines. Every line shares one pen origin, and the line advance is
  the font's line spacing from the table, so a multi-line block is a single 2D
  shape with a single box.
- The vertical frame is OCCT's: for `VTA_BOTTOM` the anchor is the **last** line's
  baseline, so a block grows upward from it. For one line this is simply "the
  baseline". Whether that matches OpenSCAD's vertical convention for multi-line
  text is **unverified** — there is no OpenSCAD source in this repository to check
  it against — and it is recorded as a named divergence rather than silently
  assumed (see the OpenSCAD section).
- The Engine's box for a multi-line block is the union of the lines' ink boxes, so
  an anchored block keeps its lines' relative left edges and the block as a whole
  is what the anchor places.

### Fonts

- **One font is bundled**: Noto Sans Regular, OFL-licensed, vendored in this
  repository with its licence text, its bytes compiled into the Kernel, and its
  metrics generating the Engine's table. The Kernel never consults the system font
  database: `FindAndInit` is never called, and the fork switches off the
  Unicode-subset fallback that would otherwise look the missing glyph up through
  `Font_FontMgr` on the host — so a Model cannot render differently on a machine
  with different fonts installed (ADR-0005).
- **`font` is the font's real name, and there is exactly one**: `Noto Sans`, the
  bundled font, named by the constant in `crates/kernel-host/src/fonts.rs`.
  Omitting `~font` selects it. Any other name is **refused by name**, wherever the
  tree came from: the Engine refuses it while flattening a Model, and the Kernel
  refuses it before building anything, so a hand-written tree and an imported one
  fail the same way, each naming the name that was asked for and the one that
  exists. An alias table mapping OpenSCAD's habitual names (`Liberation Sans`,
  `Arial`, `sans-serif`) onto the bundled font is deliberately not here: it would
  silently render a typeface the model did not ask for.
- The name lives in two places — the Kernel's constant and the Engine's generated
  table — and they cannot drift: `gen-text-metrics` prints the name it reads from
  that constant, and a Rust test fails unless the checked-in table matches the
  generator's output byte for byte (ADR-0020).
- The bundled font is delivered to OCCT **in memory**. Every `StdPrs_BRepFont`
  constructor and `Init` overload takes a path, so the fork carries a small
  subclass in our own bridge header that installs a memory-backed `Font_FTFont`
  and sets the scale (ADR-0019). No temp file, no filesystem read, no font
  database, no glyph cache shared between processes.
- **A codepoint the font lacks** is not a font switch and not a silent drop, and
  no system font is consulted for it. That took a change, not just an intention:
  OCCT's `Font_FTFont` looks for a fallback face through `Font_FontMgr` whenever
  its font has no symbol for a codepoint, and that switch is **on** by default
  (`Font_FontMgr.cxx:302-305`). Left on, a missing glyph would be drawn from
  whatever the host has installed — machine-dependent output — and the lookup goes
  through a singleton that is not safe under concurrent evaluation, which is not
  theoretical: it cost the Kernel's own test suite a `SIGSEGV` when two threads
  asked for `中` at once. The fork now switches the fallback off on the face it
  installs (`text_bridge_tests::the_bridge_never_consults_a_system_fallback_font`
  asserts it), so a glyph the font lacks is the font's own `.notdef` and nothing
  else. Measured rather than guessed: U+4E2D and U+4E2E — two CJK codepoints Noto
  Sans Regular does not cover — build the **same** geometry, the shared `.notdef`
  glyph, while a covered codepoint builds something else. So a hand-written string
  with characters the font lacks renders marker boxes, and the Kernel does not
  refuse it.
- **The Engine refuses them instead.** Its table is what tells it which codepoints
  the font covers, so a codepoint outside the table raises `Invalid_argument`
  naming the codepoint and the range, and a Model cannot reach the Kernel's marker
  box. The asymmetry is deliberate: catching it in the Kernel would need the glyph
  index, and OCCT's `Font_FTFont` keeps its `myFTFace` private with no
  `FT_Get_Char_Index` equivalent on its interface, so it would be another fork
  change to learn what the Engine already knows. The Kernel stays the authority
  for a hand-written or imported tree and does what FreeType says.

### What is refused, and how

Refusals are by name, with the parameter or the value in the message. Nothing here
is a silent drop or a silent approximation.

| situation | what happens |
|---|---|
| `~font` names an unknown font | refused by name, naming the requested font and the known one (Engine: while flattening a Model; Kernel: before building) |
| `text ~text:"" ()` in the DSL | `Invalid_argument`, like `cube ~size:(v 0. 0. 0.) ()` (`engine/lib/openvcad.ml:223-227`); a Model that renders nothing is a mistake, not a shape |
| `text("")` in a `.scad` | still a no-op, exactly as today (`prim_text` keeps `text_renders_nothing`'s arm, `crates/scad-import/src/builtins.rs:129`): OpenSCAD accepts it, so the importer must |
| a whitespace-only string | a Kernel **error** naming the string, not an empty Mesh; in a Model the Engine refuses it first, while flattening |
| a codepoint the bundled font has no glyph for | **not refused**: the font's `.notdef` glyph is drawn, as the Fonts section records. In a Model the Engine refuses it while flattening, before the Kernel sees it |
| `direction`, `language`, `script` in a `.scad` | refused by name: we have no RTL, vertical, or shaping model |
| `spacing` in a `.scad` | refused by name when it is present with a value other than 1; `spacing = 1` is accepted because it is what we do |
| `valign` in a `.scad` | accepted as `"baseline"` (the native frame); `"top"`, `"center"` and `"bottom"` refused by name, because the tree carries no vertical alignment and adding one would depart from the mirrored vocabulary |
| text on the vcad backend | the existing catch-all refusal, extended to name text (`crates/kernel-host/src/backends/vcad.rs:97-114`) |
| a `height` that is not positive | refused by name, like a `cube` with a non-positive size |
| `x_dir`/`y_dir` that are not the XY plane's | refused by name, naming both fields: text on another plane is not implemented, and translating it into place would silently drop two of the three directions the tree carries |
| `letter_spacing` or `line_spacing` set in the tree | refused by name by the Kernel: carried by the vocabulary, not implemented. Both front-ends leave them unset in v1 |
| a codepoint outside the metrics table, in a Model | refused by name by the Engine, naming the codepoint and the range the table covers. A hand-written tree reaches the Kernel instead, which draws the font's `.notdef` box |
| a string with no ink at all (`text ~text:" "`), in a Model | refused by name by the Engine while flattening, with the Kernel's own refusal behind it |

An unknown font inside a Model is an evaluation-time failure, so it carries no
position — the same limitation `docs/specs/error-markers.md:223-229` records for
every runtime `invalid_arg` in the DSL. The phase the Engine reports it under is
whichever `bin/host.ml` classifies a runtime failure as; the spec does not assert
which, and the message is the part that has to be right.

### Composition

- `text` is a 2D shape like any other, so it composes: it can be extruded,
  subtracted from a solid to engrave it, or subtracted the other way to emboss.
  There is no text-specific engrave or emboss verb — those are boolean
  compositions a Model already has.
- `linear_extrude` over text: unit `~scale` goes through `BRepPrimAPI_MakePrism`
  on the glyph compound, and a non-unit `~scale` goes through the per-face loft
  that already iterates a shape's faces, cuts each one's holes and fuses the
  results (`crates/kernel-host/src/backends/occt/extrude.rs:56-75`), so a
  multi-face glyph compound takes the same path as any other multi-face 2D shape.
  The existing refusals are unchanged: `~twist` is refused
  (`extrude.rs:23-25`) and a scale that collapses the section is refused
  (`extrude.rs:30-34`). The loft path over a glyph compound is verified —
  `tests/occt_text.rs: a_scaled_extrusion_lofts_the_glyph_compound_to_a_frustum`
  — and it matches OpenSCAD's meaning of `scale`: the top section is scaled and
  the bottom is left alone, so `scale = 2` over `o` is a closed frustum whose
  volume is 7/3 of the slab's, whose far edge is twice as far out, and whose near
  edge has not moved.
- A glyph with a hole (`o`, `8`, `%`) must produce a face with an inner wire, not
  a filled blob: OCCT's own `buildFaces` classifies the contours
  (`StdPrs_BRepFont.cxx`), and the test asserts it through the wire count: two
  wires for `o`, one for a stem glyph.

### Fidelity

- Text is built from real `Geom2d_BezierCurve` edges and planar faces, so it is
  `analytic` in the same sense as every other OCCT shape, and it adds **no**
  degradation. Nothing about text is approximated in the solid.
- The OCCT backend reports `Fidelity::Analytic` with an empty `degradations` list
  as a constant (`crates/kernel-host/src/backends/occt/mod.rs:25-37`), which
  `docs/occt-backend-plan.md:80-82` records as a gap. Text does not widen that gap
  and does not fix it; a status line for a text Model will read `analytic` because
  that is what the backend reports for everything.

### The OpenSCAD front-end

- `text(text, size, font)` with `halign` and `valign` is honoured; everything else
  in the signature is refused by the table above, with the parameter named.
- `halign = "left"` (or absent) is the native frame. `halign = "center"` or
  `"right"` is emitted as the tree's `alignment`, which the Kernel applies with
  OCCT's formatter. That is **advance-based**, per line — OCCT's
  `Font_TextFormatter` builds its line widths from glyph corners and advances, not
  from ink — so it is not the same number as the Engine's ink box. The two agree
  exactly for a single glyph; for a string they can differ by the glyphs' side
  bearings, which is a different and smaller effect than the kerning caveat and is
  bounded by the same test family.
- **An absent `font` becomes the bundled font, and that is a named divergence.**
  OpenSCAD's own default is Liberation Sans; we carry neither it nor an alias for
  it, and refusing every script that leaves `font` out would refuse most of the
  corpus. Naming `Liberation Sans` explicitly is still **refused by name**, naming
  both it and `Noto Sans`, so a script that asks for a typeface never gets a
  different one silently; a script that asks for none gets ours, in the different
  typeface that follows from that.
- **`halign = "left"` places the pen origin on the frame origin, not the ink.**
  The tree's `Text2D` is `HTA_LEFT`/`VTA_BOTTOM` (the pen's start, on the
  baseline), so an imported string sits a left-side-bearing to the right of where
  OpenSCAD draws its left-aligned text, which aligns the ink's left edge. This is
  the same frame the DSL uses, and it is the frame the Kernel draws; the difference
  is named here rather than corrected by a `Translate` the importer cannot compute
  (it has no metrics).
- Whether our advance-based centring matches OpenSCAD's own convention is
  **unverified** here (no OpenSCAD source in this repository). It is the closest
  honest answer available, because the importer has no metrics table and cannot
  compute a box itself.
- The multi-line vertical frame (last line's baseline, above) is likewise a
  **named divergence**: an imported multi-line string can sit a line away from
  where OpenSCAD would place it. Single-line imports have no such divergence.
- `linear_extrude(text(...))` composes: the importer produces `LinearExtrude` over
  the `Text2D` node, and `text3d` produces `LinearExtrude` over the `Translate`
  that centres it — the same shape with the importer's frame uncentred, which is
  the divergence the anchor in `--to ml` is there to undo.
- **`--to ml` prints `text` for `Text2D` and `text3d` for a plain extrusion of
  it**, and it has to say *where*: the DSL's `text` centres the ink box, while the
  tree sits at the pen origin, so the printed Model carries
  `~anchor:(dir [left; front])` (and `bottom` too when the solid is not centred) to
  put the ink box's near corner back on the origin. That recovers the frame up to
  the first glyph's left side bearing and any ink below the baseline — the
  divergence named just above, made visible. A non-default `twist`, `scale` or
  `slices` keeps the plain `(linear_extrude … (text …))`, because `text3d` takes
  none of them.
- **A `Text2D` whose `alignment` is not `left` cannot be printed as a Model**, and
  the conversion says so: the DSL lays text out one way and exposes no alignment,
  so `--to ml` emits `(failwith "…")` naming the `halign` instead of dropping it
  (the same mechanism `--to ml` used before ADR-0017 for ops the DSL lacked). That
  is the one Geometry-tree field the DSL does not reach, and it is recorded here
  rather than hidden behind a Model that would render somewhere else.

## Where it lives

- **The fork** (`third_party/opencascade-rs`, ADR-0016). `include/text.hxx` plus
  `src/text.rs` — the bridge to `StdPrs_BRepFont`, `StdPrs_BRepTextBuilder` and
  the memory-font subclass, registered in `build.rs` and `src/lib.rs`, following
  the crate's existing `construct_unique`/`rust_name` idioms. The subclass also
  switches off OCCT's Unicode-subset fallback, so a missing glyph cannot become a
  system font (fork PR 3). `occt-sys` builds
  the FreeType named by `OCCT_FREETYPE_DIR` and turns `USE_FREETYPE` on, and must
  **refuse to configure** when that variable is unset, points at something that is
  not a FreeType tree, or when OCCT still reports `USE_FREETYPE` off afterwards —
  OCCT otherwise unsets the option silently and compiles the glyph methods into
  stubs that return null shapes (`CMakeLists.txt:583`).
  `opencascade-sys/build.rs` adds `TKService`, `TKV3d` and freetype to the link
  line — both toolkits are already compiled today, as transitive dependencies of
  the DataExchange toolkits (`CMakeLists.txt:442-464`), but nothing linked them.
- **`third_party/freetype`** and **`.cargo/config.toml`**. The FreeType source,
  pinned as a submodule of this repository, and the one line that names it to the
  fork. Keeping the pin here rather than inside the fork means the fork's own
  `builtin` build depends on a variable only this repository sets.
- **`crates/kernel-host`**. `assets/NotoSans-Regular.ttf` and `assets/OFL.txt` —
  the bundled font and its licence, compiled into the binary. `Op::Text2D` in
  `src/geometry.rs`; a `Text2D` arm naming text in the vcad catch-all
  (`src/backends/vcad.rs:97-114`) and in `to_csg_op`'s `None` arm
  (`src/geometry.rs:323-337`); `src/backends/occt/text.rs` for the font constant,
  the bridge calls and the alignment handling, with the bridge itself covered by
  `src/backends/occt/text_bridge_tests.rs`; the new op in the OCCT `eval`
  dispatch; `src/bin/gen_text_metrics.rs`, the generator that walks the bundled
  font through the same bridge and prints the OCaml table (ADR-0020); and
  `tests/occt_text.rs`.
- **`engine/`**. `text` and `text3d` in `lib/openvcad.ml` and `lib/openvcad.mli`
  (ADR-0017 requires a constructor per op); the `Text2D` arms in `to_request`'s
  hand-rolled JSON writer; a generated `lib/text_metrics.ml` holding the font's
  name, the quantisation and resolution its numbers are in, its metrics and every
  glyph's advance and ink box; and the bounds and placement arithmetic that uses
  it.
- **`engine/lib/text_metrics.ml`** is generated, never edited by hand:
  `cargo run -p kernel-host --features occt-builtin --bin gen-text-metrics >
  engine/lib/text_metrics.ml`, with the Kernel's drift test failing until the file
  matches the font again (ADR-0020).
- **`crates/scad-import`**. The `text` dispatch arm; the lowered `Text2D` as a
  `Shape` variant with its `tree.rs` and `dsl.rs` mappings, so `--to ml` can print
  it; the parameter refusals with their reasons beside the existing ones in
  `builtins.rs`.
- **Docs**. This spec, ADR-0019 and ADR-0020, the `text` row in
  `docs/openscad-corpus.md:181`
  and its "out of reach" paragraph at `:238-242`, and the `text3d` line in
  `docs/bosl2-equivalents.md:88`.
- **The Shell: no UI, one test.** There is no parameter UI to add text fields to,
  no font picker, and no viewport change. Text is written in the editor like
  everything else, and the only Shell-visible consequence is that a Model
  containing text needs the OpenCascade backend. The addition is
  `shell/Tests/OpenVCADKitTests/TextTests.swift`, where a rendered Model's Mesh is
  what the Engine's generated table is measured against.

## Not in this feature

- **Stroke lettering.** BOSL2's `text3d` and OpenLINEFONT-style single-stroke
  fonts are a different pipeline. OCCT has none — `IsSingleStrokeFont` only marks
  families whose name starts with `olf `, and they are still loaded as outlines
  through FreeType. `text3d` stays refused by name, with its reason corrected to
  say that stroke lettering is a different op we have not built, rather than "no
  font bridge".
- **Any font but the bundled one.** No font aliases, no system font lookup, no
  font paths or font bytes in the tree, no font fallback for glyphs the bundled
  font lacks, no CJK/Arabic shaping.
- **RTL, vertical text, and shaping**: `direction`, `language` and `script`.
- **Alignment, letter spacing and line spacing in the DSL.** The tree carries
  them and the Engine emits the defaults; `~anchor` covers what a Model needs.
  Exposing them is a DSL-only change later.
- **Vertical alignment in the tree.** `Text2D` has one horizontal `alignment`, so
  OpenSCAD's `valign="top"/"center"/"bottom"` is refused rather than approximated
  by a field that does not exist.
- **Text on a plane other than XY.** The tree carries `x_dir`/`y_dir` and both
  front-ends leave them at the XY plane's; a Kernel would have to place glyphs on
  an arbitrary surface, and until one does, a rotated frame is refused by name
  rather than translated into place.
- **Kerning in the Engine's box.** Named, bounded and tested; not implemented.
- **A text constructor on the vcad backend.** Text is OCCT-only, like every other
  2D op, and vcad's refusal names it.
- **An engrave/emboss verb, text-on-a-path, or text as a pattern.** Composition of
  what exists is the answer for v1.
- **`polygon(paths=...)` and general profiles with holes.** Text's holes come from
  OCCT's contour classification inside the text op; the general op is a separate
  change and stays refused by name (`crates/scad-import/README.md:85-89`).
- **Matching OpenSCAD's multi-line vertical convention, and its exact centring
  convention.** Divergences are named above and unverified, not silently assumed.
- **The OCCT backend's constant fidelity.** A pre-existing gap, recorded in
  `docs/occt-backend-plan.md:80-82`, untouched here.

## Validation

Headless, against the real binaries, using the commands in `AGENTS.md`.

**Engine** — `(cd engine && dune test)`:

1. `to_request` golden JSON for `text ~text:"A" ~size:10. ()` — the `Text2D`
   node's exact fields, the identity frame, and the exact `Translate` the centring
   produces — and the same for `text3d`, which is three nodes: `LinearExtrude` over
   that `Translate` over the `Text2D` (`engine/test/dsl_test.ml`, in the golden
   style of the cube at `:53-62`).
2. Bounds: a single glyph's box and a two-line box, within 1e-3 mm of the table's
   numbers (`check_span`, `dsl_test.ml:164-169`); the second line exactly one line
   advance above the first; the advance a space adds, within 1e-2 mm; and the
   centred box symmetric about the origin to 1e-9. The Latin-1 case asserts that
   the accent raises the box's top rather than a span. `~anchor` placement is the
   Shell's agreement test instead: an OCaml-only assertion would check the Engine
   against itself, while the Shell checks the Engine's box against the geometry the
   Kernel drew.
3. Every Engine refusal asserts the name and the reason in the message: a
   non-positive `~size`, an empty `~text`, an unknown `~font` (naming both), a
   codepoint outside the table (naming the codepoint *and* the range), a control
   character, an all-whitespace string, and `text3d`'s non-positive `~height`.
4. The font name in the generated table is the Kernel's own constant, so the two
   cannot disagree; the Kernel's drift test below is what enforces it.

**Kernel** — `cargo test -p kernel-host --features occt-builtin`, in
`tests/occt_text.rs`, following the `#![cfg(feature = "occt")]` pattern:

1. A glyph builds as a face per filled region, at the size it was asked for, and an
   `i`'s dot is a region of its own — which is why `"Hi"` is three faces and not
   two. Those live in `src/backends/occt/text.rs`'s own tests; `tests/occt_text.rs`
   is what drives the protocol.
2. A glyph with a counter (`o`) has a hole: a second wire on its face, and an ink
   area well under its bounding box, against a stem glyph (`l`) that fills its box.
3. Extruded text is a closed solid whose volume matches the ink area times the
   height inside a stated tolerance.
4. Errors name what was wrong — never an empty Mesh: a whitespace-only string
   (naming the string), an unknown font (naming both), a non-positive `height`, a
   rotated `x_dir`/`y_dir` (naming both fields), `letter_spacing`, `line_spacing`,
   and the vcad backend.
5. A codepoint the font certainly lacks (`中`, U+4E2D) is *not* refused: two absent
   codepoints build identical geometry — the font's shared `.notdef` glyph — and
   the bridge test beside it asserts the installed face has OCCT's system-font
   fallback switched off, so that `.notdef` is structural rather than whatever the
   host had installed.
6. A scaled extrusion of a glyph with a counter takes the loft path, stays closed,
   and matches OpenSCAD's frustum: 7/3 of the slab's volume for `scale = 2`, twice
   the reach, and an unmoved near edge.
7. Alignment moves the ink along x by more than a quarter of the string's width
   without resizing it, which is as far as the Kernel can go: the layout is OCCT's
   advance-based formatter, and the ink box's own centring is the Engine's, measured
   in the Shell.
8. The drift test: `metrics_module()` — the code the generator binary calls —
   reproduces `engine/lib/text_metrics.ml` byte for byte, including the font name
   read from the Kernel's constant.
9. The bridge's metrics scale linearly with the size
   (`src/backends/occt/text_bridge_tests.rs`).

**Front-end** — `cargo test -p scad-import`:

1. `text("hi", size = 10)` imports and produces a `Text2D` under the expected
   transform; `linear_extrude(2) text("hi")` produces `LinearExtrude` over it.
2. `halign = "center"`/`"right"` set `alignment`; `valign = "baseline"` and an
   absent `valign` are accepted; `valign = "top"` is refused by name with a
   position.
3. `direction`, `language`, `script` and `spacing = 2` are refused by name with a
   position; `spacing = 1` is accepted.
4. `font = "Liberation Sans"` is refused, naming the requested font and the known
   one.
5. `text("")` still produces nothing and does not fail — `prim_text` keeps
   `text_renders_nothing`'s old arm — and it is not an error about `text()`.
6. `--to ml` on a left-aligned text prints `(text …)`, and on a plain extrusion of
   one prints `(text3d …)`, each with the anchor that recovers the pen frame; a
   centred or right-aligned one prints a `failwith` naming the `halign`; a
   non-default extrusion keeps the plain `(linear_extrude …)` form; and a string
   with a quote, a backslash or a newline is printed as valid OCaml for it.

**Shell** — `(cd shell && swift test)`:

1. A Model containing `text` renders through OpenCascade and presents a non-empty
   Mesh, guarded by the same `XCTSkipUnless(available.backends.contains("occt"))`
   the 2D test uses (`shell/Tests/OpenVCADKitTests/ScadImportTests.swift:98-114`).
2. A `.scad` using `text()` renders end to end, which is the corpus case that has
   been refused until now.
3. The Kernel's reported default backend is OpenCascade in a build that has it,
   and the Shell follows that default when nothing is persisted — the guard
   ADR-0018 requires against a stale non-OCCT binary.
4. **The agreement test**, in `shell/Tests/OpenVCADKitTests/TextTests.swift`: the
   Engine's table against the Kernel's real geometry, through a real Model. The
   centred ink's box sits on the origin within 0.02 mm; anchored text puts the
   ink's near corner on the origin; `A A`'s far edge is an advance and a space
   beyond one `A` within 0.05 mm; nine kerned pairs are centred within 0.0001 mm;
   and `text3d` stands its height on the origin with the same footprint. It is the
   one place the box computed from a generated table meets the box OCCT actually
   drew, and the kerning bound above is measured here rather than asserted.

**For a person, at the screen, because no test can:** the letterforms are the ones
the model asked for; a centred label sits centred; a multi-line label's lines line
up; engraving a name into a cube reads correctly; and a Model that names a font we
do not have says so instead of drawing something else.

## Milestones

### M0 — OCCT is the default backend

Its own change, landed before any text work, per ADR-0018.

- Invert the `#[cfg]` selection in `crates/kernel-host/src/backends/mod.rs:47-53` so OCCT wins
  when it is compiled and vcad still wins when it is not; leave `available()`
  alone.
- Add the loud guard against the stale-binary trap: something that reports that
  the running Kernel has no OCCT, so a binary built without the feature cannot
  silently revert the default rendering, and rewrite `AGENTS.md:46-49`'s warning
  to say what a stale binary now costs.
- New `docs/adr/0018-occt-is-the-default-kernel-backend.md` (written) and the
  appended amendment on `docs/adr/0015-kernel-backend-seam.md` (written).
- Correct the record: `CONTEXT.md:19-21`, `AGENTS.md:3-5,53`,
  `shell/README.md:33-41`, `docs/occt-backend-plan.md:5,14,17-20,278-279`,
  `docs/openscad-corpus.md:8-9`, `docs/specs/exact-render.md:60-61,76-80`,
  `docs/specs/threemf-export.md:223-227,542-544`,
  `docs/research/vcad-capability-matrix.md` (a note that it is vcad-specific), and
  the stale "vcad is the incumbent" comment in
  `crates/kernel-host/Cargo.toml:24-27`.

*Ship criteria:* a vcad-only `cargo build -p kernel-host`, `cargo test
--workspace`, `cargo clippy --workspace -- -D warnings` and `cargo build -p
scad-import` are green and behave as before; `CMAKE_POLICY_VERSION_MINIMUM=3.5
cargo test -p kernel-host --features occt-builtin` is green, including the two
cone tests in `tests/spike.rs` whose default backend this change moves to OCCT
(pin them explicitly if they wobble); `target/debug/kernel-host --backends`
reports `"default":"occt"`; the Shell shows OpenCascade with nothing persisted.

### M1 — FreeType and the bridge, with no op yet

- Add `third_party/freetype` as a submodule of this repository and name it to the
  fork as `OCCT_FREETYPE_DIR` in `.cargo/config.toml`; have the fork build it
  static with zlib, png, bzip2, harfbuzz and brotli off, with `USE_FREETYPE` on
  and a hard failure when the variable is unset, points somewhere that is not a
  FreeType tree, or when OCCT still reports `USE_FREETYPE` off after configuring.
- Link `TKService`, `TKV3d` and freetype from `opencascade-sys/build.rs`.
- Add `include/text.hxx` and `src/text.rs`: load a font from memory, build a glyph
  and a string, and read ascender/descender/line spacing/advance.

*Ship criteria:* `-DHAVE_FREETYPE` is verifiably in `TKService`'s compile defines
and `FT_` symbols are verifiably in `libTKService.a`; the build refuses to continue
without FreeType rather than shipping glyph stubs, enforced two ways —
`assert_occt_uses_freetype` runs on every OCCT build and reads
`USE_FREETYPE:BOOL=TRUE` back out of the CMake cache, and a variable that is not a
FreeType tree stops the build saying exactly that
(`OCCT_FREETYPE_DIR=/tmp/not-a-freetype does not look like a FreeType source tree`,
exercised by hand; the "unset" branch at `crates/occt-sys/src/lib.rs:60-67` is for
consumers of the fork that set nothing, because `.cargo/config.toml` always sets it
here); and `src/backends/occt/text_bridge_tests.rs` passes on the real build — a
glyph becomes one face with a cap height that brackets the requested size, a glyph
with a counter keeps its second wire, the metrics scale linearly with the size, an
empty font slice is refused, building without a font is refused, and a string with
no ink is an error rather than an empty compound.

### M2 — The tree op and its OCCT implementation

- `Op::Text2D` in `src/geometry.rs`; the vcad catch-all and the `to_csg_op` `None`
  arm updated to name text.
- `src/backends/occt/text.rs`: the one font, the bridge calls, the frame and
  alignment handling, and the error cases; `tests/occt_text.rs` for what a tree
  through the protocol does.

*Ship criteria:* the Kernel's validation items pass for the op — a glyph builds at
the requested size and a counter keeps its second wire (`text.rs`'s own tests), a
face per filled region, extruded text closed with its volume equal to the flat ink
area times the height at two extrusion heights, a counter measurably removed from
the face (area against bounding-box area, checked against a stem glyph that fills
its box), alignment shifting the ink without resizing it, and every refusal in the
table above asserted by name — unknown font, no ink, rotated frame, letter and
line spacing, and a non-positive height. A codepoint the font lacks is settled by
test (`text.rs: a_codepoint_the_font_lacks_renders_its_notdef_glyph`) and written
into the Fonts section above: it renders the font's `.notdef` marker box,
silently, and it is the Engine that refuses such a codepoint rather than the
Kernel.

### M3 — The Engine

- `text` and `text3d`, their `.mli` entries, and the `Text2D` arms in
  `to_request`.
- The generator binary on `kernel-host`, `engine/lib/text_metrics.ml`, and the
  bounds and placement arithmetic.

This milestone also found a bug in the layer beneath it: the `.notdef` question
above turned out to depend on OCCT's system-font fallback, which made the geometry
machine-dependent and crashed the Kernel's tests when two threads reached it at
once. The fork's third PR switches it off, and the reasoning is in that commit and
in the Fonts section above.

*Ship criteria, and how it landed:* the golden JSON, bounds and validation items
pass in `engine/test/dsl_test.ml`; the drift test
(`text.rs: the_generated_metrics_match_the_checked_in_module`) fails if the
checked-in table differs from what the font generates; and the agreement test lives
in the Shell (`shell/Tests/OpenVCADKitTests/TextTests.swift`), because that is
where a Model can be rendered through both the real Engine and the real Kernel and
the Engine's box checked against the geometry that came out. `~anchor`/`~orient`
therefore land on the geometry by measurement rather than by assertion.

### M4 — The OpenSCAD front-end

- The `text` dispatch arm, the `Shape` variant and its `tree.rs`/`dsl.rs`
  mappings, and the parameter refusals.

*Ship criteria, and how it landed:* the front-end items above pass in
`crates/scad-import/tests/text.rs`, the `text` row and the "out of reach"
paragraph in `docs/openscad-corpus.md` say what is now true, and the Shell renders
an imported `linear_extrude(2) text("hi")` through OpenCascade at the frame the
import asks for (`ScadImportTests: testScadTextRendersThroughOpenCascadeAtTheFrameItAsksFor`).
The corpus models that call `text(` are the check a person still has to make, and
it has been made: importing and rendering every Model with the importer built
before and after this work gives the identical table, because the one live caller
(`bottle-base`) needs vertical alignment the tree does not carry, one passes `undef`
and renders nothing either way, one calls BOSL2's stroke `text3d()`, and two reach
3D `offset()` first (`docs/openscad-corpus.md` records the measurement).

### M5 — The record

- ADR-0019, ADR-0020 and this spec (written), plus the BOSL2 `text3d` refusal
  reworded in
  `docs/bosl2-equivalents.md:86-90` to say stroke lettering is a different, unbuilt
  op rather than "no font bridge".

*Ship criteria:* every claim in this spec is still true, every refusal named in it
has a test asserting the name and the reason, and the files it cites still exist.
