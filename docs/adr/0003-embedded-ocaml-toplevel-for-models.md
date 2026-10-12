# Models are real OCaml, evaluated by an embedded toplevel

The Modelling DSL is OCaml-embedded rather than an OpenSCAD-compatible language, and the Engine links the OCaml toplevel to evaluate Models as bytecode on each edit, so users need no dune or compiler toolchain. All front-ends target the single Geometry tree type, which keeps a later OpenSCAD import possible without changing the Kernel or Shell. Rejected: compile + dlopen (slow rebuilds, needs a toolchain) and a custom interpreted DSL (not real OCaml).
