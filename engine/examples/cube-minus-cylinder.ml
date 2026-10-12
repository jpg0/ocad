(* A Model: a 20-cube with a r5/r40 cylinder bored through it.

   Primitives are centred (ADR-0006), so the cylinder already runs through the
   origin and the cube needs no placement. *)

cube ~size:(v 20. 20. 20.) ()
-- cylinder ~radius:5. ~height:40. ()
