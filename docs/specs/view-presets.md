# View presets, projection and zoom-to-fit

Named views, a per-tab orthographic/perspective choice, and an explicit View All —
on a camera that stays where the user put it across edits and tabs.

## Why

Today the viewport has one view, and it is not the user's. `allowsCameraControl = true`
(`shell/Sources/OpenVCADShell/AppDelegate.swift:418`) gives free orbit, but the Shell
re-frames the camera from scratch on **every render** and **every tab activation**:
`present` calls `show` (`:561`), `show` calls `frameCamera` (`:577`), and `activate`
calls `show` again (`:614`). `frameCamera` puts the camera back on
`CameraFraming.suggest`'s fixed three-quarter axis (`:494-502`,
`shell/Sources/OpenVCADKit/CameraFraming.swift:16-35`). So an orbit survives only until
the next keystroke pauses for 0.35 s (`:527-540`) or the user looks at another tab.

There is no way to ask for a named direction, no way to see a true outline instead of a
perspective, and no way to fit a model that has grown past the frame. There is also no
reset: once the camera is somewhere odd, nothing but re-framing (which the app does
behind the user's back) or manual orbiting puts it back.

Three related things fix this: named views, a projection choice, and an explicit fit —
plus the rule that makes them worth having, which is that the camera belongs to the user.

## Behaviour

### The camera belongs to the document

**R1.** Each document has one remembered view state: its framing (camera position,
target, clip planes) and its projection. It lives beside the document's Mesh
(`shell/Sources/OpenVCADShell/Documents.swift:4-8`).

**R2.** A document is framed automatically **exactly once**: the first time it has a Mesh
to show. That framing is the Diagonal view fitted to the Mesh — today's
`CameraFraming.suggest` (`CameraFraming.swift:16-35`), unchanged. A document created by
File ▸ New Model (⌘T, `AppDelegate.swift:673`) or File ▸ New OpenSCAD Script (⇧⌘T,
`:676-678`) has no Mesh until its first render lands, and is framed then.

**R3.** There is no other automatic camera movement. A render that replaces the Mesh does
**not** re-frame. Activating a tab restores that tab's remembered view and does **not**
re-frame.

**R4.** One exception, named: **the clip planes.** `frameCamera` currently writes `zNear`
and `zFar` from the framing on every render (`:500-501`), and that stays. They are
recomputed from the new Mesh on every render so that a Mesh which outgrows the remembered
clip volume is not silently cut in half — the bug `docs/research/shell-spike.md:47-50`
records, where SceneKit's default `zFar` of 100 clipped a 20 mm cube. Position,
orientation and target are never touched by this; only the near and far planes are, and
they change what is clipped, never where the camera is or how big the model looks.

**R5.** Switching tabs restores the Mesh, the camera position, orientation and target, the
clip planes, and the projection. Switching away and back returns the exact view — including
after the user has orbited.

**R6.** Edits preserve the camera. A model that grows beyond the frame is deliberately
**not** re-fitted: View All is the answer, and it is the user's to ask for.

**R7.** Closing a tab forgets its view state, with the rest of the document. Reopening the
same file frames fresh (R2). Opening a file that is already open selects its existing tab
(`:703-709`) and that tab's view is untouched, because the document was never closed.

**R8.** Nothing about the view is persisted. Not in `UserDefaults`, not in the `.ocad` or
`.scad` file. ADR-0012 keeps the Shell out of `NSDocument`, so there is no per-document
store; the file is the source and holds no view state; and the only settings persisted
today are app-wide (the Kernel backend key, `:97` and `:142-151`, and `RecentFiles`, `:92`).
A view that survived a quit but not a tab close would be inconsistent, so it does neither.

### The presets

**R9.** Eight presets, OpenSCAD's names and set: **Top, Bottom, Left, Right, Front, Back,
Diagonal, Center.**

**R10.** The Shell's world has +Z up (`:422`). An orientation preset puts the camera on the
named axis, at the current distance from the target, looking at the target: Right = +X,
Left = −X, Back = +Y, Front = −Y, Top = +Z, Bottom = −Z. Front is −Y because that is the
side the existing three-quarter view looks from (`CameraFraming.swift:28-29`: the camera
sits at `cx + 0.6d, cy − 0.7d, cz + 0.5d`), so Front agrees with the view the app opens
with.

**R11.** Diagonal is that same three-quarter direction, normalised: (0.6, −0.7, 0.5).
`CameraFraming.suggest` and the Diagonal preset are the same direction by construction;
the difference is only that the preset applies it to the current distance rather than to
the fitted one.

**R12.** The up vector is +Z for every preset except Top and Bottom, where +Z is the view
axis itself and therefore degenerate; those two use +Y. Top and Bottom are mirror images
of one another and neither is rolled. (Unverified: how SceneKit's camera controller handles
a degenerate up vector is not pinned anywhere in this repository; the requirement is that
the two are not degenerate and are mirrors.)

**R13.** **A preset changes orientation only.** It keeps the target and the distance from
the target. A preset never changes the zoom, so pressing Top after orbiting to a
comfortable distance shows the same object size from above. Applying a preset the view is
already in is idempotent.

**R14.** **Center** is the one preset that changes the target and not the orientation: it
moves the target to the Mesh's bounding-box centre (`Mesh.bounds`,
`shell/Sources/OpenVCADKit/Mesh.swift:53-61`) while keeping the camera's offset from the
target, so direction and distance are unchanged. It is how the user recovers after a pan
has pushed the model off the centre of orbit.

