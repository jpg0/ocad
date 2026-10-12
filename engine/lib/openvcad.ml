(* The Modelling DSL — pure core (ADR-0007).

   Builds an immutable [shape] value; never calls the Kernel. [to_request]
   flattens it to the flat DAG the Kernel consumes (ADR-0005) by a canonical
   post-order walk that renumbers nodes and dedupes structurally identical
   subtrees, so the output is deterministic and hashes are stable across edits.

   Primitives are centred on their bounding-box centre (ADR-0006) and carry
   analytic bounds, which anchors need and which need no Kernel call (ADR-0008).
   Placement is a single verb, [attach], with BOSL2 semantics.

   Per-primitive [~segments] (true faceting) is deliberately absent — see
   ADR-0009. *)

(* ------------------------------------------------------------------ *)
(* Vectors                                                             *)
(* ------------------------------------------------------------------ *)

type vec = { x : float; y : float; z : float }

let v x y z = { x; y; z }
let top = v 0. 0. 1.
let bottom = v 0. 0. (-1.)
let left = v (-1.) 0. 0.
let right = v 1. 0. 0.
let front = v 0. (-1.) 0.
let back = v 0. 1. 0.
let center = v 0. 0. 0.

let vadd a b = v (a.x +. b.x) (a.y +. b.y) (a.z +. b.z)
let vsub a b = v (a.x -. b.x) (a.y -. b.y) (a.z -. b.z)
let vscale s a = v (s *. a.x) (s *. a.y) (s *. a.z)
let dot a b = (a.x *. b.x) +. (a.y *. b.y) +. (a.z *. b.z)

let cross a b =
  v
    ((a.y *. b.z) -. (a.z *. b.y))
    ((a.z *. b.x) -. (a.x *. b.z))
    ((a.x *. b.y) -. (a.y *. b.x))

let norm a = sqrt (dot a a)

let normalize a =
  let n = norm a in
  if n = 0. then a else vscale (1. /. n) a

let dir = List.fold_left vadd center

let vx a = a.x
let vy a = a.y
let vz a = a.z

(* ------------------------------------------------------------------ *)
(* Bounds                                                              *)
(* ------------------------------------------------------------------ *)

type box = { lo : vec; hi : vec }

let box lo hi = { lo; hi }

let box_union a b =
  {
    lo = v (min a.lo.x b.lo.x) (min a.lo.y b.lo.y) (min a.lo.z b.lo.z);
    hi = v (max a.hi.x b.hi.x) (max a.hi.y b.hi.y) (max a.hi.z b.hi.z);
  }

let box_inter a b =
  {
    lo = v (max a.lo.x b.lo.x) (max a.lo.y b.lo.y) (max a.lo.z b.lo.z);
    hi = v (min a.hi.x b.hi.x) (min a.hi.y b.hi.y) (min a.hi.z b.hi.z);
  }

let corners b =
  let xs = [ b.lo.x; b.hi.x ] and ys = [ b.lo.y; b.hi.y ] and zs = [ b.lo.z; b.hi.z ] in
  List.concat_map
    (fun x ->
      List.concat_map (fun y -> List.map (fun z -> v x y z) zs) ys)
    xs

let box_of_points pts =
  match pts with
  | [] -> invalid_arg "Openvcad: empty point set"
  | p0 :: rest ->
      List.fold_left
        (fun acc p ->
          {
            lo = v (min acc.lo.x p.x) (min acc.lo.y p.y) (min acc.lo.z p.z);
            hi = v (max acc.hi.x p.x) (max acc.hi.y p.y) (max acc.hi.z p.z);
          })
        { lo = p0; hi = p0 } rest

(* ------------------------------------------------------------------ *)
(* Rotations (3x3, row-major)                                          *)
(* ------------------------------------------------------------------ *)

let mat_id = [| 1.; 0.; 0.; 0.; 1.; 0.; 0.; 0.; 1. |]

let mat_apply m p =
  v
    ((m.(0) *. p.x) +. (m.(1) *. p.y) +. (m.(2) *. p.z))
    ((m.(3) *. p.x) +. (m.(4) *. p.y) +. (m.(5) *. p.z))
    ((m.(6) *. p.x) +. (m.(7) *. p.y) +. (m.(8) *. p.z))

let mat_mul a b =
  Array.init 9 (fun i ->
      let r = i / 3 and c = i mod 3 in
      (a.((r * 3) + 0) *. b.((0 * 3) + c))
      +. (a.((r * 3) + 1) *. b.((1 * 3) + c))
      +. (a.((r * 3) + 2) *. b.((2 * 3) + c)))

