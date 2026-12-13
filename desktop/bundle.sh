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

engine_bins=()
for name in serve worker; do
    if [ -f "$engine/bin/${name}.bc.exe" ]; then
        engine_bins+=("$engine/bin/${name}.bc.exe")
    elif [ -f "$engine/bin/${name}.exe" ]; then
        engine_bins+=("$engine/bin/${name}.exe")
    elif [ -f "$engine/bin/${name}.bc" ]; then
        engine_bins+=("$engine/bin/${name}.bc")
    else
        echo "missing $engine/bin/${name}.bc.exe, ${name}.exe, or ${name}.bc" >&2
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

cp "${engine_bins[@]}" "$res/Engine/"
cp -R "$engine/lib/." "$res/Engine/lib/"
cp "$stdlib"/*.cmi "$res/Engine/lib/stdlib/"
cp "$scad" "$res/scad-import"
cp "$mcp" "$res/ocad-mcp"
chmod -R u+w "$res"

CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}" \
    npx tauri build "${tauri_flags[@]}" --config src-tauri/tauri.release.conf.json

app="$root/target/$configuration/bundle/macos/OCAD.app"

sign() {
    codesign --force --sign - "$1" >/dev/null 2>&1 \
        || echo "note: could not sign $1" >&2
}

for nested in "Engine/serve.bc.exe" "Engine/worker.bc.exe" "Engine/serve.exe" "Engine/worker.exe" "Engine/serve.bc" "Engine/worker.bc" "scad-import" "ocad-mcp"; do
    if [ -e "$app/Contents/Resources/$nested" ]; then
        sign "$app/Contents/Resources/$nested"
    fi
done
sign "$app"

echo "built $app"