**R15.** Rejected, by name: a preset that also fits. It would make Top on a long thin rod
zoom to something wildly different from Top on a cube, and it would collapse "which
direction am I looking from" and "how far away am I" into one setting. The distance is
View All's job and the user's own scroll; the direction is the preset's.

**R16.** An orientation preset needs no Mesh — it only reorients — so all seven are
available whenever a document is open. Center and View All need a Mesh and are gated on
having one (R27).

**R17.** A preset does not re-render, does not touch the Mesh, and does not clear a held
exact render (`exact-render.md`).

### Projection

**R18.** Two projections: **perspective**, which is today's (the Shell never sets
`usesOrthographicProjection`, so it is SceneKit's default `false`, `:473-475`), and
**orthographic**, which the orientation gizmo's own camera already uses (`:976-977`).
View ▸ Orthographic is a checkable item; unchecking returns to perspective.

**R19.** **The choice is per tab**, stored in the same per-document view state as the
camera (R1). It is a property of a camera — SceneKit's
`SCNCamera.usesOrthographicProjection` — and the camera is per tab, so one record covers
both. A document's shape also decides which is right: a flat plate wants orthographic for a
true outline, an assembly the user wants to see inside wants perspective. A global switch
would silently change the appearance of a document the user had already set up. This is
deliberately unlike the app-wide settings — the Kernel backend (`:97`), axes and gizmo
visibility (`:86`, `:102`) — which are properties of the app's tooling rather than of a view.

**R20.** **Switching projection never changes the zoom.** The orthographic scale is derived
from the camera's current distance and field of view so that the visible extent at the
target plane is unchanged: a half-height of `distance * tan(fov / 2)`, with the projection
direction vertical. The field of view is never set by the Shell (`:473-475` sets only
`zNear` and `zFar`), so it is SceneKit's default of 60° — **unverified**: that value is not
in this repository. If SceneKit's `orthographicScale` is not the vertical half-height of
the visible area, the implementer must use the mapping that makes the invariant true. The
invariant, not the formula, is the requirement.

**R21.** A tab that has never rendered is in perspective, and a document remembers its
choice across tab switches and across presets.

**R22.** View All in orthographic fits by setting the orthographic scale as well as the
distance, so the fit is real in both projections rather than only moving a camera whose
distance does not affect apparent size.

### View All

**R23.** View All is an explicit action (View ▸ View All). It sets the target to the Mesh's
bounding-box centre, the distance to the fit distance, the clip planes, and — in
orthographic — the orthographic scale. It **keeps the current orientation**: Diagonal then
View All is a framed three-quarter view, Top then View All is a fitted plan.

**R24.** The fit distance is `CameraFraming.suggest`'s existing rule: `radius` is half the
bounding-box diagonal, `distance = max(radius * 3.5, 1)`, `zNear = distance * 0.01`,
`zFar = distance * 20` (`CameraFraming.swift:25-34`). One rule, used by the first frame
(R2) and by View All, so the two cannot disagree.

**R25.** **Zero extent.** A Mesh whose vertices all coincide, or which has a single vertex,
has `radius == 0`; the existing formula already yields `distance = 1`, `zNear = 0.01`,
`zFar = 20` (`:25-26`). View All centres on that point at a 1 mm distance and the Mesh is
inside the frame. No special case is added.

**R26.** **No Mesh.** `Mesh.bounds` is `nil` when there are no vertices
(`Mesh.swift:53-55`), and `CameraFraming.suggest` returns `nil` for such a Mesh
(`CameraFraming.swift:17`; tested at
`shell/Tests/OpenVCADKitTests/CameraFramingTests.swift:33-35`). View All then has nothing
to fit: the item is **disabled** — the mechanism Export STL already uses
(`AppDelegate.swift:214-215`) — and the camera is untouched. There is no default or unit
framing to fall back on.

**R27.** With no document open there is no window at all (the last tab closing closes it,
`:780-781`), so Center and View All are unavailable, as are all the presets.

**R28.** View All does not consider the axes. They are drawn to a fixed
`Axes.infiniteLength` of 1 000 000 mm (`shell/Sources/OpenVCADKit/Axes.swift:19`),
deliberately beyond the frame; fitting them would make every model a dot.

