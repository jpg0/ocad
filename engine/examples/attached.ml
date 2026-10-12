let base = cube ~size:(v 40. 40. 4.) () in
let post =
  cylinder ~radius:3. ~height:20. ~anchor:bottom ()
  |> translate ~by:(v 0. 0. (-1.))
in

union
  [
    base;
    base |> attach ~at:top post;
    base |> attach ~at:front post;
  ]
