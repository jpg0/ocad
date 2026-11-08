let disc x y r = circle ~radius:r ~segments:64 () |> translate ~by:(v x y 0.) in
let rect x0 y0 x1 y1 = polygon [ (x0, y0); (x1, y0); (x1, y1); (x0, y1) ] in
let slab z0 z1 s = linear_extrude ~height:(z1 -. z0) s |> translate ~by:(v 0. 0. z0) in

let bx, by, br, bore = (40.2, 10.7, 3.9, 1.9) in

let window = hull (union [ disc 8.6 7.6 3.2; rect 8.6 4.4 36.3 10.8 ]) in
let nose = polygon [ (7.4, 10.8); (17.6, 10.8); (17.6, 12.0); (14.8, 14.8); (7.4, 14.8) ] in
let foot = rect 36.5 0. 43.4 by ++ disc bx by br in
let outline = union [ disc 7.4 7.4 7.4; nose; rect 7.4 0. 38. 4.4; foot ] -- window in
let rib = intersect outline (offset ~delta:2.2 window) ++ foot in

let gate_path =
  List.init 13 (fun i ->
      let t = float_of_int i /. 12. in
      (13.3 +. (t *. (38.0 -. 13.3)), 9.8 -. (1.6 *. t) +. (1.6 *. t *. (1. -. t))))
in
let gate =
  polygon
    (List.map (fun (x, y) -> (x, y +. 0.8)) gate_path
    @ List.rev_map (fun (x, y) -> (x, y -. 0.8)) gate_path)
in

let slot =
  polygon [ (bx, by -. 0.75); (bx -. 6., by +. 2.3); (bx -. 6., by +. 3.8); (bx, by +. 0.75) ]
in
let cut = slab (-2.) 9. (disc bx by bore ++ slot) in

union
  [
    slab 0. 2. outline;
    slab 0. 5. rib;
    slab 0.8 4.2 gate;
    slab (-1.5) 8. (disc bx by br);
  ]
-- cut
