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

let mat_from_up d =
  let d = normalize d in
  if d.z >= 1. -. 1e-12 then mat_id
  else if d.z <= -1. +. 1e-12 then mat_of_axis_angle (v 1. 0. 0.) Float.pi
  else mat_of_axis_angle (cross top d) (acos (max (-1.) (min 1. d.z)))

let euler_of_mat m =
  let r = 180. /. Float.pi in
  let b = asin (max (-1.) (min 1. (-. m.(6)))) in
  let a = atan2 m.(7) m.(8) in
  let g = atan2 m.(3) m.(0) in
  v (a *. r) (b *. r) (g *. r)


type prim =
  | Cube of vec
  | Sphere of float
  | Cylinder of float * float
  | Cone of float * float * float
  | Torus of float * float
  | Square of float * float
  | Circle of float * int
  | Polygon of (float * float) list

type join = Round | Sharp | Chamfer

type caps = No_caps | Flat_caps | Rounded_caps of float

type spine =
  | Spine_points of vec list
  | Spine_polyline of vec list
  | Spine_bspline of vec list
  | Spine_arc of { start : vec; mid : vec; end_ : vec }
  | Spine_circle of { center : vec; normal : vec; radius : float }

type loft_rim =
  | Loft_fillet of float
  | Loft_chamfer of { width : float; height : float }

type edges = bool array

type treatment = { kind : string; size : float; set : edges }

type profile =
  | Profile_points of (float * float) list
  | Profile_shape of shape

and node =
  | Prim of prim
  | Text2D of { text : string; font : string; size : float }
  | Union of shape * shape
  | Intersection of shape * shape
  | Difference of shape * shape
  | Translate of vec * shape
  | Rotate of vec * shape
  | Scale of vec * shape
  | Mirror of vec * vec * shape
  | Linear_extrude of {
      child : shape;
      height : float;
      center : bool;
      twist : float;
      scale : float * float;
      slices : int;
    }
  | Rotate_extrude of { child : shape; angle : float; segments : int }
  | Hull of shape
  | Offset of { child : shape; delta : float; segments : int; join : join }
  | Projection of { child : shape; cut : bool }
  | Resize of { child : shape; size : vec; auto : bool * bool * bool }
  | Affine of float list * shape
  | Edge_blend of { child : shape; treatments : treatment list; trimcorners : bool }
  | Polyhedron of vec list * int list list
  | Step_import of string
  | Sweep of {
      profile : profile;
      spine : spine;
      closed : bool;
      caps : caps;
    }
  | Loft of {
      profile : profile;
      layers : (float * float) list;
      join : join;
      caps : bool;
      smooth : bool;
      bottom : loft_rim option;
      top : loft_rim option;
    }

and shape = { node : node; bounds : box }

let mk node bounds = { node; bounds }

let anchor_point (b : box) (a : vec) =
  let lerp lo hi t = lo +. (t *. (hi -. lo)) in
  v
    (lerp b.lo.x b.hi.x ((a.x +. 1.) /. 2.))
    (lerp b.lo.y b.hi.y ((a.y +. 1.) /. 2.))
    (lerp b.lo.z b.hi.z ((a.z +. 1.) /. 2.))

let translate_box by b = { lo = vadd b.lo by; hi = vadd b.hi by }
let rotate_box m b = box_of_points (List.map (mat_apply m) (corners b))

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

let difference base rest =
  List.fold_left (fun a b -> mk (Difference (a, b)) a.bounds) base rest

let intersect a b = intersection [ a; b ]
let ( ++ ) a b = union [ a; b ]
let ( -- ) a b = difference a [ b ]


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


let pt_box pts =
  match pts with
  | [] -> invalid_arg "Openvcad: empty point list"
  | (x0, y0) :: rest ->
      List.fold_left
        (fun (lx, ly, hx, hy) (x, y) -> (min lx x, min ly y, max hx x, max hy y))
        (x0, y0, x0, y0) rest

let flat_box (lx, ly, hx, hy) = box (v lx ly 0.) (v hx hy 0.)

let square ?anchor ?orient ~size:(sx, sy) () =
  if sx <= 0. || sy <= 0. then invalid_arg "Openvcad.square: size must be positive";
  let raw = mk (Prim (Square (sx, sy))) (box (v 0. 0. 0.) (v sx sy 0.)) in
  place ?anchor ?orient (centred raw (v (-.sx /. 2.) (-.sy /. 2.) 0.))

