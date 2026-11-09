let disc x y r = circle ~radius:r ~segments:64 () |> translate ~by:(v x y 0.) in
let rect x0 y0 x1 y1 = polygon [ (x0, y0); (x1, y0); (x1, y1); (x0, y1) ] in
let slab z0 z1 s = linear_extrude ~height:(z1 -. z0) s |> translate ~by:(v 0. 0. z0) in

let bx, by, br, bore = (40.2, 6.5, 3.9, 1.9) in

let window = hull (union [ disc 8.6 7.6 3.2; rect 8.6 4.4 36.3 10.8 ]) in
let nose = polygon [ (7.4, 10.8); (17.6, 10.8); (17.6, 12.0); (14.8, 14.8); (7.4, 14.8) ] in
let foot = hull (rect 30. 0. 36. 4.4 ++ disc bx by br) in
let outline = union [ disc 7.4 7.4 7.4; nose; rect 7.4 0. 36. 4.4; foot ] -- window in
let rib = intersect outline (offset ~delta:2.2 window) ++ disc bx by br in

let gate = hull (disc 38.0 8.2 0.8 ++ disc 17.5 13.53 0.8) in

let slot =
  polygon [ (bx, by -. 0.75); (bx -. 6., by -. 0.75); (bx -. 6., by +. 0.75); (bx, by +. 0.75) ]
in
let cut = slab (-5.) 13. (disc bx by bore ++ slot) in

union
  [
    slab 2.5 5.0 outline;
    slab 0. 7.5 rib;
    slab 2.0 5.5 gate;
    slab (-3.75) 11.25 (disc bx by br);
  ]
-- cut
