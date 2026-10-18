# Text is filled glyph outlines from one bounded, bundled font, drawn by OCCT

Text needs a Geometry-tree op, and ADR-0005 says our tree is a *declared subset* of
`vcad-ir`'s `CsgOp` vocabulary, so the op is `Text2D` with vcad's fields — `origin`,
`x_dir`, `y_dir`, `text`, `font`, `height`, `letter_spacing`, `line_spacing`,
`alignment` — serialized the same way, including `alignment` as lowercase
`"left"`/`"center"`/`"right"` and the two optional spacings omitted when unset
(`third_party/vcad/crates/vcad-ir/src/lib.rs:1060-1089, 410-421`). A narrower
bespoke node would be a second vocabulary to maintain and would break the drift
check that keeps the subset honest. ADR-0017's rule is about *ops*, not fields, so
the tree carries alignment and spacing even though the v1 DSL exposes neither: only
`text`, an optional `font` and `~size` are named at the DSL level, with `text3d` as
sugar for `linear_extrude` over the same op — which is how vcad models it (a
`Text2D` consumed by an `Extrude`) and how OpenSCAD spells it, so the importer's
lowering is a translation rather than an invention.

**The glyphs come from OCCT, not from a Rust font parser.** OCCT 8.0.1 ships
`StdPrs_BRepFont` and `StdPrs_BRepTextBuilder` (the `Font_BRepFont` and
`Font_BRepTextBuilder` names are typedefs onto them, `TKService`/`TKV3d`), which
turn a string into a `TopoDS_Compound` of faces positioned per glyph, with each
glyph contour built from real `Geom2d_BezierCurve` edges and the outer/hole
classification done by OCCT itself
(`src/Visualization/TKV3d/StdPrs/StdPrs_BRepFont.cxx`). That keeps the B-rep
honest: text is `analytic` like every other OCCT shape, with no polygonal
approximation baked into the solid. Rejected: flattening outlines to line segments
with `ttf-parser` and feeding wires to `BRepBuilderAPI_MakeFace` (an approximation
inside the solid, plus a nesting classifier we would own, in exchange for nothing
OCCT does not already do better — and it would have to be *reported* as a
degradation, since the walls of a curved glyph really would be faceted); and
OCCT's own font database (`Font_FontMgr`, `FindAndInit`), because resolving a name
against whatever fonts the machine has would make the tree's geometry depend on
the machine, which ADR-0005's content-addressing forbids.

**FreeType is therefore mandatory, and must not fail quietly.** Every
geometry-producing method in that path is inside `#ifdef HAVE_FREETYPE`, and the
fork turns it off (`USE_FREETYPE=FALSE`, `crates/occt-sys/src/lib.rs`). OCCT's
response to a missing FreeType is to unset the option silently
(`CMakeLists.txt:583`), which would leave every glyph call compiled to a stub that
returns a null shape — text rendering as nothing, with a successful build. So the
fork enables it, builds it, and refuses to configure without it: the source is a
pinned submodule of *this* repository (`third_party/freetype`, tag `VER-2-14-3`),
named to the fork as `OCCT_FREETYPE_DIR` by `.cargo/config.toml`, and built
statically with zlib, png, bzip2, harfbuzz and brotli off — we load only a plain
`.ttf` we ship, so those are dead weight. Taking it from Homebrew instead was
rejected because a `.dylib` would put `/opt/homebrew/lib` in the Kernel's runtime
closure and therefore in the app bundle, and a brew dependency would end the
"self-contained and CI-friendly" build that `docs/occt-backend-plan.md:233-237`
claims. The cost of pinning it here rather than inside the fork is named rather
than hidden: the fork's own `builtin` build now needs that variable to be set, so
the fork is no longer self-contained on its own. The fork's existing discipline
applies unchanged otherwise: it is ours, it must be rebased, and the submodule
gitlink must point at a pushed commit (ADR-0016).

**One font, named honestly.** The Kernel compiles in the bytes of a single
OFL-licensed font — Noto Sans Regular, vendored in our repo with its licence — and
the tree's `font` field is that font's name; omitting `~font` selects it. Any other
name is refused by name, in the Kernel and again in the Engine, rather than
mapped to something else. Inline font bytes or a filesystem path in the tree were rejected
for the same reason ADR-0005 excludes `StepImport`: bytes bloat every node hash and
a path is not content-addressable. An alias table for OpenSCAD's habitual names
(`Liberation Sans`, `Arial`) was rejected because it would silently render a
different typeface than the model asked for; the refusal can name both what was
asked for and what exists, which is the honest version of the same help. That also
means `text(font="Liberation Sans")` fails loudly in an imported `.scad`, which is
the intended outcome.