let circle ?anchor ?orient ?(segments = 0) ~radius () =
  if radius <= 0. then invalid_arg "Openvcad.circle: radius must be positive";
  if segments < 0 || (segments > 0 && segments < 3) then
    invalid_arg "Openvcad.circle: segments must be 0 or at least 3";
  place ?anchor ?orient
    (mk (Prim (Circle (radius, segments))) (box (v (-.radius) (-.radius) 0.) (v radius radius 0.)))

let polygon ?anchor ?orient points =
  if List.length points < 3 then invalid_arg "Openvcad.polygon: needs at least 3 points";
  place ?anchor ?orient (mk (Prim (Polygon points)) (flat_box (pt_box points)))

let text_glyph codepoint =
  let first = Text_metrics.first_codepoint in
  let last = Text_metrics.last_codepoint in
  if codepoint < first || codepoint > last then
    invalid_arg
      (Printf.sprintf
         "Openvcad.text: U+%04X has no metrics, and the table covers U+%04X to U+%04X"
         codepoint first last)
  else Text_metrics.glyphs.(codepoint - first)

let text_codepoints s =
  let n = String.length s in
  let rec loop i acc =
    if i >= n then List.rev acc
    else
      let decoded = String.get_utf_8_uchar s i in
      if not (Uchar.utf_decode_is_valid decoded) then
        invalid_arg "Openvcad.text: the text is not valid UTF-8"
      else
        let uchar = Uchar.utf_decode_uchar decoded in
        loop (i + Uchar.utf_decode_length decoded) (Uchar.to_int uchar :: acc)
  in
  loop 0 []

let text_ink_box ~text ~size =
  let scale = size /. float_of_int Text_metrics.resolution in
  let mm units = float_of_int units /. float_of_int Text_metrics.quantisation *. scale in
  let lines = String.split_on_char '\n' text in
  let count = List.length lines in
  let line_advance = mm Text_metrics.line_spacing in
  let line_boxes index line =
    let baseline = float_of_int (count - 1 - index) *. line_advance in
    let rec walk pen codepoints boxes =
      match codepoints with
      | [] -> boxes
      | codepoint :: rest ->
          let advance, x_min, y_min, x_max, y_max = text_glyph codepoint in
          let boxes =
            if x_max <= x_min || y_max <= y_min then boxes
            else (v (pen +. mm x_min) (baseline +. mm y_min) 0., v (pen +. mm x_max) (baseline +. mm y_max) 0.) :: boxes
          in
          walk (pen +. mm advance) rest boxes
    in
    walk 0. (text_codepoints line) []
  in
  match List.concat (List.mapi line_boxes lines) with
  | [] -> invalid_arg "Openvcad.text: the text has no ink to measure"
  | (lo, hi) :: rest ->
      List.fold_left
        (fun (lo, hi) (lo', hi') ->
          (v (min lo.x lo'.x) (min lo.y lo'.y) 0., v (max hi.x hi'.x) (max hi.y hi'.y) 0.))
        (lo, hi) rest

let text ?(font = Text_metrics.font) ?anchor ?orient ~text:label ~size () =
  if size <= 0. then invalid_arg "Openvcad.text: size must be positive";
  if label = "" then invalid_arg "Openvcad.text: text must not be empty";
  if font <> Text_metrics.font then
    invalid_arg
      (Printf.sprintf "Openvcad.text: unknown font %S; this Engine has %S" font Text_metrics.font);
  let lo, hi = text_ink_box ~text:label ~size in
  let raw = mk (Text2D { text = label; font; size }) (flat_box (lo.x, lo.y, hi.x, hi.y)) in
  place ?anchor ?orient (centred raw (v (-.((lo.x +. hi.x) /. 2.)) (-.((lo.y +. hi.y) /. 2.)) 0.))


let planar_extent b =
  let pts = List.map (fun c -> (c.x, c.y)) (corners b) in
  pts

let linear_extrude ?anchor ?orient ?(center = false) ?(twist = 0.) ?(scale = (1., 1.))
    ?(slices = 0) ~height child =
  if height <= 0. then invalid_arg "Openvcad.linear_extrude: height must be positive";
  if slices < 0 then invalid_arg "Openvcad.linear_extrude: slices must not be negative";
  let sx, sy = scale in
  let base = planar_extent child.bounds in
  let all = base @ List.map (fun (x, y) -> (x *. sx, y *. sy)) base in
  let lx, ly, hx, hy = pt_box all in
  let lx, ly, hx, hy =
    if twist = 0. then (lx, ly, hx, hy)
    else
      let r = List.fold_left (fun m (x, y) -> max m (sqrt ((x *. x) +. (y *. y)))) 0. all in
      (-.r, -.r, r, r)
  in
  let z0, z1 = if center then (-.height /. 2., height /. 2.) else (0., height) in
  place ?anchor ?orient
    (mk
       (Linear_extrude { child; height; center; twist; scale; slices })
       (box (v lx ly z0) (v hx hy z1)))

