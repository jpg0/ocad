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


let test_centred () =
  let c = cube ~size:(v 2. 4. 6.) () in
  check_lo_hi "cube centred" c ~lo:[| -1.; -2.; -3. |] ~hi:[| 1.; 2.; 3. |];
  let cyl = cylinder ~radius:5. ~height:40. () in
  check_lo_hi "cylinder centred" cyl ~lo:[| -5.; -5.; -20. |] ~hi:[| 5.; 5.; 20. |]

let test_anchor () =
  let c = cube ~size:(v 2. 2. 2.) ~anchor:top () in
  check_lo_hi "cube anchor:top" c ~lo:[| -1.; -1.; -2. |] ~hi:[| 1.; 1.; 0. |];
  let e = cube ~size:(v 2. 2. 2.) ~anchor:(dir [ top; left ]) () in
  check_lo_hi "cube anchor top+left" e ~lo:[| 0.; -1.; -2. |] ~hi:[| 2.; 1.; 0. |]

let test_translate_preserved () =
  let s = translate ~by:(v 10. 0. 0.) (cube ~size:(v 2. 2. 2.) ()) in
  check_lo_hi "translate preserved" s ~lo:[| 9.; -1.; -1. |] ~hi:[| 11.; 1.; 1. |]

let test_attach () =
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


let test_golden_dedup () =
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
  let got = to_request (cube ~size:(v 2. 2. 2.) () -- sphere ~radius:1. ()) in
  if not (contains got {|"type":"Difference"|} && contains got {|"type":"Cube"|}
          && contains got {|"type":"Sphere"|})
  then (
    Printf.printf "FAIL golden bangs: %s\n" got;
    exit 1)

let test_rotate_square () =
  let s = rotate ~angles:(v 0. 0. 45.) (cube ~size:(v 2. 2. 2.) ()) in
  let (lo, hi) = bounds s in
  let r = sqrt 2. in
  if not (close (vx lo) (-.r) && close (vx hi) r && close (vz lo) (-1.) && close (vz hi) 1.)
  then (Printf.printf "FAIL rotate bounds\n"; exit 1)

let must_contain name got needle =
  if not (contains got needle) then (
    Printf.printf "FAIL %s: missing %s in %s\n" name needle got;
    exit 1)

let test_two_d () =
  let sq = square ~size:(4., 2.) () in
  check_lo_hi "square centred" sq ~lo:[| -2.; -1.; 0. |] ~hi:[| 2.; 1.; 0. |];
  let sq = square ~size:(4., 2.) ~anchor:(dir [ left; front ]) () in
  check_lo_hi "square corner" sq ~lo:[| 0.; 0.; 0. |] ~hi:[| 4.; 2.; 0. |];
  let c = circle ~radius:3. ~segments:6 () in
  check_lo_hi "circle" c ~lo:[| -3.; -3.; 0. |] ~hi:[| 3.; 3.; 0. |];
  must_contain "circle json" (to_request c) {|"type":"Circle","radius":3,"segments":6|};
  let p = polygon [ (0., 0.); (4., 0.); (0., 3.) ] in
  check_lo_hi "polygon" p ~lo:[| 0.; 0.; 0. |] ~hi:[| 4.; 3.; 0. |]

let test_extrusions () =
  let e = linear_extrude ~height:5. (square ~size:(2., 2.) ()) in
  check_lo_hi "linear_extrude" e ~lo:[| -1.; -1.; 0. |] ~hi:[| 1.; 1.; 5. |];
  let e = linear_extrude ~center:true ~scale:(2., 2.) ~height:4. (square ~size:(2., 2.) ()) in
  check_lo_hi "linear_extrude scaled" e ~lo:[| -2.; -2.; -2. |] ~hi:[| 2.; 2.; 2. |];
  must_contain "extrude json" (to_request e) {|"type":"LinearExtrude"|};
  let r =
    rotate_extrude (translate ~by:(v 5. 0. 0.) (square ~size:(2., 2.) ()))
  in
  check_lo_hi "rotate_extrude" r ~lo:[| -6.; -6.; 0. |] ~hi:[| 6.; 6.; 0. |]

