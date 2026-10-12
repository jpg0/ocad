#!/bin/sh
set -e
cd "$(dirname "$0")"
dune build
exec ./_build/default/bin/engine.bc _build/default/lib \
  "${1:-examples/cube-minus-cylinder.ml}"