let text3d ?font ?anchor ?orient ?(center = false) ~text:label ~size ~height () =
  let profile = text ?font ~text:label ~size () in
  place ?anchor ?orient (linear_extrude ~center ~height profile)

let rotate_extrude ?anchor ?orient ?(angle = 360.) ?(segments = 0) child =
  if angle <= 0. || angle > 360. then
    invalid_arg "Openvcad.rotate_extrude: angle must be in (0, 360]";
  let b = child.bounds in
  let r = max (Float.abs b.lo.x) (Float.abs b.hi.x) in
  place ?anchor ?orient
    (mk (Rotate_extrude { child; angle; segments }) (box (v (-.r) (-.r) b.lo.z) (v r r b.hi.z)))

let hull ?anchor ?orient child = place ?anchor ?orient (mk (Hull child) child.bounds)

let offset ?anchor ?orient ?(join = Sharp) ?(segments = 0) ~delta child =
  let g = Float.max delta 0. in
  let b = child.bounds in
  place ?anchor ?orient
    (mk
       (Offset { child; delta; segments; join })
       (box (v (b.lo.x -. g) (b.lo.y -. g) b.lo.z) (v (b.hi.x +. g) (b.hi.y +. g) b.hi.z)))

let projection ?anchor ?orient ?(cut = false) child =
  let b = child.bounds in
  place ?anchor ?orient
    (mk (Projection { child; cut }) (box (v b.lo.x b.lo.y 0.) (v b.hi.x b.hi.y 0.)))

let resize ?anchor ?orient ?(auto = (false, false, false)) ~size child =
  let b = child.bounds in
  let ax, ay, az = auto in
  let autos = [| ax; ay; az |] in
  let targets = [| size.x; size.y; size.z |] in
  let lo = [| b.lo.x; b.lo.y; b.lo.z |] and hi = [| b.hi.x; b.hi.y; b.hi.z |] in
  let factors = Array.make 3 1. in
  let product = ref 1. and count = ref 0 in
  for i = 0 to 2 do
    if not autos.(i) then (
      let extent = hi.(i) -. lo.(i) in
      factors.(i) <- (if extent <= 1e-12 then 1. else targets.(i) /. extent);
      product := !product *. factors.(i);
      incr count)
  done;
  if !count = 0 then invalid_arg "Openvcad.resize: needs at least one non-auto axis";
  let shared = !product ** (1. /. float_of_int !count) in
  for i = 0 to 2 do
    if autos.(i) then factors.(i) <- shared
  done;
  let nlo = Array.make 3 0. and nhi = Array.make 3 0. in
  for i = 0 to 2 do
    let c = (lo.(i) +. hi.(i)) /. 2. and half = (hi.(i) -. lo.(i)) /. 2. *. factors.(i) in
    nlo.(i) <- c -. half;
    nhi.(i) <- c +. half
  done;
  place ?anchor ?orient
    (mk
       (Resize { child; size; auto })
       (box (v nlo.(0) nlo.(1) nlo.(2)) (v nhi.(0) nhi.(1) nhi.(2))))

let multmatrix ?anchor ?orient matrix child =
  if List.length matrix <> 12 then
    invalid_arg "Openvcad.multmatrix: needs 12 numbers (a row-major 3x4 matrix)";
  let m = Array.of_list matrix in
  let apply p =
    let row r = (m.(r * 4) *. p.x) +. (m.((r * 4) + 1) *. p.y) +. (m.((r * 4) + 2) *. p.z) +. m.((r * 4) + 3) in
    v (row 0) (row 1) (row 2)
  in
  place ?anchor ?orient
    (mk (Affine (matrix, child)) (box_of_points (List.map apply (corners child.bounds))))

