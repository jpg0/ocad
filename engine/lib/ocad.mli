type vec

type shape


val v : float -> float -> float -> vec

val top : vec
val bottom : vec
val left : vec
val right : vec
val front : vec
val back : vec

val center : vec

val dir : vec list -> vec

val vadd : vec -> vec -> vec
val vscale : float -> vec -> vec
val dot : vec -> vec -> float
val cross : vec -> vec -> vec
val norm : vec -> float
val vx : vec -> float
val vy : vec -> float
val vz : vec -> float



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



val square : ?anchor:vec -> ?orient:vec -> size:float * float -> unit -> shape

val circle : ?anchor:vec -> ?orient:vec -> ?segments:int -> radius:float -> unit -> shape

val polygon : ?anchor:vec -> ?orient:vec -> (float * float) list -> shape

val text : ?font:string -> ?anchor:vec -> ?orient:vec -> text:string -> size:float -> unit -> shape

val polyhedron :
  ?anchor:vec -> ?orient:vec -> points:vec list -> faces:int list list -> unit -> shape

val import_step : ?anchor:vec -> ?orient:vec -> string -> shape

val union : shape list -> shape
val intersection : shape list -> shape

val difference : shape -> shape list -> shape

val intersect : shape -> shape -> shape
val ( ++ ) : shape -> shape -> shape
val ( -- ) : shape -> shape -> shape



val translate : ?anchor:vec -> ?orient:vec -> by:vec -> shape -> shape
val rotate : ?anchor:vec -> ?orient:vec -> angles:vec -> shape -> shape

val scale : ?anchor:vec -> ?orient:vec -> by:vec -> shape -> shape

val mirror : ?anchor:vec -> ?orient:vec -> origin:vec -> normal:vec -> shape -> shape


val linear_extrude :
  ?anchor:vec ->
  ?orient:vec ->
  ?center:bool ->
  ?twist:float ->
  ?scale:float * float ->
  ?slices:int ->
  height:float ->
  shape ->
  shape

val text3d :
  ?font:string ->
  ?anchor:vec ->
  ?orient:vec ->
  ?center:bool ->
  text:string ->
  size:float ->
  height:float ->
  unit ->
  shape

val rotate_extrude :
  ?anchor:vec -> ?orient:vec -> ?angle:float -> ?segments:int -> shape -> shape

val hull : ?anchor:vec -> ?orient:vec -> shape -> shape

type join = Round | Sharp | Chamfer

val offset :
  ?anchor:vec -> ?orient:vec -> ?join:join -> ?segments:int -> delta:float -> shape -> shape

val projection : ?anchor:vec -> ?orient:vec -> ?cut:bool -> shape -> shape

val resize :
  ?anchor:vec -> ?orient:vec -> ?auto:bool * bool * bool -> size:vec -> shape -> shape

val multmatrix : ?anchor:vec -> ?orient:vec -> float list -> shape -> shape

type caps = No_caps | Flat_caps | Rounded_caps of float

type profile =
  | Profile_points of (float * float) list
  | Profile_shape of shape

type spine =
  | Spine_points of vec list
  | Spine_polyline of vec list
  | Spine_bspline of vec list
  | Spine_arc of { start : vec; mid : vec; end_ : vec }
  | Spine_circle of { center : vec; normal : vec; radius : float }

type loft_rim =
  | Loft_fillet of float
  | Loft_chamfer of { width : float; height : float }

val sweep :
  ?anchor:vec ->
  ?orient:vec ->
  ?closed:bool ->
  ?caps:caps ->
  profile:profile ->
  spine:spine ->
  unit ->
  shape

val loft :
  ?anchor:vec ->
  ?orient:vec ->
  ?join:join ->
  ?caps:bool ->
  ?smooth:bool ->
  ?bottom:loft_rim ->
  ?top:loft_rim ->
  profile:profile ->
  layers:(float * float) list ->
  unit ->
  shape

type edges
type treatment

val all_edges : edges
val no_edges : edges
val edges_at : vec -> edges
val edges_along : vec -> edges
val edges_of_list : (int * int) list -> edges
val edges_union : edges list -> edges
val fillet : size:float -> edges -> treatment
val chamfer : size:float -> edges -> treatment

val edge_blend :
  ?anchor:vec -> ?orient:vec -> ?trimcorners:bool -> treatments:treatment list -> shape -> shape

val attach : ?spin:float -> at:vec -> shape -> shape -> shape


val bounds : shape -> vec * vec

val to_request : ?deg:float -> shape -> string
