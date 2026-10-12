(* A Model. The Engine evaluates this as an expression with the DSL in scope,
   so no `open` is needed and top-level definitions are written `let ... in`.

   Primitives are centred (ADR-0006), so the cylinder already runs through the
   origin; translate the cube to centre it in XY, keeping z in [0, 20]. *)

translate ~by:(v (-10.) (-10.) 0.) (cube ~size:(v 20. 20. 20.) ())
-- cylinder ~radius:5. ~height:40. ()