let polyhedron ?anchor ?orient ~points ~faces () =
  let n = List.length points in
  if n < 4 then invalid_arg "Openvcad.polyhedron: needs at least 4 points";
  if faces = [] then invalid_arg "Openvcad.polyhedron: needs at least one face";
  List.iter
    (fun f ->
      if List.length f < 3 then invalid_arg "Openvcad.polyhedron: a face needs 3 or more points";
      List.iter
        (fun i -> if i < 0 || i >= n then invalid_arg "Openvcad.polyhedron: face index out of range")
        f)
    faces;
  place ?anchor ?orient (mk (Polyhedron (points, faces)) (box_of_points points))

let import_step ?anchor ?orient path =
  if String.trim path = "" then invalid_arg "Openvcad.import_step: path must not be empty";
  place ?anchor ?orient (mk (Step_import path) (box (v 0. 0. 0.) (v 0. 0. 0.)))

let sweep ?anchor ?orient ?(closed = false) ?(caps = Flat_caps) ~profile ~spine () =
  (match profile with
  | Profile_points pts ->
      if List.length pts < 3 then invalid_arg "Openvcad.sweep: profile needs at least 3 points"
  | Profile_shape _ -> ());
  (match spine with
  | Spine_points pts | Spine_polyline pts | Spine_bspline pts ->
      if List.length pts < 2 then invalid_arg "Openvcad.sweep: spine needs at least 2 points"
  | Spine_circle { radius; _ } ->
      if radius <= 0. then invalid_arg "Openvcad.sweep: circle radius must be positive"
  | Spine_arc _ -> ());
  let reach =
    match profile with
    | Profile_points pts ->
        List.fold_left (fun m (x, y) -> max m (sqrt ((x *. x) +. (y *. y)))) 0. pts
    | Profile_shape s ->
        let xs = [ s.bounds.lo.x; s.bounds.hi.x ] and ys = [ s.bounds.lo.y; s.bounds.hi.y ] in
        List.fold_left
          (fun m x ->
            List.fold_left (fun m y -> max m (sqrt ((x *. x) +. (y *. y)))) m ys)
          0. xs
  in
  let reach = match caps with Rounded_caps r -> max reach r | _ -> reach in
  let sb =
    match spine with
    | Spine_points pts | Spine_polyline pts | Spine_bspline pts -> box_of_points pts
    | Spine_arc { start; mid; end_ } -> box_of_points [ start; mid; end_ ]
    | Spine_circle { center; radius; _ } ->
        let rv = v radius radius radius in
        box (vsub center rv) (vadd center rv)
  in
  let g = v reach reach reach in
  place ?anchor ?orient
    (mk (Sweep { profile; spine; closed; caps }) (box (vsub sb.lo g) (vadd sb.hi g)))

let loft ?anchor ?orient ?(join = Sharp) ?(caps = true) ?(smooth = false) ?bottom ?top ~profile
    ~layers () =
  (match profile with
  | Profile_points pts ->
      if List.length pts < 3 then invalid_arg "Openvcad.loft: profile needs at least 3 points"
  | Profile_shape _ -> ());
  if List.length layers < 2 then invalid_arg "Openvcad.loft: needs at least 2 layers";
  let lx, ly, hx, hy =
    match profile with
    | Profile_points pts -> pt_box pts
    | Profile_shape s -> (s.bounds.lo.x, s.bounds.lo.y, s.bounds.hi.x, s.bounds.hi.y)
  in
  let g = List.fold_left (fun m (d, _) -> max m d) 0. layers in
  let zs = List.map snd layers in
  let z0 = List.fold_left min infinity zs and z1 = List.fold_left max neg_infinity zs in
  place ?anchor ?orient
    (mk
       (Loft { profile; layers; join; caps; smooth; bottom; top })
       (box (v (lx -. g) (ly -. g) z0) (v (hx +. g) (hy +. g) z1)))


let perpendicular = function 0 -> (1, 2) | 1 -> (0, 2) | _ -> (0, 1)

let no_edges : edges = Array.make 12 false
let all_edges : edges = Array.make 12 true

let edges_union sets =
  Array.init 12 (fun i -> List.exists (fun (s : edges) -> s.(i)) sets)

let edges_of_list pairs =
  let e = Array.make 12 false in
  List.iter
    (fun (axis, index) ->
      if axis < 0 || axis > 2 || index < 0 || index > 3 then
        invalid_arg "Openvcad.edges_of_list: axis is 0-2 and index is 0-3";
      e.((axis * 4) + index) <- true)
    pairs;
  e

let edges_along axis =
  let a = if Float.abs axis.x >= Float.abs axis.y && Float.abs axis.x >= Float.abs axis.z then 0
    else if Float.abs axis.y >= Float.abs axis.z then 1 else 2 in
  Array.init 12 (fun i -> i / 4 = a)

