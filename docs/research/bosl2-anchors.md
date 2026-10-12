# BOSL2 attachment / anchoring system — research notes for the vcad placement model

Research into the attachment and anchoring model of **BOSL2** (Belfry OpenSCAD Library v2),
taken from the `master` branch of `BelfrySCAD/BOSL2` and the project wiki, read 2026-10-12.
Goal: understand the placement model precisely enough to mirror (or deliberately diverge from)
it in a CAD DSL.

**Bottom line up front.** BOSL2's model is *two separate concerns* that are easy to conflate:

1. **Anchoring** (`anchor=`, `spin=`, `orient=`): arguments to a *shape module* that position
   the shape **relative to the origin**. There is no parent here.
2. **Relative placement** (`position()`, `align()`, `orient()`, `attach()`): *parent* modules
   that consume the parent's geometry and place **children** on it.

An anchor is a 4-tuple `[name_or_vector, position, direction, spin]`. All of the standard
anchors are **direction vectors in {-1,0,1}³** that are combined by ordinary **vector
addition**; that is the whole "vocabulary". Placement is then a rigid transform assembled in a
fixed order — **anchor → spin → orient**. The subtle parts are (a) that anchors are computed
from a *declared geometric abstraction*, not from the mesh, and (b) `attach()`'s
double-argument form where the child's `anchor=`/`orient=` are ignored.

---

## Sources

Primary sources used (line numbers are from `master` at fetch time):