**The Engine owns placement, so the Engine needs the exact box.** ADR-0006 and
ADR-0008 put centring and anchor placement in the DSL, computed from analytic
bounds, and the Kernel is never asked where anything is. `Perform` anchors its
output at the left end of the last line's baseline for `HTA_LEFT`/`VTA_BOTTOM`, so
the Kernel draws the string at a deterministic pen origin and the Engine
translates it, always leaving the tree's `alignment` at `left`. The one exception
is a tree the Engine did not build: `scad-import` has no metrics and cannot
compute a box, so OpenSCAD's `halign` is carried in `alignment` and applied by the
Kernel through OCCT's formatter — advance-based and per line, where the Engine's is
ink-based, so the two agree exactly for a single glyph and can differ by the
glyphs' side bearings otherwise. That divergence is named in the spec and bounded
by the same tests, rather than hidden by having one front-end quietly imitate the
other's arithmetic. The Engine has no font parser (`engine/lib/dune` declares no
libraries), so its bounds come from a generated per-glyph table: each glyph's
advance and ink box in the very units `StdPrs_BRepFont` uses — FreeType's 26.6
fixed point at the `ppem = 4800` configuration OCCT hard-codes, scaled by
`myScaleUnits = size/4800`, with `FT_LOAD_NO_HINTING` so `lsb_delta`/`rsb_delta`
are zero (`StdPrs_BRepFont.cxx:56-67`, `Font_FTFont.cxx:41-45, 517-565`). The table
is produced by a generator that goes through the same bridge the renderer uses, so
it cannot drift from the geometry, and an end-to-end test compares the Engine's box
with the Kernel's real `Bnd_Box`. Kerning is not applied in the Engine's box: the
Kernel applies `FT_Get_Kerning(FT_KERNING_UNFITTED)`, so a kerned pair shifts the
glyphs by up to the kern value while the box does not follow. That limit is named
in the spec and bounded by test rather than discovered later. Rejected: computing
the table with a pure-Rust TTF parser (it cannot reproduce FreeType's quantisation,
its `float` intermediates or its kerning, so the DSL's box would be a different
number from the geometry it describes); asking the Kernel to measure (ADR-0007
keeps the DSL from calling the Kernel); and making OCCT's own metrics the
authority for a Model's placement (that would make the Engine's box advisory and
the anchor contract approximate, which is the opposite of what ADR-0008 bought —
whereas applying an explicit `alignment` for a producer with no metrics at all
adds no such ambiguity, because nothing else claims to know the box).

**The font travels in memory.** Every `StdPrs_BRepFont` constructor and `Init`
overload takes a *path*; `Font_FTFont`'s buffer overload exists one level down and
nothing reaches it, and the empty constructor leaves `myScaleUnits` at 1.0. So the
fork carries a small subclass in our own bridge header that installs a
memory-backed `Font_FTFont` and sets the scale, which is legal without patching the
pinned OCCT headers and keeps the Kernel free of temp files, filesystem reads and
system font lookups.

**Stroke lettering is not this.** OpenLINEFONT-style single-stroke fonts are a
different pipeline — OCCT has none (`IsSingleStrokeFont` only marks `olf` families,
still loaded as outlines through FreeType) — and remain refused by name. (This
originally named BOSL2's `text3d` alongside them; it is not one. `text3d` extrudes
OpenSCAD's filled `text` — `shapes3d.scad:3945` — so it is this op, extruded, and
the importer lowers it to a `LinearExtrude` over the `Text2D`.) Filled outlines are
what OpenSCAD's `text` and a label on a part
actually mean, and the first thing a stroke-font implementation should be is a
second op with its own evidence, not a flag on this one.

## Consequences

- Text is OCCT-only. The vcad backend gains `Text2D` in its catch-all refusal list
  and in `to_csg_op`'s `None` arm, exactly like every other 2D op
  (`backends/vcad.rs:97-114`, `geometry.rs:323-337`).
- Adding a font means adding its bytes, its licence, the name constant in
  `crates/kernel-host/src/fonts.rs` and a regenerated Engine table. They cannot
  drift: `gen-text-metrics` prints the name it reads from that constant, and a Rust
  test compares its output with the checked-in table byte for byte (ADR-0020).
- The Engine's box is exact for kerning-free strings and is defined by the
  generated table otherwise; anything that depends on text bounds inherits that
  bound, which is why the tolerance is a spec constant and not prose.
- The FreeType build is a new prerequisite *inside the fork's own build*, not on
  the machine running `cargo build` — with one exception: the generator and the
  OCCT-gated tests need the `occt-builtin` build, like every other OCCT test here.
- `alignment`, `letter_spacing` and `line_spacing` are carried in the tree and
  unused by the DSL in v1. Exposing them later is a DSL change only, with no tree
  or Kernel change — the payoff for mirroring `Text2D` rather than narrowing it.
