#!/bin/sh
# Build the Engine and flatten one Model to a Kernel request on stdout.
#
#   ./run.sh                       # examples/cube-minus-cylinder.ml
#   ./run.sh examples/attached.ml
#   ./run.sh examples/attached.ml | ../target/debug/kernel-host out.stl
set -e
cd "$(dirname "$0")"
dune build
exec ./_build/default/bin/engine.bc _build/default/lib \
  "${1:-examples/cube-minus-cylinder.ml}"