(* vcad's Rotate applies Euler X, then Y, then Z, i.e. R = Rz * Ry * Rx. *)
let mat_of_euler ~ax ~ay ~az =
  let d = Float.pi /. 180. in
  let cx = cos (ax *. d) and sx = sin (ax *. d) in
  let cy = cos (ay *. d) and sy = sin (ay *. d) in
  let cz = cos (az *. d) and sz = sin (az *. d) in
  [|
    cz *. cy;
    (cz *. sy *. sx) -. (sz *. cx);
    (cz *. sy *. cx) +. (sz *. sx);
    sz *. cy;
    (sz *. sy *. sx) +. (cz *. cx);
    (sz *. sy *. cx) -. (cz *. sx);
    -.sy;
    cy *. sx;
    cy *. cx;
  |]

let mat_of_axis_angle axis ang =
  let { x; y; z } = normalize axis in
  let c = cos ang and s = sin ang and t = 1. -. cos ang in
  [|
    (t *. x *. x) +. c;
    (t *. x *. y) -. (s *. z);
    (t *. x *. z) +. (s *. y);
    (t *. x *. y) +. (s *. z);
    (t *. y *. y) +. c;
    (t *. y *. z) -. (s *. x);
    (t *. x *. z) -. (s *. y);
    (t *. y *. z) +. (s *. x);
    (t *. z *. z) +. c;
  |]

(* Minimal rotation taking +Z to [d] (the "orient" transform). *)
let mat_from_up d =
  let d = normalize d in
  if d.z >= 1. -. 1e-12 then mat_id
  else if d.z <= -1. +. 1e-12 then mat_of_axis_angle (v 1. 0. 0.) Float.pi
  else mat_of_axis_angle (cross top d) (acos (max (-1.) (min 1. d.z)))

(* Inverse of [mat_of_euler]: recover (ax, ay, az) in degrees. *)
let euler_of_mat m =
  let r = 180. /. Float.pi in
  let b = asin (max (-1.) (min 1. (-. m.(6)))) in
  let a = atan2 m.(7) m.(8) in
  let g = atan2 m.(3) m.(0) in
  v (a *. r) (b *. r) (g *. r)

(* ------------------------------------------------------------------ *)
(* The tree                                                            *)
(* ------------------------------------------------------------------ *)

type prim =
  | Cube of vec
  | Sphere of float
  | Cylinder of float * float
  | Cone of float * float * float
  | Torus of float * float

type node =
  | Prim of prim
  | Union of shape * shape
  | Intersection of shape * shape
  | Difference of shape * shape
  | Translate of vec * shape
  | Rotate of vec * shape
  | Scale of vec * shape
  | Mirror of vec * vec * shape

and shape = { node : node; bounds : box }

let mk node bounds = { node; bounds }

(* The point of a box named by an anchor vector (components in [-1, 1]). *)
let anchor_point (b : box) (a : vec) =
  let lerp lo hi t = lo +. (t *. (hi -. lo)) in
  v
    (lerp b.lo.x b.hi.x ((a.x +. 1.) /. 2.))
    (lerp b.lo.y b.hi.y ((a.y +. 1.) /. 2.))
    (lerp b.lo.z b.hi.z ((a.z +. 1.) /. 2.))

let translate_box by b = { lo = vadd b.lo by; hi = vadd b.hi by }
let rotate_box m b = box_of_points (List.map (mat_apply m) (corners b))

(* Apply a shape's own [~anchor]/[~orient] arguments: anchor→origin, then
   +Z→orient. Order matches BOSL2 (ADR-0008). Both are no-ops when omitted, so
   a primitive is already centred and a transform is not silently recentred. *)
let place ?anchor ?orient (s : shape) : shape =
  let s =
    match anchor with
    | None -> s
    | Some a -> (
        let t = vscale (-1.) (anchor_point s.bounds a) in
        if t.x = 0. && t.y = 0. && t.z = 0. then s
        else mk (Translate (t, s)) (translate_box t s.bounds))
  in
  match orient with
  | None -> s
  | Some o ->
      let m = mat_from_up o in
      if m = mat_id then s else mk (Rotate (euler_of_mat m, s)) (rotate_box m s.bounds)

(* ------------------------------------------------------------------ *)
(* Primitives (centred; ADR-0006)                                      *)
(* ------------------------------------------------------------------ *)

(* vcad's Cube/Cylinder/Cone are corner- or z-from-0, so a centred primitive
   (ADR-0006) is lowered to the raw op plus a translate. Sphere and torus are
   already centred. *)
let centred raw offset =
  if offset.x = 0. && offset.y = 0. && offset.z = 0. then raw
  else mk (Translate (offset, raw)) (translate_box offset raw.bounds)

let cube ?anchor ?orient ~size () =
  if size.x <= 0. || size.y <= 0. || size.z <= 0. then
    invalid_arg "Openvcad.cube: size must be positive";
  let raw = mk (Prim (Cube size)) (box (v 0. 0. 0.) size) in
  place ?anchor ?orient (centred raw (vscale (-0.5) size))

let sphere ?anchor ?orient ~radius () =
  if radius <= 0. then invalid_arg "Openvcad.sphere: radius must be positive";
  let r = v radius radius radius in
  place ?anchor ?orient (mk (Prim (Sphere radius)) (box (vscale (-1.) r) r))

let cylinder ?anchor ?orient ~radius ~height () =
  if radius <= 0. || height <= 0. then
    invalid_arg "Openvcad.cylinder: radius and height must be positive";
  let raw =
    mk (Prim (Cylinder (radius, height)))
      (box (v (-.radius) (-.radius) 0.) (v radius radius height))
  in
  place ?anchor ?orient (centred raw (v 0. 0. (-.height /. 2.)))

let cone ?anchor ?orient ~radius_bottom ~radius_top ~height () =
  if radius_bottom <= 0. || radius_top < 0. || height <= 0. then
    invalid_arg "Openvcad.cone: radii must be non-negative (bottom positive) and height positive";
  let r = max radius_bottom radius_top in
  let raw =
    mk (Prim (Cone (radius_bottom, radius_top, height)))
      (box (v (-.r) (-.r) 0.) (v r r height))
  in
  place ?anchor ?orient (centred raw (v 0. 0. (-.height /. 2.)))

let torus ?anchor ?orient ~major_radius ~minor_radius () =
  if major_radius <= 0. || minor_radius <= 0. then
    invalid_arg "Openvcad.torus: radii must be positive";
  let r = major_radius +. minor_radius in
  let b = box (v (-.r) (-.r) (-.minor_radius)) (v r r minor_radius) in
  place ?anchor ?orient (mk (Prim (Torus (major_radius, minor_radius))) b)

(* ------------------------------------------------------------------ *)
(* Booleans                                                            *)
(* ------------------------------------------------------------------ *)

let union = function
  | [] -> invalid_arg "Openvcad.union: empty list"
  | x :: xs ->
      List.fold_left
        (fun a b -> mk (Union (a, b)) (box_union a.bounds b.bounds))
        x xs

let intersection = function
  | [] -> invalid_arg "Openvcad.intersection: empty list"
  | x :: xs ->
      List.fold_left
        (fun a b -> mk (Intersection (a, b)) (box_inter a.bounds b.bounds))
        x xs

(* Bounds of a difference are the base's. *)
let difference base rest =
  List.fold_left (fun a b -> mk (Difference (a, b)) a.bounds) base rest

let intersect a b = intersection [ a; b ]
let ( ++ ) a b = union [ a; b ]
let ( -- ) a b = difference a [ b ]

(* ------------------------------------------------------------------ *)
(* Transforms                                                          *)
(* ------------------------------------------------------------------ *)

let translate ?anchor ?orient ~by s =
  place ?anchor ?orient (mk (Translate (by, s)) (translate_box by s.bounds))

let rotate ?anchor ?orient ~angles s =
  let m = mat_of_euler ~ax:angles.x ~ay:angles.y ~az:angles.z in
  place ?anchor ?orient (mk (Rotate (angles, s)) (rotate_box m s.bounds))

let scale ?anchor ?orient ~by s =
  let sc p = v (p.x *. by.x) (p.y *. by.y) (p.z *. by.z) in
  place ?anchor ?orient (mk (Scale (by, s)) (box_of_points (List.map sc (corners s.bounds))))

let mirror ?anchor ?orient ~origin ~normal s =
  if norm normal = 0. then invalid_arg "Openvcad.mirror: normal must be non-zero";
  let n = normalize normal in
  let refl p = vsub p (vscale (2. *. dot (vsub p origin) n) n) in
  place ?anchor ?orient
    (mk (Mirror (origin, normal, s)) (box_of_points (List.map refl (corners s.bounds))))

(* ------------------------------------------------------------------ *)
(* Placement: one verb (ADR-0008)                                      *)
(* ------------------------------------------------------------------ *)

(* Place [child] so its origin sits at [parent]'s anchor [at], reoriented so
   the child's +Z points along the anchor's outward direction, with BOSL2's
   residual spin (its minimal rotation is exactly "front forward / up as up as
   possible"), overridable with [spin]. Returns the *placed child*; combine with
   [union] explicitly — attaching several children to one parent and unioning
   them keeps the boolean tree free of duplicated overlapping parents, which
   would otherwise force vcad's mesh fallback. *)
let attach ?(spin = 0.) ~at child parent =
  let p = anchor_point parent.bounds at in
  let d = normalize at in
  let base = mat_from_up d in
  let m =
    if spin = 0. then base else mat_mul (mat_of_axis_angle d (spin *. Float.pi /. 180.)) base
  in
  let rc =
    if m = mat_id then child else mk (Rotate (euler_of_mat m, child)) (rotate_box m child.bounds)
  in
  mk (Translate (p, rc)) (translate_box p rc.bounds)

(* ------------------------------------------------------------------ *)
(* Flattening (ADR-0005/0007)                                          *)
(* ------------------------------------------------------------------ *)

(* Canonical float rendering: -0. and 0. must not differ in the output. *)
let num f =
  let f = if f = 0. then 0. else f in
  Printf.sprintf "%.17g" f

let to_request ?(deg = 15.) (shape : shape) : string =
  let ids : (string, int) Hashtbl.t = Hashtbl.create 64 in
  let entries : (int * string) list ref = ref [] in
  let count = ref 0 in
  let intern key =
    match Hashtbl.find_opt ids key with
    | Some id -> id
    | None ->
        incr count;
        let id = !count in
        Hashtbl.add ids key id;
        entries := (id, key) :: !entries;
        id
  in
  (* Children are visited before their parent, and left before right, so ids
     are a deterministic post-order. Identical subtrees intern to one id. *)
  let rec go (s : shape) : int =
    let json =
      match s.node with
      | Prim (Cube size) ->
          Printf.sprintf {|{"type":"Cube","size":[%s,%s,%s]}|} (num size.x) (num size.y)
            (num size.z)
      | Prim (Sphere r) ->
          Printf.sprintf {|{"type":"Sphere","radius":%s,"segments":0}|} (num r)
      | Prim (Cylinder (r, h)) ->
          Printf.sprintf {|{"type":"Cylinder","radius":%s,"height":%s,"segments":0}|} (num r)
            (num h)
      | Prim (Cone (rb, rt, h)) ->
          Printf.sprintf
            {|{"type":"Cone","radius_bottom":%s,"radius_top":%s,"height":%s,"segments":0}|}
            (num rb) (num rt) (num h)
      | Prim (Torus (major, minor)) ->
          Printf.sprintf
            {|{"type":"Torus","major_radius":%s,"minor_radius":%s,"segments":0}|} (num major)
            (num minor)
      | Union (a, b) ->
          let ia = go a in
          let ib = go b in
          Printf.sprintf {|{"type":"Union","left":%d,"right":%d}|} ia ib
      | Intersection (a, b) ->
          let ia = go a in
          let ib = go b in
          Printf.sprintf {|{"type":"Intersection","left":%d,"right":%d}|} ia ib
      | Difference (a, b) ->
          let ia = go a in
          let ib = go b in
          Printf.sprintf {|{"type":"Difference","left":%d,"right":%d}|} ia ib
      | Translate (by, c) ->
          let ic = go c in
          Printf.sprintf {|{"type":"Translate","child":%d,"offset":[%s,%s,%s]}|} ic (num by.x)
            (num by.y) (num by.z)
      | Rotate (ang, c) ->
          let ic = go c in
          Printf.sprintf {|{"type":"Rotate","child":%d,"angles":[%s,%s,%s]}|} ic (num ang.x)
            (num ang.y) (num ang.z)
      | Scale (f, c) ->
          let ic = go c in
          Printf.sprintf {|{"type":"Scale","child":%d,"factor":[%s,%s,%s]}|} ic (num f.x)
            (num f.y) (num f.z)
      | Mirror (o, n, c) ->
          let ic = go c in
          Printf.sprintf
            {|{"type":"Mirror","child":%d,"plane_origin":[%s,%s,%s],"plane_normal":[%s,%s,%s]}|}
            ic (num o.x) (num o.y) (num o.z) (num n.x) (num n.y) (num n.z)
    in
    intern json
  in
  let root = go shape in
  let nodes = List.sort (fun (a, _) (b, _) -> compare a b) !entries in
  let nodes_json =
    String.concat ","
      (List.map (fun (id, j) -> Printf.sprintf {|"%d":%s|} id j) nodes)
  in
  Printf.sprintf {|{"tree":{"nodes":{%s},"root":%d},"tessellation":{"deg":%s}}|} nodes_json root
    (num deg)

(* ------------------------------------------------------------------ *)
(* Observers                                                           *)
(* ------------------------------------------------------------------ *)

let bounds s = (s.bounds.lo, s.bounds.hi)
