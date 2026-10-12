(* A Model. This is what a user edits.

   A 20-cube, moved to sit xy-centred so the 40-tall cylinder bores cleanly
   through it (ADR-0006 anchoring). *)

translate (-10., -10., 0.) (cube (20., 20., 20.)) -- cylinder (5., 40.)
