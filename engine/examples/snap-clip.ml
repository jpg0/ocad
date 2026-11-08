let c x y r = circle ~radius:r ~segments:48 () |> translate ~by:(v x y 0.) in
let outer = hull (union [ c 3. 9. 3.; c 31. 6. 6. ]) in
let loop = outer -- offset ~delta:(-1.3) outer in
let slit = polygon [ (25.2, -0.5); (26.1, -0.5); (26.5, 3.4); (25.6, 3.4) ] in
let hook = polygon [ (28.0, 1.6); (28.0, 4.6); (26.3, 4.6); (22.8, 3.8); (26.3, 2.4) ] in
linear_extrude ~height:4. (union [ loop -- slit; hook ])
