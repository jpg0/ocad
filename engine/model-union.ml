(* A second Model, to show the DSL is real and the DAG is shared.

   A hexagonal-ish plate is overkill for the spike; instead: two cubes, one
   rotated, intersected — exercises Union/Intersection/Rotate and DAG reuse
   (the base cube is referenced once). *)

let a = cube (30., 30., 10.) in
let b = rotate (0., 0., 45.) (cube (30., 30., 10.)) in
a ** b