**R29.** View All does not re-render, does not touch the Mesh, and does not clear a held
exact render.

### The menu

**R30.** The View menu (`:319-332`) gains, above the existing items: the eight presets,
View All (⌘⇧A), Orthographic, then a separator, then Show Axes and Show Orientation
(`:321-322`) and the Kernel submenu (`:325-330`) exactly as they are. The presets are flat
in the View menu, as they are in OpenSCAD, rather than behind a submenu. Only View All
carries a key equivalent; the presets are menu items, and their bindings are not
load-bearing.

## Where it lives

**Kit** (`OpenVCADKit`, Foundation-only, covered by `swift test`):

- `ViewPreset`: the eight names, and the direction and up vector for each (R10-R12).
- `CameraFraming` gains the preset application — given a current framing and a Mesh, the
  new framing — with the distance-preserving rule (R13), Center's target-only rule (R14),
  the fit for a Mesh at a given orientation (R23-R24), and the clip-plane rule for a camera
  that is not at the fit distance (R4). `suggest` keeps its meaning: the Diagonal fit, which
  is what R2 uses.
- `Projection` (perspective | orthographic) and the half-height-from-distance rule (R20).
- `ViewState`: the framing plus the projection, `Equatable` — the value a document holds.

**AppKit** (`OpenVCADShell`, untested): the menu items and their `validateMenuItem`; writing
a `ViewState` into the SceneKit camera node and reading it back when leaving a tab
(`SCNNode.position`, `look(at:up:localFront:)`, and `SCNCamera`'s `zNear`, `zFar`,
`usesOrthographicProjection`, `orthographicScale` — `:496-501`, `:976-977`); holding a
`ViewState` on `Document` (`Documents.swift:4`).

Everything here is arithmetic on numbers a headless test can check, so ADR-0011 puts it in
the Kit and leaves AppKit the thin wiring that cannot be tested at all
(`shell/README.md:122-123`).

## Not in this feature

- Named views beyond the eight. No "save this view", no per-document bookmarks.
- **No persistence of the camera to disk** — nothing in `UserDefaults`, nothing in the
  `.ocad`/`.scad` file (R8).
- **No automatic re-fit.** An edit that makes the Mesh larger leaves it partly out of frame
  until the user asks (R6). The current re-frame-on-every-render behaviour does not survive
  in any form.
- No view animation or interpolation: a preset applies immediately.
- No per-preset distance or zoom, and no zoom control beyond SceneKit's own scroll and drag
  (`allowsCameraControl`, `:418`).
- No change to the orientation gizmo, which keeps its own orthographic camera
  (`:972-998`), or to the axes' extent, visibility or numbering.
- No "look at selection" and no selection: the Shell has no picking.
- No camera state for anything but the viewport.

## Validation

Headless (`swift test`, `shell/Tests/OpenVCADKitTests/`):

- **Each preset lands on its axis.** For every preset, the unit vector from target to
  position equals the preset's direction to tolerance; Top and Bottom are antiparallel; the
  up vector is not parallel to the view direction for any preset (R10-R12).
- **Each preset preserves the distance and the target.** `|position − target|` and the
  target are unchanged for every preset except Center, and applying a preset twice equals
  applying it once (R13).
- **Center moves only the target.** For a Mesh whose bounds are not centred on the origin,
  the new target is the bounding-box centre and the position moves by the same delta;
  distance and orientation are unchanged (R14).
- **View All shows the whole Mesh.** The existing
  `CameraFramingTests.testFramingShowsTheEntireMeshForVariousSizes`
  (`CameraFramingTests.swift:16-25`) extends to View All and to View All at each preset's
  orientation: eight orientations × the sizes 0.5, 2, 20, 200, 5000, each passing
  `CameraFraming.showsEntirely` (R23-R24).
- **Zero extent fits.** View All on a zero-extent Mesh returns a framing with distance 1,
  `zNear` 0.01, `zFar` 20, and `showsEntirely` is true (R25).
- **No Mesh has no fit.** View All on an empty Mesh returns `nil` — the existing
  `testEmptyMeshHasNoFraming` (`:33-35`), reused (R26).
- **Projection round-trips.** The orthographic half-height equals `distance * tan(fov / 2)`
  for a range of distances, and perspective → orthographic → perspective returns the same
  framing (R20).
- **Projection is part of the state.** A `ViewState` with a camera in orthographic differs
  from the same camera in perspective, so a tab cannot silently lose the choice (R19).

Needs a person at the screen — the GUI has no headless tests
(`shell/README.md:122-123`), and every one of these is a rendered image:

- That the viewport is **not** re-framed when an edit lands, which is the whole point.
- That switching tabs and back restores the orbit the user made.
- That toggling the projection does not visibly change the zoom (R20).
- That Top and Bottom are neither rolled nor degenerate on screen (R12).
- That the eight presets and View All are enabled, and View All is greyed out with no Mesh.