let edges_at direction =
  let sign f = if f > 0. then 1 else if f < 0. then -1 else 0 in
  let d = [| sign direction.x; sign direction.y; sign direction.z |] in
  let nonzero = Array.fold_left (fun n c -> if c <> 0 then n + 1 else n) 0 d in
  let e = Array.make 12 false in
  for axis = 0 to 2 do
    let first, second = perpendicular axis in
    List.iter
      (fun (a, b) ->
        let cand = [| 0; 0; 0 |] in
        cand.(first) <- a;
        cand.(second) <- b;
        let matches = ref 0 in
        for i = 0 to 2 do
          if d.(i) <> 0 && d.(i) = cand.(i) then incr matches
        done;
        let selected =
          match nonzero with 1 -> !matches = 1 | 2 -> d = cand | 3 -> !matches = 2 | _ -> false
        in
        if selected then
          e.((axis * 4) + (if a > 0 then 1 else 0) + if b > 0 then 2 else 0) <- true)
      [ (-1, -1); (-1, 1); (1, -1); (1, 1) ]
  done;
  e

let fillet ~size set = { kind = "Fillet"; size; set }
let chamfer ~size set = { kind = "Chamfer"; size; set }

let edge_blend ?anchor ?orient ?(trimcorners = true) ~treatments child =
  if treatments = [] then invalid_arg "Openvcad.edge_blend: needs at least one treatment";
  List.iter
    (fun t ->
      if not (t.size > 0.) then invalid_arg "Openvcad.edge_blend: sizes must be positive")
    treatments;
  place ?anchor ?orient (mk (Edge_blend { child; treatments; trimcorners }) child.bounds)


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


let num f =
  let f = if f = 0. then 0. else f in
  Printf.sprintf "%.17g" f

let json_string s =
  let b = Buffer.create (String.length s + 2) in
  Buffer.add_char b '"';
  String.iter
    (fun c ->
      match c with
      | '"' -> Buffer.add_string b "\\\""
      | '\\' -> Buffer.add_string b "\\\\"
      | '\n' -> Buffer.add_string b "\\n"
      | '\r' -> Buffer.add_string b "\\r"
      | '\t' -> Buffer.add_string b "\\t"
      | c when Char.code c < 0x20 -> Buffer.add_string b (Printf.sprintf "\\u%04x" (Char.code c))
      | c -> Buffer.add_char b c)
    s;
  Buffer.add_char b '"';
  Buffer.contents b

let pts2 pts =
  "[" ^ String.concat "," (List.map (fun (x, y) -> Printf.sprintf "[%s,%s]" (num x) (num y)) pts) ^ "]"

let pts3 pts =
  "["
  ^ String.concat ","
      (List.map (fun p -> Printf.sprintf "[%s,%s,%s]" (num p.x) (num p.y) (num p.z)) pts)
  ^ "]"

let join_name = function Round -> "Round" | Sharp -> "Sharp" | Chamfer -> "Chamfer"

let caps_json = function
  | No_caps -> {|"None"|}
  | Flat_caps -> {|"Flat"|}
  | Rounded_caps r -> Printf.sprintf {|{"Rounded":%s}|} (num r)