let test_shape_ops () =
  let s = circle ~radius:2. () in
  check_lo_hi "offset" (offset ~delta:1. s) ~lo:[| -3.; -3.; 0. |] ~hi:[| 3.; 3.; 0. |];
  must_contain "offset json" (to_request (offset ~join:Round ~delta:1. s)) {|"join":"Round"|};
  let b = cube ~size:(v 2. 2. 2.) () in
  check_lo_hi "hull" (hull b) ~lo:[| -1.; -1.; -1. |] ~hi:[| 1.; 1.; 1. |];
  check_lo_hi "projection" (projection b) ~lo:[| -1.; -1.; 0. |] ~hi:[| 1.; 1.; 0. |];
  check_lo_hi "resize"
    (resize ~size:(v 4. 4. 0.) ~auto:(false, false, true) b)
    ~lo:[| -2.; -2.; -2. |] ~hi:[| 2.; 2.; 2. |];
  let shear = [ 1.; 1.; 0.; 0.; 0.; 1.; 0.; 0.; 0.; 0.; 1.; 0. ] in
  check_lo_hi "multmatrix" (multmatrix shear b) ~lo:[| -2.; -1.; -1. |] ~hi:[| 2.; 1.; 1. |];
  must_contain "affine json" (to_request (multmatrix shear b)) {|"matrix":[1,1,0,0,0,1,0,0,0,0,1,0]|}

let test_solids () =
  let tet =
    polyhedron
      ~points:[ v 0. 0. 0.; v 1. 0. 0.; v 0. 1. 0.; v 0. 0. 1. ]
      ~faces:[ [ 0; 2; 1 ]; [ 0; 1; 3 ]; [ 0; 3; 2 ]; [ 1; 2; 3 ] ]
      ()
  in
  check_lo_hi "polyhedron" tet ~lo:[| 0.; 0.; 0. |] ~hi:[| 1.; 1.; 1. |];
  let raised =
    try ignore (polyhedron ~points:[ center; top; left; right ] ~faces:[ [ 0; 1; 9 ] ] ()); false
    with Invalid_argument _ -> true
  in
  if not raised then (Printf.printf "FAIL polyhedron index\n"; exit 1);
  let profile = [ (-1., -1.); (1., -1.); (1., 1.); (-1., 1.) ] in
  let sw =
    sweep ~profile:(Profile_points profile) ~spine:(Spine_points [ v 0. 0. 0.; v 0. 0. 10. ]) ()
  in
  let r = sqrt 2. in
  check_lo_hi "sweep" sw ~lo:[| -.r; -.r; -.r |] ~hi:[| r; r; 10. +. r |];
  must_contain "sweep json"
    (to_request
       (sweep ~caps:(Rounded_caps 0.5) ~profile:(Profile_points profile)
          ~spine:(Spine_points [ center; top ]) ()))
    {|"caps":{"Rounded":0.5}|};
  let sw_shape =
    sweep
      ~profile:(Profile_shape (circle ~radius:2. ()))
      ~spine:(Spine_arc { start = v 10. 0. 0.; mid = v 0. 10. 0.; end_ = v (-10.) 0. 0. })
      ()
  in
  let sw_shape_json = to_request sw_shape in
  must_contain "sweep shape profile" sw_shape_json {|"type":"Circle","radius":2|};
  must_contain "sweep arc spine" sw_shape_json {|"kind":"arc"|};
  let lf = loft ~profile:(Profile_points profile) ~layers:[ (0., 0.); (1., 5.) ] () in
  check_lo_hi "loft" lf ~lo:[| -2.; -2.; 0. |] ~hi:[| 2.; 2.; 5. |];
  let lf_shape =
    loft ~smooth:true ~bottom:(Loft_fillet 0.5)
      ~top:(Loft_chamfer { width = 0.5; height = 1. })
      ~profile:(Profile_shape (circle ~radius:3. ()))
      ~layers:[ (0., 0.); (0., 5.) ] ()
  in
  let lf_shape_json = to_request lf_shape in
  must_contain "loft shape profile" lf_shape_json {|"type":"Circle","radius":3|};
  must_contain "loft smooth" lf_shape_json {|"smooth":true|};
  must_contain "loft bottom fillet" lf_shape_json {|"bottom":{"kind":"fillet","radius":0.5}|};
  must_contain "loft top chamfer" lf_shape_json {|"top":{"kind":"chamfer","width":0.5,"height":1}|}

