(* DSL tests: golden request JSON, anchor/placement semantics, validation. *)

open Openvcad

let contains hay needle =
  let n = String.length needle and h = String.length hay in
  let rec go i = i + n <= h && (String.sub hay i n = needle || go (i + 1)) in
  n = 0 || go 0

let close a b = Float.abs (a -. b) < 1e-9

let check_lo_hi name s ~lo ~hi =
  let (l, h) = bounds s in
  let bad =
    not (close (vx l) lo.(0) && close (vy l) lo.(1) && close (vz l) lo.(2)
        && close (vx h) hi.(0) && close (vy h) hi.(1) && close (vz h) hi.(2))
  in
  if bad then (
    Printf.printf "FAIL %s: lo=(%g,%g,%g) hi=(%g,%g,%g)\n" name (vx l) (vy l) (vz l) (vx h)
      (vy h) (vz h);
    exit 1)

(* --- properties ------------------------------------------------- *)

let test_centred () =
  let c = cube ~size:(v 2. 4. 6.) () in
  check_lo_hi "cube centred" c ~lo:[| -1.; -2.; -3. |] ~hi:[| 1.; 2.; 3. |];
  let cyl = cylinder ~radius:5. ~height:40. () in
  check_lo_hi "cylinder centred" cyl ~lo:[| -5.; -5.; -20. |] ~hi:[| 5.; 5.; 20. |]

let test_anchor () =
  (* ~anchor:top puts the top face centre (z = +1) at the origin. *)
  let c = cube ~size:(v 2. 2. 2.) ~anchor:top () in
  check_lo_hi "cube anchor:top" c ~lo:[| -1.; -1.; -2. |] ~hi:[| 1.; 1.; 0. |];
  (* dir [top; left] is the top-left edge midpoint: anchoring it at the origin
     moves the cube to +X and -Z. *)
  let e = cube ~size:(v 2. 2. 2.) ~anchor:(dir [ top; left ]) () in
  check_lo_hi "cube anchor top+left" e ~lo:[| 0.; -1.; -2. |] ~hi:[| 2.; 1.; 0. |]

let test_translate_preserved () =
  (* A transform must not be silently recentred by a default anchor. *)
  let s = translate ~by:(v 10. 0. 0.) (cube ~size:(v 2. 2. 2.) ()) in
  check_lo_hi "translate preserved" s ~lo:[| 9.; -1.; -1. |] ~hi:[| 11.; 1.; 1. |]

let test_attach () =
  (* 20-cube, 2-cube attached on its top face: attach is placement, so the
     result is the placed child — its centre at z = 10. *)
  let parent = cube ~size:(v 20. 20. 20.) () in
  let child = cube ~size:(v 2. 2. 2.) () in
  let a = parent |> attach ~at:top child in
  let (lo, hi) = bounds a in
  if not (close (vz lo) 9. && close (vz hi) 11. && close (vx lo) (-1.) && close (vx hi) 1.)
  then (
    Printf.printf "FAIL attach bounds (lo z=%g hi z=%g)\n" (vz lo) (vz hi);
    exit 1)

let test_validation () =
  let raised = try ignore (cube ~size:(v 0. 1. 1.) ()); false with Invalid_argument _ -> true in
  if not raised then (Printf.printf "FAIL validation\n"; exit 1)

(* --- golden ----------------------------------------------------- *)

let test_golden_dedup () =
  (* Two identical cubes must intern to one node; ids are canonical post-order. *)
  let a = cube ~size:(v 1. 1. 1.) () in
  let b = cube ~size:(v 1. 1. 1.) () in
  let got = to_request (union [ a; b ]) in
  let want =
    {|{"tree":{"nodes":{"1":{"type":"Cube","size":[1,1,1]},"2":{"type":"Translate","child":1,"offset":[-0.5,-0.5,-0.5]},"3":{"type":"Union","left":2,"right":2}},"root":3},"tessellation":{"deg":15}}|}
  in
  if got <> want then (
    Printf.printf "FAIL golden\n got: %s\nwant: %s\n" got want;
    exit 1)

let test_golden_bang () =
  (* a -- b is a Difference; primitives stay leaves. *)
  let got = to_request (cube ~size:(v 2. 2. 2.) () -- sphere ~radius:1. ()) in
  if not (contains got {|"type":"Difference"|} && contains got {|"type":"Cube"|}
          && contains got {|"type":"Sphere"|})
  then (
    Printf.printf "FAIL golden bangs: %s\n" got;
    exit 1)

let test_rotate_square () =
  (* A 45° Z-rotation of a 2x2 square widens its XY bounds to 2*sqrt(2). *)
  let s = rotate ~angles:(v 0. 0. 45.) (cube ~size:(v 2. 2. 2.) ()) in
  let (lo, hi) = bounds s in
  let r = sqrt 2. in
  if not (close (vx lo) (-.r) && close (vx hi) r && close (vz lo) (-1.) && close (vz hi) 1.)
  then (Printf.printf "FAIL rotate bounds\n"; exit 1)

let () =
  test_centred ();
  test_anchor ();
  test_translate_preserved ();
  test_attach ();
  test_validation ();
  test_golden_dedup ();
  test_golden_bang ();
  test_rotate_square ();
  print_endline "dsl_test: all passed"
