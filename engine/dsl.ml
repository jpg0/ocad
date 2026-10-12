(* The Modelling DSL (spike prelude).

   Loaded into the embedded toplevel before a Model is evaluated. It builds a
   flat Geometry-tree DAG in a global table — the same shape as
   docs/geometry-tree.md / ADR-0005 — and serializes it to a Kernel request.

   This is deliberately tiny: it exists to prove the Engine pipeline
   (ADR-0003), not to be the DSL. The settled DSL is OCaml-embedded and will
   lower centred primitives and BOSL2-style anchors (ADR-0006) to the plain
   CsgOp-shaped nodes below. *)

type op =
  | Cube of float * float * float
  | Cylinder of float * float
  | Sphere of float
  | Union of int * int
  | Difference of int * int
  | Intersection of int * int
  | Translate of int * float * float * float
  | Rotate of int * float * float * float
  | Scale of int * float * float * float

let nodes : (int, op) Hashtbl.t = Hashtbl.create 64
let next_id = ref 0

let emit op =
  incr next_id;
  let id = !next_id in
  Hashtbl.replace nodes id op;
  id

(* Primitives keep vcad's anchoring (ADR-0006): cube corner at origin,
   cylinder along +Z from z=0. *)
let cube (x, y, z) = emit (Cube (x, y, z))
let cylinder (r, h) = emit (Cylinder (r, h))
let sphere r = emit (Sphere r)

let union a b = emit (Union (a, b))
let difference a b = emit (Difference (a, b))
let intersection a b = emit (Intersection (a, b))

let translate (x, y, z) a = emit (Translate (a, x, y, z))
let rotate (x, y, z) a = emit (Rotate (a, x, y, z))
let scale (x, y, z) a = emit (Scale (a, x, y, z))

(* Infix sugar: p -- q is "p minus q". *)
let ( -- ) = difference
let ( ++ ) = union
let ( ** ) = intersection

let num (x : float) = Printf.sprintf "%.17g" x

let op_json = function
  | Cube (x, y, z) ->
      Printf.sprintf {|{"type":"Cube","size":[%s,%s,%s]}|} (num x) (num y) (num z)
  | Cylinder (r, h) ->
      Printf.sprintf {|{"type":"Cylinder","radius":%s,"height":%s,"segments":0}|}
        (num r) (num h)
  | Sphere r -> Printf.sprintf {|{"type":"Sphere","radius":%s,"segments":0}|} (num r)
  | Union (a, b) -> Printf.sprintf {|{"type":"Union","left":%d,"right":%d}|} a b
  | Difference (a, b) ->
      Printf.sprintf {|{"type":"Difference","left":%d,"right":%d}|} a b
  | Intersection (a, b) ->
      Printf.sprintf {|{"type":"Intersection","left":%d,"right":%d}|} a b
  | Translate (c, x, y, z) ->
      Printf.sprintf {|{"type":"Translate","child":%d,"offset":[%s,%s,%s]}|} c
        (num x) (num y) (num z)
  | Rotate (c, x, y, z) ->
      Printf.sprintf {|{"type":"Rotate","child":%d,"angles":[%s,%s,%s]}|} c
        (num x) (num y) (num z)
  | Scale (c, x, y, z) ->
      Printf.sprintf {|{"type":"Scale","child":%d,"factor":[%s,%s,%s]}|} c
        (num x) (num y) (num z)

(* Serialize the tree rooted at [root] as a Kernel request (ADR-0005). Node ids
   are sorted so the output is deterministic. *)
let json_of_request root deg =
  let ids = Hashtbl.fold (fun id _ acc -> id :: acc) nodes [] |> List.sort compare in
  let nodes_json =
    String.concat ","
      (List.map
         (fun id ->
           Printf.sprintf "\"%d\":%s" id (op_json (Hashtbl.find nodes id)))
         ids)
  in
  Printf.sprintf {|{"tree":{"nodes":{%s},"root":%d},"tessellation":{"deg":%s}}|}
    nodes_json root (num deg)
