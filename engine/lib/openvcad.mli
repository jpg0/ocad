(** The Modelling DSL: a pure OCaml library for describing solids (ADR-0007).

    A Model is ordinary OCaml ending in a {!shape} expression.

    {[
      open Openvcad

      translate ~by:(v (-10.) (-10.) 0.) (cube ~size:(v 20. 20. 20.) ())
      -- cylinder ~radius:5. ~height:40. ()
    ]}

    Primitives are centred on their bounding-box centre and take [~anchor] and
    [~orient] (ADR-0006/0008); placement uses named anchors and {!attach}.
    Units are millimetres by convention.

    This library only builds values — it never calls the geometry kernel. Pass a
    {!shape} to {!to_request} to get the tree the Kernel consumes. *)

(** A vector, in millimetres. *)
type vec

(** An opaque solid. Compose it; do not pattern-match it. *)
type shape

(** {1 Vectors} *)

val v : float -> float -> float -> vec
(** [v x y z] *)

val top : vec
val bottom : vec
val left : vec
val right : vec
val front : vec
val back : vec

val center : vec
(** The zero vector; combining it is a no-op. *)

val dir : vec list -> vec
(** Sum of a list: [dir [top; left; front]] is a corner, [dir []] is [center]. *)

val vadd : vec -> vec -> vec
val vscale : float -> vec -> vec
val dot : vec -> vec -> float
val cross : vec -> vec -> vec
val norm : vec -> float
val vx : vec -> float
val vy : vec -> float
val vz : vec -> float

(** {1 Primitives}

    All are centred on their bounding-box centre. [~anchor] translates the shape
    so that point sits at the origin; [~orient] tips the shape's +Z along the
    given direction. Both are no-ops when omitted (so an omitted [~anchor] is,
    for a centred primitive, its centre). *)

val cube : ?anchor:vec -> ?orient:vec -> size:vec -> unit -> shape

val sphere : ?anchor:vec -> ?orient:vec -> radius:float -> unit -> shape

val cylinder : ?anchor:vec -> ?orient:vec -> radius:float -> height:float -> unit -> shape

val cone :
  ?anchor:vec ->
  ?orient:vec ->
  radius_bottom:float ->
  radius_top:float ->
  height:float ->
  unit ->
  shape

val torus :
  ?anchor:vec -> ?orient:vec -> major_radius:float -> minor_radius:float -> unit -> shape

(** {1 Booleans}

    List forms for building from many pieces, plus binary operators. *)

val union : shape list -> shape
val intersection : shape list -> shape

val difference : shape -> shape list -> shape
(** [difference base [a; b]] is [base] with [a] and [b] removed. *)

val intersect : shape -> shape -> shape
val ( ++ ) : shape -> shape -> shape
val ( -- ) : shape -> shape -> shape

(** {1 Transforms}

    Shape-first and pipe-friendly: [s |> translate ~by:u]. *)

val translate : ?anchor:vec -> ?orient:vec -> by:vec -> shape -> shape
val rotate : ?anchor:vec -> ?orient:vec -> angles:vec -> shape -> shape
(** Euler angles in degrees, applied X then Y then Z. *)

val scale : ?anchor:vec -> ?orient:vec -> by:vec -> shape -> shape

val mirror : ?anchor:vec -> ?orient:vec -> origin:vec -> normal:vec -> shape -> shape

(** {1 Placement} *)

val attach : ?spin:float -> at:vec -> shape -> shape -> shape
(** [parent |> attach ~at:anchor child] — the child is the first argument and
    the parent the last, so [|>] reads as "attach a child to this". Places the
    child's origin at [parent]'s [anchor], reorienting the child's +Z along that
    anchor's outward direction, with a deterministic residual spin (override
    with [~spin], in degrees). Returns the *placed child*; combine with {!union}
    (e.g. [union [base; base |> attach ~at:top post]]) so the boolean tree does
    not contain a duplicated, overlapping parent — which forces vcad's mesh
    fallback and drops fidelity to triangle soup. *)

(** {1 Observation} *)

val bounds : shape -> vec * vec
(** [bounds s] is the analytic [(lo, hi)] box. Exact for axis-aligned
    primitives, conservative after rotation and for unions/intersections. *)

val to_request : ?deg:float -> shape -> string
(** Flatten to the Kernel request (ADR-0005). Deterministic: canonical
    post-order ids, identical subtrees shared. [deg] is the per-request
    tessellation tolerance in degrees (default 15). *)