- `attachments.scad` — the attachment engine and its embedded documentation.
  <https://github.com/BelfrySCAD/BOSL2/blob/master/attachments.scad>
  (raw: <https://raw.githubusercontent.com/BelfrySCAD/BOSL2/master/attachments.scad>)
- `constants.scad` — the direction-vector constants.
  <https://github.com/BelfrySCAD/BOSL2/blob/master/constants.scad>
- Wiki: [Basic Positioning](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Basic-Positioning),
  [Relative Positioning](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Relative-Positioning),
  [Using position()](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Position),
  [Using align()](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Align),
  [Using attach()](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Attach),
  [Making Attachables](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Making),
  [Attachments Overview](https://github.com/BelfrySCAD/BOSL2/wiki/Tutorial-Attachment-Overview).
- Wiki module page: <https://github.com/BelfrySCAD/BOSL2/wiki/attachments.scad>

The `.scad` comments *are* the documentation; the wiki pages are generated from them, so line
cites into `attachments.scad` are authoritative.

---

## 1. Anchor vocabulary

### Named direction constants

The vocabulary is exactly six unit vectors plus a zero vector (`constants.scad:180-252`):

| Constant(s) | Axis | Value |
|---|---|---|
| `LEFT` | X− | `[-1,0,0]` |
| `RIGHT` | X+ | `[1,0,0]` |
| `FRONT` / `FWD` / `FORWARD` | Y− | `[0,-1,0]` |
| `BACK` | Y+ | `[0,1,0]` |
| `BOTTOM` / `BOT` / `DOWN` | Z− | `[0,0,-1]` |
| `TOP` / `UP` | Z+ | `[0,0,1]` |
| `CENTER` / `CTR` / `CENTRE` | — | `[0,0,0]` |

Z-up, right-handed. `FRONT` is the **−Y** axis, `BACK` is **+Y**; `TOP` is **+Z**. The library
"overrides the built-in definitions for `cube()`, `cylinder()`, `sphere()`, `square()`,
`circle()` and `text()`" to make them attachable; `polyhedron()`, `linear_extrude()`,
`rotate_extrude()`, `surface()`, `projection()` and `polygon()` do **not** support this
(Tutorial-Attachment-Overview).

### Compound anchors are plain vector sums

There is **no special compound syntax** — an anchor is a vector, and compound anchors are
written by *adding* the constants (a scalar-plus-vector is fine, e.g. `TOP+LEFT`):

- `[0,0,1]` = `TOP` — center of the top face.
- `[-1,0,1]` = `TOP+LEFT` — center of the top-left edge.
- `[1,1,-1]` = `BOTTOM+BACK+RIGHT` — bottom-back-right corner.
  (`attachments.scad:95-97`)

**Ordering rule:** none is needed. Because it is ordinary vector addition, addition is
commutative: `TOP+LEFT+FRONT` and `FRONT+LEFT+TOP` both evaluate to `[-1,-1,1]`. Any
permutation of a given set of constants yields the *identical* vector. (I found no
canonical-ordering function for anchors in the source; the only canonicalization is for
*edge sets*, `_canonical_edge`, `attachments.scad:4601`.)

### Component lattice / quantization

For cuboid/prismoid geometry the anchor components must be `-1`, `0`, or `1`
(`attachments.scad:99-100`; enforced by an assert in `_find_anchor`, `attachments.scad:3391-3392`).
Values are quantized with `sign()` before use in `_make_anchor_legal`
(`attachments.scad:774-782`), so a nonzero component is always exactly ±1. For a *cylinder/
cone* the Z component must be `∈{-1,0,1}` but X,Y may be arbitrary angle; for a *sphere* any
vector is legal ("Anchors on curved surfaces are oriented normal to the surface",
`attachments.scad:105-110`).

### What `CENTER` does in a combination

`CENTER` is `[0,0,0]`, i.e. the **additive identity**. The consequence is the rule you asked
about: **adding `CENTER` to any combination is a no-op**, and each zero component in a combined
vector means "centered along that axis":

- `TOP+CENTER == TOP` (still `[0,0,1]`).
- `TOP+RIGHT` has `y=0`, so it is centered in Y — the midpoint of the top-right edge.

The library treats zero components as *deliberately centered* rather than as "unset":

- doc: `offset` "offsets the non-centered anchor components, while leaving centered components
  (including CENTER itself) unchanged" (`attachments.scad:2159`, `2607`, `2794`);
- source: `offset = [for (i=[0:2]) anchor[i]==0? 0 : offset_raw[i]], // prevents bad centering.`
  (`attachments.scad:3378-3379`).

`CENTER` used **alone** selects the object's centerpoint `cp`, which for non-symmetric shapes
may not equal the geometric centroid (`cp=` argument; `attachments.scad:478-480`, and for 2D
regions `… approx(anchor,[0,0])? [anchor, cp, BACK, 0] …`, `attachments.scad:3745`).

> **Flag / uncertainty.** I did not find a doc sentence literally calling `CENTER` "the identity
> element". The identity behavior follows directly from its definition as the zero vector plus
> the documented `offset` rule, and is unambiguous in the source. Two *additional* places where
> `CENTER` is special (not vector-combination but worth knowing): in `attach()`/`align()` the
> `align` argument defaults to `CENTER` and means "no edge/corner alignment"; and
> `attach(CENTER,CENTER)` is flagged by the tutorial as surprising because both CENTER anchors
> point `UP`, so the child is inverted (Tutorial-Attachment-Attach, "Parent-child Anchor
> attachment with CENTER anchors can be surprising").

### Named (string) anchors

Beyond the standard directional anchors, objects may expose **string-named anchors** for
points that are not on a face/edge/corner (e.g. `teardrop()`'s `"cap"`, `star()`'s `"tip2"`,
stepper motors' `"screw1"`…). Names are "Lowercase. Words separated by single dashes. No
spaces." (`named_anchor()` doc, `attachments.scad:2667`). A string anchor and a vector anchor
are two spellings of the same concept (`attachments.scad:85-86`).

---

## 2. How anchors are derived

**Not from the rendered mesh and not simply from the bounding box.** A module wraps its shape
in `attachable(...)` and passes a *geometric descriptor* — `size=`/`size2=`/`shift=` (prismoid),
`r=`/`l=` (cylinder), `r1=`/`r2=` (cone), `r=` (sphere), or `vnf=`/`path=`/`region=` (arbitrary).
Anchors are then **computed analytically from that descriptor**:

- **Prismoid/cuboid:** anchor position is interpolated across the declared box/prismoid; face
  direction is the outward normal; edge direction is the normalized **bisector (average) of the
  two adjacent face normals**; corner direction is the bisector of the three. Direct quote:
  > "The direction of a face anchor is perpendicular to the face, pointing outward. The
  > direction of an edge anchor is the average of the anchor directions of the two faces on
  > either side of the edge. The direction of a corner anchor is the average of the anchor
  > directions of the three faces meeting at the corner." (`attachments.scad:101-103`)

  Because it uses the declared box, anchors can float off the actual perimeter — e.g. on a
  rounded `rect()` the default ("box") anchors keep the unrounded positions. Selecting
  `atype="perim"` moves them onto the perimeter (`attachments.scad:423-435`).

- **Cylinder/cone (`"conoid"`):** Z selects bottom rim / side / top rim; X,Y select the angle.
- **Sphere (`"spheroid"`):** any direction; anchored normal to the surface.
- **VNF / path / region:** two modes via `extent=`. `extent=true` (default) projects a plane
  perpendicular to the anchor direction and takes the furthest intersection's centroid;
  `extent=false` takes the actual surface intersection point and uses the **face normal** there
  (bisecting at edges/corners) — `Tutorial-Attachment-Making`, "VNF Attachables".
- **Centerpoint:** the model assumes the managed object is **centered at the origin**:
  > "A managed 3D volume is assumed to be vertically (Z-axis) oriented, and centered."
  > (`attachments.scad:2088`)

  If a shape isn't centered, its anchors are wrong unless you supply `cp=` (centerpoint).

**`atype` — anchor scheme selector.** Modules that could anchor in several ways expose
`atype=` (`"box"`, `"perim"`, `"intersect"`, `"hull"`, `"extents"`, `"circle"` — the exact set
is per-module; the two "arbitrary path" schemes are documented as `"intersect"` and `"hull"`,
`attachments.scad:417-486`). `"intersect"` anchors can land *inside* concavities; `"hull"`
anchors sit on the convex hull by finding the tangent point/plane (`attachments.scad:444-469`).
For point-list shapes the anchor location changes with sampling density (`attachments.scad:468-474`).

**Custom / explicit anchors** — yes, modules declare them:

- `attachable(..., anchors=[named_anchor(...)])` adds named anchors. `named_anchor()` returns
  the anchor data structure `[name, pos, orient, spin, info?]` (`attachments.scad:2694`), or can
  take a 4×4 `rot=` matrix and `flip=`. Example (`attachments.scad:2399-2429`, socket/plug):
  ```openscad
  anchors = [ named_anchor("socket", [sz/2, .15*sz, .2*sz], RIGHT, 0) ];
  attachable(anchor, spin, orient, size=[sz,sz,sz], anchors=anchors) { ... }
  ```
- `override=` customizes standard anchors — either a lookup table `[[anchor,[pos,dir,spin]], …]`
  or a function `f(anchor) -> [pos,dir,spin]|undef` (`attachments.scad:2163`, `2798`).
- `change_anchors(named=, alias=, remove=)` modifies the named anchors *propagated* to a child,
  including aliasing a new name onto an existing anchor (`attachments.scad:2697-2744`).
- **Parts:** `define_part(name, geom, T=, inside=)` + `attach_part(name)` let one object expose
  multiple attachable sub-geometries (e.g. `tube()`'s `"inside"`, `attachments.scad:1104-1153`,
  `Tutorial-Attachment-Making`).

**Arbitrary point attachment.** Two mechanisms:

1. Attach to any legal *surface* direction vector — spheres accept any vector; cylinders accept
   any `[x,y]` angle (`Tutorial-Attachment-Basic-Positioning`).
2. For a point that is *not* a surface direction, add a `named_anchor()` and attach by name, or
   `override=` a standard anchor. There is no way to conjure an arbitrary anchor on an existing
   closed object from the outside; you extend the object's `attachable()` declaration.
3. Orthogonally, `position()` is *only a translate*, so `position(RIGHT) left(5) child;` reaches
   an arbitrary offset from a standard anchor (Tutorial-Attachment-Position).

> **Unbounded / infinite parts.** I found no support for infinite or unbounded geometries: every
> `attachable` requires a *finite* descriptor and is assumed centered (`attachments.scad:2088`).
> VNF/path/region anchors are computed from a finite point list; if the anchor ray misses the
> shape the anchor is degenerate/undefined. **Flag: I did not verify the exact failure mode**
> (assert vs garbage anchor) for a missing VNF intersection.

---

## 3. The placement verbs

Two families; keep them separate.

### 3a. Arguments to a shape module (relative to the **origin**, not a parent)

These are consumed by `attachable()` and applied in a fixed order
(`attachments.scad:2099-2104`):

| Arg | Effect |
|---|---|
| `anchor=` | Translate so the anchor point sits at the origin. Default `CENTER`. |
| `spin=` | Then rotate `spin`° **counter-clockwise about Z**. Default `0`. |
| `orient=` | Then rotate so the object's **local +Z (its "top") points along the vector**. Default `UP`. |

Exact order (doc, `attachments.scad:70-73`, `2101-2103`):
> "An object is first translated to its anchor position, then spun, then oriented."
> Processing: "* Translates so the `anchor` point is at the origin (0,0,0). * Rotates around the
> Z axis by `spin` degrees counter-clockwise. * Rotates so the top of the part points toward the
> vector `orient`."

The actual matrix (`_attach_transform`, non-attached branch, `attachments.scad:3306-3314`):
`rot_by_axis(UP→orient) · zrot(spin) · translate(-anchor_pos)` — applied to a point, the
translate runs first, then spin, then orient. Confirmed.

Physical meaning of `orient`: **"the object's top (+Z) points in this global direction"** — it is
*not* "this face points up". `orient=RIGHT` tips the top to +X; `orient=UP` is the default.
`spin` happens before `orient`, and because spin is applied *after* anchoring it is generally
**not** a rotation about the object's own center (doc, `attachments.scad:126-131`; the tutorial's
FRONT-anchored cylinder example).

2D note: `orient=` is not accepted for 2D attachables; `TOP`/`BOTTOM` map to `±Y` by the rule
"if you give an anchor in 2D that has `anchor.y=0` then the Z component is mapped to the Y
direction" (`attachments.scad:112-116`; `_force_anchor_2d`, `attachments.scad:4577-4580`).

`center=` (legacy) "just overrides the `anchor=` argument": `center=true` ≡ `anchor=CENTER`;
`center=false` chooses the built-in convention (cube: `[-1,-1,-1]`; cylinder: `BOTTOM`)
(Tutorial-Attachment-Basic-Positioning).

### 3b. Parent modules (place **children** on the parent)

| Module | Rotates child? | What it does |
|---|---|---|
| `position(at)` | **No** — translate only | Child's own anchor is placed at the parent anchor point. Source is literally `translate(anch[1]) children();` (`attachments.scad:534`). |
| `align(anchor, align=CENTER, inside=, inset=, shiftout=, overlap=)` | **No** | Places child on the face `anchor`, and *chooses the child anchor for you* so the child is flush to an edge/corner `align`. "This module never rotates the child." Any child `anchor=` is **ignored**. (`attachments.scad:592-613`) |
| `orient(anchor, spin=)` | Rotates child | Reorients the child so its top tilts toward the **parent anchor's direction** (i.e. works in the parent's local frame, unlike the child's `orient=` which uses global coordinates). `spin` overrides the anchor spin. (`attachments.scad:540-588`) |
| `attach(parent, child, …)` | Rotates child | See below. |

**`position()` vs `attach()`:** `position()` puts the child's anchor at the parent anchor but
keeps the child's orientation; `attach()` additionally *reorients* the child to the parent
anchor's direction. Tutorial-Attachment-Position contrasts a child's `orient=RIGHT` (global) vs
the `orient(RIGHT)` **module** (parent-frame) for exactly this reason.

`reorient(...)` is a **function**, not a module: it returns the transform *matrix* (or applies it
to a point/path/VNF) for a given anchor/spin/orient + geometry descriptor
(`attachments.scad:2529-2650`). It is the matrix-producing primitive that `attachable()` wraps.
There is **no standalone `spin()` module**; spin is only a parameter (and `zrot()`/`rot()` are
the generic transforms, `transforms.scad:544`).

### 3c. `attach()` — two modes

Signature (`attachments.scad:961`):
```openscad
attach(parent, child, overlap, align, spin=0, norot, inset=0, shiftout=0, inside=false, from, to)
```
Note: **`attach()` has no `orient=` parameter.** `orient=` belongs to shape modules. In the
double-arg form the child's `anchor=` **and** `orient=` are *ignored*, but the child's `spin=`
is still honored (and is usually confusing — prefer `attach(..., spin=)`).
(`attachments.scad:833-836`)

- **Double-argument (parent, child)** — the recommended form. Semantics, quoted:
  > "This module connects the `child` anchor on the child to the `parent` anchor on the parent.
  > Imagine pointing the parent and child anchor arrows at each other and pushing the objects
  > together until they meet at the anchor point. The most basic case is `attach(TOP,BOT)`, which
  > puts the bottom of the child onto the top of the parent." (`attachments.scad:804-808`)

  Mechanically, for the child (`$attach_to` branch, `_attach_transform`, `attachments.scad:3280-3298`);
  the `attachable()` doc states the intent:
  > "* Translates this part so its anchor position matches the parent's anchor position.
  > * Rotates this part so its anchor direction vector exactly opposes the parent's anchor
  >   direction vector. * Rotates this part so its anchor spin matches the parent's anchor spin."
  > (`attachments.scad:2109-2111`)

  The under-specified residual degree of freedom (spin about the joined axis) is fixed by the
  anchor's own spin; the tutorial states the two rules to predict it:
  > "1. When attaching to the TOP or BOTTOM: the FRONT of the child points to the front if
  > possible; otherwise the TOP of the child points BACK.
  > 2. When attaching to other faces, if possible the child's UP anchor will point UP; otherwise
  > the BACK of the child points up (so the FRONT is pointed down)." (Tutorial-Attachment-Attach)

- **Single-argument (parent anchor only)** — places the child's *internally defined anchor* at
  the parent anchor and rotates the child to the anchor direction, but **respects the child's
  `anchor=` and `orient=`**. `attach(TOP) cuboid(2)` puts the cube's **center** at `TOP`, so it
  half-protrudes; anchor the child `BOT` to sit it on the surface. `spin=` here is equivalent to
  `zrot()` on the child. (`attachments.scad:856-865`)

- `align=` (double-arg only) shifts the child to an edge/corner of the parent face; `inset=`
  shifts away from that edge; `overlap=` sinks the child into the parent (negative = gap);
  `inside=true` flips the anchor directions to *point together* so the child can be differenced
  via `diff()` (auto "remove" tag); `shiftout=` shifts an inside object outward to avoid
  coplanar-face z-fighting. (`attachments.scad:818-876`, Tutorial-Attachment-Attach)

---

## 4. Vector / axis helpers

From `constants.scad:180-252`, Z-up right-handed:

| Name | Vector | Meaning |
|---|---|---|
| `LEFT` | `[-1,0,0]` | X− |
| `RIGHT` | `[1,0,0]` | X+ |
| `FRONT` = `FWD` = `FORWARD` | `[0,-1,0]` | Y− (toward the viewer / "front") |
| `BACK` | `[0,1,0]` | Y+ |
| `BOTTOM` = `BOT` = `DOWN` | `[0,0,-1]` | Z− |
| `TOP` = `UP` | `[0,0,1]` | Z+ |
| `CENTER` = `CTR` = `CENTRE` | `[0,0,0]` | origin / centered |

These are dual-purpose: used as `anchor`/`orient` vectors **and** as the building blocks for
face/edge/corner *sets* (for rounding/chamfering/masks), and as edge descriptors
(`"X"`,`"Y"`,`"Z"`,`"ALL"`,`"NONE"`) — `attachments.scad:139-416`.

2D: `TOP`/`BOTTOM` collapse to `[0,1]`/`[0,-1]` by the y=0 → z→y mapping rule.

---

## 5. Worked examples (real BOSL2)

All use `include <BOSL2/std.scad>`.

**1. Attach one object on top of another (double-arg `attach`).**
```openscad
cuboid(50)
  attach(TOP,BOT) cylinder(d1=30,d2=15,h=25);
```
The child's `BOT` anchor is joined to the parent's `TOP` anchor (`attachments.scad:887-889`).

**2. Align two objects flush on a shared face / corner (`align`).**
```openscad
cuboid([50,40,15])
  align(TOP,RIGHT+FRONT)
    color("lightblue")prismoid([10,5],[7,4],height=4);
```
`align()` picks the correct child anchor (here `BOT+RIGHT+FRONT`) so the child is flush in the
top-face corner; the child would need that anchor manually if placed with `position()`
(`attachments.scad:660-663`; Tutorial-Attachment-Align).

**3. Attach at a corner with spin (arbitrary angle → child corner contacts the edge).**
```openscad
cuboid(30)
  attach(FRONT,BOT,spin=33,align=[RIGHT,LEFT,TOP,BOT,RIGHT+TOP])
    color("lightblue")cuboid(4);
```
`spin=` rotates the child about the joined anchor axis *before* alignment is computed; with a
non-multiple-of-90° spin the child's corner, not its edge, meets the parent edge
(`attachments.scad:905-908`; Tutorial-Attachment-Attach).

**4. Orient a child to a face normal — parent-frame (`orient()` module) vs global (`orient=`).**
```openscad
// parent-frame: child is tilted to match the slanted RIGHT face of the parent
prismoid([50,50],[30,30],h=40)
  position(RIGHT+TOP)
    orient(RIGHT)
      cube([15,15,25],anchor=BACK+BOT);

// global: child's +Z is pointed at global +X regardless of the parent's shape
prismoid([50,50],[30,30],h=40)
  position(RIGHT+TOP)
    cube([15,15,25],orient=RIGHT,anchor=LEFT+BOT);
```
(Tutorial-Attachment-Position, examples 11–13.)

**5. Attach to a curved surface with an arbitrary direction vector.**
```openscad
sphere(40)
  attach(RIGHT+TOP) cylinder(r=8,h=20);   // "up" is the local surface normal at the anchor
```
Contrast with `position(RIGHT+TOP)` on the same sphere, where the cylinder stays globally
vertical. (Tutorial-Attachment-Attach, Figures 1–2.)

**6. Custom named anchor + attach by name.**
```openscad
module plug(anchor, spin, orient) {
    anchors = [ named_anchor("plug", [0, sz/3, sz/2], UP, 0) ];
    attachable(anchor, spin, orient, size=[sz,sz,sz], anchors=anchors) { ... children(); }
}
// later:
socket(); right(75) plug();
attach("socket") ...  // internally, by name
```
(`attachments.scad:2399-2429`.)

---

## 6. Semantics worth copying vs avoiding

Things a reimplementation must get right:

1. **Fixed operation order: anchor → spin → orient.** Anchor translates the anchor point to the
   origin; spin is a Z-rotation applied *after* anchoring (hence generally off-center); orient
   then tips the local +Z to a global vector. `spin` is **not** "spin about the object's own
   axis". (`attachments.scad:70-73`, `2101-2103`, matrix at `3306-3314`.) — **Copy this order
   explicitly; it is the most common source of confusion.**

2. **Anchors are computed from a declared abstraction, not the mesh.** The `attachable()`
   descriptor (`size`/`size2`/`shift`, `r`/`l`, `r1`/`r2`, `vnf`/`path`/`region`) is the single
   source of truth, and the object is assumed **centered at the origin**. Rounded/chamfered
   shapes therefore have anchors *off the perimeter* unless `atype="perim"`. VNF/path anchors
   depend on `extent` (plane-projection vs ray-intersection) and on point-list sampling.
   (`attachments.scad:2088`, `417-486`, `3366+`.) — **Copy the "declared geometry descriptor"
   idea; it decouples placement from mesh generation. Treat mesh-derived anchors as a trap.**

3. **`CENTER` is the zero vector / additive identity; zero components mean "centered".** Keep the
   `offset` rule (centered components are not offset). Decide deliberately whether your anchor
   algebra allows "centered on one axis + directed on another" (BOSL2 does, via zero components).
   (`attachments.scad:3378-3379`, `2159`.)

4. **Compound anchors are commutative vector sums with a ±1 component lattice** for box-like
   shapes (quantize with `sign`), but **unquantized** for cylinders (angle) and spheres (any
   direction). — **Copy; it gives a tiny vocabulary a large reach.**

5. **`position()` = translate only; `align()` = translate + auto child-anchor, no rotation;
   `attach()` = translate + reorient (child anchor direction opposes parent anchor direction) +
   match anchor spin.** `orient()` module works in the *parent's local frame*, while a child's
   `orient=` argument works in *global* coordinates — different operators with a confusingly
   similar name. (`attachments.scad:534`, `604`, `2109-2111`, Tutorial-Attachment-Position.)

6. **`attach()`'s double-arg form overrides the child's `anchor=` and `orient=`; the single-arg
   form honors them.** If you mirror `attach()`, the override rule is load-bearing for ergonomics
   (`attach(TOP,BOT)` must "just work" regardless of the child's defaults). (`attachments.scad:833-836`,
   `863-865`.)

7. **Anchor = (position, direction, spin), and direction is *outward*.** Edge/corner directions
   are **bisectors of adjacent face normals**, not the raw sum of the anchor vector — for a cube
   the diagonal is fine, but for a prismoid the bisector is *not* `[1,1,1]/√3`. (`attachments.scad:101-103`,
   `3415-3428`.) — **Copy the bisector rule, not naive normalization.**

8. **`attach()`'s residual spin is under-specified and resolved by a rule, not by a stored
   value.** The "TOP/BOTTOM → FRONT forward; else UP as up as possible" convention must be
   reproduced or every attachment will be rotated arbitrarily. Named-anchor `spin` lets a shape
   override the default. (`attachments.scad:1022-1024`, `3455-3466`, Tutorial-Attachment-Attach.)

Things to consider avoiding or re-deciding:

- **`attach()` single vs double argument.** Two forms with different override semantics is a
  real footgun; the single-arg form exists partly for non-attachable children
  (`linear_extrude()`). A new DSL could drop it or rename it.
- **`norot`** exists but is deprecated in favor of `position()` (`attachments.scad:976-977`).
- **`inside=true` + `shiftout`/`overlap`/`inset`** are three overlapping knobs to fix coplanar
  faces / z-fighting, with sign conventions that changed in 2026 (`attachments.scad:729-730`).
  A geometry kernel without CGAL coincident-face problems may not need all three.
- **`atype` proliferation** (`box`/`perim`/`intersect`/`hull`/`extents`/`circle`) plus `cp=` plus
  `extent=` plus `offset=` is a large surface area for "where exactly is the anchor on a weird
  shape". If your kernel can compute exact surface points and normals, a single well-defined
  policy is preferable. (`attachments.scad:417-486`.)
- **Meshes vs semantics:** BOSL2 computes anchors analytically but *renders* OpenSCAD meshes;
  this works because the descriptor is declared. If your DSL has a real B-rep/CAD kernel, derive
  anchors from the declared feature/topology rather than a bounding box or a tessellation.

> **Uncertainty flags.** (a) The "CENTER is the identity" framing is derived, not quoted (see §1).
> (b) I could not confirm the exact error behavior when a VNF/path anchor ray misses the shape,
> nor any documented handling of infinite/unbounded parts — I found none. (c) Some `atype` string
> names are module-specific; the exact allowed set per module should be read from that module's
> docs. (d) The default-anchor conventions differ per module (`cyl`→`BOTTOM`, `cuboid`/`cube`→
> `CENTER`) and are inherited from OpenSCAD built-ins for backward compatibility — mirroring those
> defaults faithfully may be more confusing than choosing one uniform default.
