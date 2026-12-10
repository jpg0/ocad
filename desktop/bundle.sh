#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$here/.."
cd "$here"

configuration="${CONFIGURATION:-release}"
cargo_flags=()
tauri_flags=(--bundles app)
if [ "$configuration" = "release" ]; then
    cargo_flags+=(--release)
else
    tauri_flags+=(--debug)
fi

engine="$root/engine/_build/default"
scad="$root/target/$configuration/scad-import"
mcp="$root/target/$configuration/ocad-mcp"

for binary in "$engine/bin/serve.exe" "$engine/bin/worker.exe"; do
    if [ ! -f "$binary" ]; then
        echo "missing $binary" >&2
        echo "build the Engine (cd engine && dune build) first" >&2
        exit 1
    fi
done

if ! ocamlc_path="$(command -v ocamlc)"; then
    echo "ocamlc not found; the Engine needs its stdlib signatures" >&2
    exit 1
fi
stdlib="$("$ocamlc_path" -where)"

(
    cd "$root"
    CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}" \
        cargo build ${cargo_flags[@]+"${cargo_flags[@]}"} -p scad-import -p ocad-mcp
)

res="$here/src-tauri/resources"
rm -rf "$res"
mkdir -p "$res/Engine/lib/stdlib"

cp "$engine/bin/serve.exe" "$engine/bin/worker.exe" "$res/Engine/"
cp -R "$engine/lib/." "$res/Engine/lib/"
cp "$stdlib"/*.cmi "$res/Engine/lib/stdlib/"
cp "$scad" "$res/scad-import"
cp "$mcp" "$res/ocad-mcp"

CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}" \
    npx tauri build "${tauri_flags[@]}" --config '{"bundle":{"resources":{"resources/":""}}}'

app="$root/target/$configuration/bundle/macos/OCAD.app"

sign() {
    codesign --force --sign - "$1" >/dev/null 2>&1 \
        || echo "note: could not sign $1" >&2
}

for nested in "Engine/serve.exe" "Engine/worker.exe" "scad-import" "ocad-mcp"; do
    sign "$app/Contents/Resources/$nested"
done
sign "$app"

echo "built $app"