let treatment_json t =
  let rows =
    String.concat ","
      (List.init 3 (fun axis ->
           "["
           ^ String.concat "," (List.init 4 (fun i -> string_of_bool t.set.((axis * 4) + i)))
           ^ "]"))
  in
  Printf.sprintf {|{"edges":[%s],"kind":"%s","size":%s}|} rows t.kind (num t.size)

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
      | Text2D { text; font; size } ->
          Printf.sprintf
            {|{"type":"Text2D","origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,1,0],"text":%s,"font":%s,"height":%s,"alignment":"left"}|}
            (json_string text) (json_string font) (num size)
      | Prim (Square (sx, sy)) ->
          Printf.sprintf {|{"type":"Square","size":[%s,%s],"center":false}|} (num sx) (num sy)
      | Prim (Circle (r, segments)) ->
          Printf.sprintf {|{"type":"Circle","radius":%s,"segments":%d}|} (num r) segments
      | Prim (Polygon points) ->
          Printf.sprintf {|{"type":"Polygon","points":%s}|} (pts2 points)
      | Linear_extrude { child; height; center; twist; scale = sx, sy; slices } ->
          let ic = go child in
          Printf.sprintf
            {|{"type":"LinearExtrude","child":%d,"height":%s,"center":%b,"twist":%s,"scale":[%s,%s],"slices":%d}|}
            ic (num height) center (num twist) (num sx) (num sy) slices
      | Rotate_extrude { child; angle; segments } ->
          let ic = go child in
          Printf.sprintf {|{"type":"RotateExtrude","child":%d,"angle":%s,"segments":%d}|} ic
            (num angle) segments
      | Hull child ->
          let ic = go child in
          Printf.sprintf {|{"type":"Hull","child":%d}|} ic
      | Offset { child; delta; segments; join } ->
          let ic = go child in
          Printf.sprintf {|{"type":"Offset","child":%d,"delta":%s,"segments":%d,"join":"%s"}|} ic
            (num delta) segments (join_name join)
      | Projection { child; cut } ->
          let ic = go child in
          Printf.sprintf {|{"type":"Projection","child":%d,"cut":%b}|} ic cut
      | Resize { child; size; auto = ax, ay, az } ->
          let ic = go child in
          Printf.sprintf {|{"type":"Resize","child":%d,"size":[%s,%s,%s],"auto":[%b,%b,%b]}|} ic
            (num size.x) (num size.y) (num size.z) ax ay az
      | Affine (matrix, child) ->
          let ic = go child in
          Printf.sprintf {|{"type":"Affine","child":%d,"matrix":[%s]}|} ic
            (String.concat "," (List.map num matrix))
      | Edge_blend { child; treatments; trimcorners } ->
          let ic = go child in
          Printf.sprintf {|{"type":"EdgeBlend","child":%d,"treatments":[%s],"trimcorners":%b}|} ic
            (String.concat "," (List.map treatment_json treatments))
            trimcorners
      | Polyhedron (points, faces) ->
          Printf.sprintf {|{"type":"Polyhedron","points":%s,"faces":[%s]}|} (pts3 points)
            (String.concat ","
               (List.map
                  (fun f -> "[" ^ String.concat "," (List.map string_of_int f) ^ "]")
                  faces))
      | Step_import path ->
          Printf.sprintf {|{"type":"StepImport","path":%s}|} (json_string path)
      | Sweep { profile; spine; closed; caps } ->
          let vec3 p = Printf.sprintf "[%s,%s,%s]" (num p.x) (num p.y) (num p.z) in
          let prof_json =
            match profile with
            | Profile_points pts -> pts2 pts
            | Profile_shape s -> string_of_int (go s)
          in
          let spine_json =
            match spine with
            | Spine_points pts -> pts3 pts
            | Spine_polyline pts ->
                Printf.sprintf {|{"kind":"polyline","points":%s}|} (pts3 pts)
            | Spine_bspline pts ->
                Printf.sprintf {|{"kind":"b_spline","points":%s}|} (pts3 pts)
            | Spine_arc { start; mid; end_ } ->
                Printf.sprintf {|{"kind":"arc","start":%s,"mid":%s,"end":%s}|}
                  (vec3 start) (vec3 mid) (vec3 end_)
            | Spine_circle { center; normal; radius } ->
                Printf.sprintf {|{"kind":"circle","center":%s,"normal":%s,"radius":%s}|}
                  (vec3 center) (vec3 normal) (num radius)
          in
          Printf.sprintf {|{"type":"Sweep","profile":%s,"spine":%s,"closed":%b,"caps":%s}|}
            prof_json spine_json closed (caps_json caps)
      | Loft { profile; layers; join; caps; smooth; bottom; top } ->
          let prof_json =
            match profile with
            | Profile_points pts -> pts2 pts
            | Profile_shape s -> string_of_int (go s)
          in
          let rim_json key = function
            | None -> ""
            | Some (Loft_fillet r) ->
                Printf.sprintf {|,"%s":{"kind":"fillet","radius":%s}|} key (num r)
            | Some (Loft_chamfer { width; height }) ->
                Printf.sprintf {|,"%s":{"kind":"chamfer","width":%s,"height":%s}|}
                  key (num width) (num height)
          in
          Printf.sprintf
            {|{"type":"Loft","profile":%s,"layers":[%s],"join":"%s","caps":%b,"smooth":%b%s%s}|}
            prof_json
            (String.concat ","
               (List.map
                  (fun (d, z) -> Printf.sprintf {|{"delta":%s,"z":%s}|} (num d) (num z))
                  layers))
            (join_name join) caps smooth (rim_json "bottom" bottom) (rim_json "top" top)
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


let bounds s = (s.bounds.lo, s.bounds.hi)
