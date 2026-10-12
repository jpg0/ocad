# Engine spike — build and run.
#
# Needs only the OCaml compiler (its compiler-libs ship the toplevel):
#   brew install ocaml
#
#   make run          # Model -> Geometry-tree request on stdout
#   make e2e          # Model -> request -> kernel-host -> STL

DSL ?= dsl.ml
MODEL ?= model.ml
OUT ?= /tmp/openvcad-engine.stl
KERNEL_HOST ?= ../target/debug/kernel-host
LIB := $(shell ocamlc -where)/compiler-libs

engine: engine.ml
	ocamlc -I $(LIB) \
	  $(LIB)/ocamlcommon.cma $(LIB)/ocamlbytecomp.cma $(LIB)/ocamltoplevel.cma \
	  $< -o $@

run: engine
	./engine $(DSL) $(MODEL)

e2e: engine
	./engine $(DSL) $(MODEL) | $(KERNEL_HOST) $(OUT)

clean:
	rm -f engine *.cmi *.cmo
