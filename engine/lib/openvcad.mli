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


val attach : ?spin:float -> at:vec -> shape -> shape -> shape


val bounds : shape -> vec * vec

val to_request : ?deg:float -> shape -> string