let test_edge_blend () =
  let b = cube ~size:(v 10. 10. 10.) () in
  let all = edge_blend ~treatments:[ fillet ~size:1. all_edges ] b in
  check_lo_hi "edge_blend" all ~lo:[| -5.; -5.; -5. |] ~hi:[| 5.; 5.; 5. |];
  must_contain "all edges json" (to_request all)
    {|"edges":[[true,true,true,true],[true,true,true,true],[true,true,true,true]],"kind":"Fillet","size":1|};
  let top_edges =
    to_request (edge_blend ~treatments:[ chamfer ~size:2. (edges_at top) ] b)
  in
  must_contain "top edges json" top_edges
    {|"edges":[[false,false,true,true],[false,false,true,true],[false,false,false,false]],"kind":"Chamfer"|};
  let z_edges = to_request (edge_blend ~treatments:[ fillet ~size:1. (edges_along top) ] b) in
  must_contain "z edges json" z_edges
    {|"edges":[[false,false,false,false],[false,false,false,false],[true,true,true,true]]|}

let raises name needle f =
  match (try ignore (f ()); None with Invalid_argument message -> Some message) with
  | None ->
      Printf.printf "FAIL %s: expected Invalid_argument\n" name;
      exit 1
  | Some message ->
      if not (contains message needle) then (
        Printf.printf "FAIL %s: %S does not name %S\n" name message needle;
        exit 1)

let check_span name s ~width ~height =
  let (lo, hi) = bounds s in
  let w = vx hi -. vx lo and h = vy hi -. vy lo in
  if Float.abs (w -. width) > 1e-3 || Float.abs (h -. height) > 1e-3 then (
    Printf.printf "FAIL %s: %.6g x %.6g, wanted %.6g x %.6g\n" name w h width height;
    exit 1)

let check_symmetric name s =
  let (lo, hi) = bounds s in
  if Float.abs (vx lo +. vx hi) > 1e-9 || Float.abs (vy lo +. vy hi) > 1e-9 then (
    Printf.printf "FAIL %s: lo=(%.17g,%.17g) hi=(%.17g,%.17g) is not centred\n" name (vx lo)
      (vy lo) (vx hi) (vy hi);
    exit 1)

let test_text () =
  let a = text ~text:"A" ~size:10. () in
  check_symmetric "text centred" a;
  check_span "text A span" a ~width:6.38001 ~height:7.17002;
  let e = text ~text:"\xc3\xa9" ~size:10. () in
  check_symmetric "text latin 1 centred" e;
  let (_, e_hi) = bounds e in
  let (_, a_hi) = bounds a in
  if not (vy e_hi > vy a_hi) then (
    Printf.printf "FAIL text accent: e hi=%g a hi=%g\n" (vy e_hi) (vy a_hi);
    exit 1);
  let two = text ~text:"A\nA" ~size:10. () in
  check_symmetric "text two lines centred" two;
  check_span "text two lines is 7.17mm of ink plus 13.62mm of leading" two ~width:6.38001
    ~height:20.79002;
  let (spaced_lo, spaced_hi) = bounds (text ~text:"A A" ~size:10. ()) in
  let (a_lo, a_hi) = bounds a in
  let further = vx spaced_hi -. vx spaced_lo -. (vx a_hi -. vx a_lo) in
  if Float.abs (further -. 8.99) > 1e-2 then (
    Printf.printf "FAIL text a second A lands an advance and a space further on: %g\n" further;
    exit 1)

