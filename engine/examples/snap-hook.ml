let disc x y r = circle ~radius:r ~segments:64 () |> translate ~by:(v x y 0.) in
let rect x0 y0 x1 y1 = polygon [ (x0, y0); (x1, y0); (x1, y1); (x0, y1) ] in
let slab z0 z1 s = linear_extrude ~height:(z1 -. z0) s |> translate ~by:(v 0. 0. z0) in

let bx, by, br, bore = (39.5, 6.6, 4.2, 2.15) in

let window = hull (union [ disc 7.55 7.55 3.05; rect 7.55 4.5 (bx -. br) 10.6 ]) in
let nose = polygon [ (8.25, 10.6); (17.7, 10.6); (17.7, 11.8); (13.0, 16.5); (8.25, 16.5) ] in
let foot = hull (rect 30. 0. 35. 4.5 ++ disc bx by br) in
let outline = union [ disc 8.25 8.25 8.25; nose; rect 8.25 0. 35. 4.5; foot ] -- window in
let rib = intersect outline (offset ~delta:1.8 window) ++ disc bx by br in

let gate = hull (disc 37.0 9.6 0.8 ++ disc 16.5 15.0 0.8) in

let slot = rect (bx -. 6.) (by -. 2.) bx (by +. 2.) in
let cut = slab (-5.) 11. (disc bx by bore ++ slot) in

union
  [
    slab 2.45 4.05 outline;
    slab 0. 6.5 rib;
    slab 0. 6.5 gate;
    slab (-3.35) 9.85 (disc bx by br);
  ]
-- cut
