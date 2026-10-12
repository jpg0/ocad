(* A Model exercising placement (ADR-0008): a base with a post standing on its
   top face and another projecting from its front face — placed by name, not by
   coordinates.

   `~anchor:bottom` gives each post its base as its origin. `attach` reorients
   the child's +Z along the face's outward normal, so a post on TOP stands up
   and a post on FRONT points forward. Both are sunk 1 mm into the base: a post
   meeting the base on an *exactly* coplanar face makes vcad's exact boolean
   fall back to the mesh path (fidelity drops to triangle-soup), so good models
   overlap. See docs/research/dsl-spike.md. *)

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