let test_golden_text () =
  let got = to_request (text ~text:"A" ~size:10. ()) in
  let want =
    {|{"tree":{"nodes":{"1":{"type":"Text2D","origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,1,0],"text":"A","font":"Noto Sans","height":10,"alignment":"left"},"2":{"type":"Translate","child":1,"offset":[-3.1900065104166666,-3.5850097656249997,0]}},"root":2},"tessellation":{"deg":15}}|}
  in
  if got <> want then (
    Printf.printf "FAIL golden text\n got: %s\nwant: %s\n" got want;
    exit 1)

let test_golden_text3d () =
  let got = to_request (text3d ~text:"A" ~size:10. ~height:3. ()) in
  let want =
    {|{"tree":{"nodes":{"1":{"type":"Text2D","origin":[0,0,0],"x_dir":[1,0,0],"y_dir":[0,1,0],"text":"A","font":"Noto Sans","height":10,"alignment":"left"},"2":{"type":"Translate","child":1,"offset":[-3.1900065104166666,-3.5850097656249997,0]},"3":{"type":"LinearExtrude","child":2,"height":3,"center":false,"twist":0,"scale":[1,1],"slices":0}},"root":3},"tessellation":{"deg":15}}|}
  in
  if got <> want then (
    Printf.printf "FAIL golden text3d\n got: %s\nwant: %s\n" got want;
    exit 1);
  let solid = text3d ~text:"A" ~size:10. ~height:3. () in
  check_symmetric "text3d centred" solid;
  let (lo, hi) = bounds solid in
  if not (Float.abs (vz lo) < 1e-9 && Float.abs (vz hi -. 3.) < 1e-9) then (
    Printf.printf "FAIL text3d z: %g to %g\n" (vz lo) (vz hi);
    exit 1)

let test_text_validation () =
  raises "text empty" "must not be empty" (fun () -> text ~text:"" ~size:10. ());
  raises "text size" "size must be positive" (fun () -> text ~text:"A" ~size:0. ());
  raises "text font" "Liberation Sans" (fun () ->
      text ~font:"Liberation Sans" ~text:"A" ~size:10. ());
  raises "text font names what it has" "Noto Sans" (fun () ->
      text ~font:"Liberation Sans" ~text:"A" ~size:10. ());
  raises "text codepoint" "U+4E2D" (fun () -> text ~text:"\xe4\xb8\xad" ~size:10. ());
  raises "text codepoint range" "U+00FF" (fun () -> text ~text:"\xe4\xb8\xad" ~size:10. ());
  raises "text ink" "no ink" (fun () -> text ~text:"  " ~size:10. ());
  raises "text control" "U+0009" (fun () -> text ~text:"A\tB" ~size:10. ());
  raises "text3d height" "height" (fun () -> text3d ~text:"A" ~size:10. ~height:0. ())

let test_import_step () =
  let s = import_step "/tmp/part.step" in
  let json = to_request s in
  if not (contains json {|"type":"StepImport"|}) then (
    Printf.printf "FAIL import_step type: %s\n" json;
    exit 1);
  if not (contains json {|"path":"/tmp/part.step"|}) then (
    Printf.printf "FAIL import_step path: %s\n" json;
    exit 1);
  raises "import_step empty" "must not be empty" (fun () -> import_step "   ")

let () =
  test_centred ();
  test_anchor ();
  test_translate_preserved ();
  test_attach ();
  test_validation ();
  test_golden_dedup ();
  test_golden_bang ();
  test_rotate_square ();
  test_two_d ();
  test_extrusions ();
  test_shape_ops ();
  test_solids ();
  test_edge_blend ();
  test_text ();
  test_golden_text ();
  test_golden_text3d ();
  test_text_validation ();
  test_import_step ();
  print_endline "dsl_test: all passed"
