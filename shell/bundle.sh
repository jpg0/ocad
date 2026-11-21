#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$here"

configuration="${CONFIGURATION:-release}"
app="$here/OpenVCAD.app"
root="$here/.."

cargo_flags=()
if [ "$configuration" = "release" ]; then
    cargo_flags+=(--release)
fi

engine="$root/engine/_build/default"
kernel="$root/target/$configuration/kernel-host"
scad="$root/target/$configuration/scad-import"
mcp="$root/target/$configuration/openvcad-mcp"

for binary in "$engine/bin/serve.exe" "$engine/bin/worker.exe"; do
    if [ ! -f "$binary" ]; then
        echo "missing $binary" >&2
        echo "build the Engine (cd engine && dune build) first" >&2
        exit 1
    fi
done

require_occt() {
    local backends
    if ! backends="$("$1" --backends 2>&1)"; then
        echo "$1 --backends failed:" >&2
        echo "$backends" >&2
        exit 1
    fi
    case "$backends" in
        *'"occt"'*) ;;
        *)
            echo "$1 carries no OpenCascade backend: $backends" >&2
            echo "the bundle would fail every 2D op the Shell asks of it (ADR-0018)" >&2
            exit 1
            ;;
    esac
}

if ! ocamlc_path="$(command -v ocamlc)"; then
    echo "ocamlc not found; the Engine needs its stdlib signatures" >&2
    exit 1
fi
stdlib="$("$ocamlc_path" -where)"

swift build -c "$configuration"
bin="$(swift build -c "$configuration" --show-bin-path)"

(
    cd "$root"
    CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}" \
        cargo build ${cargo_flags[@]+"${cargo_flags[@]}"} -p kernel-host --features occt-builtin
    CMAKE_POLICY_VERSION_MINIMUM="${CMAKE_POLICY_VERSION_MINIMUM:-3.5}" \
        cargo build ${cargo_flags[@]+"${cargo_flags[@]}"} -p scad-import -p openvcad-mcp
)
require_occt "$kernel"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" \
    "$app/Contents/Resources/Engine/lib/stdlib" "$app/Contents/Resources/Kernel"
cp "$bin/OpenVCAD" "$app/Contents/MacOS/OpenVCAD"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$here/Resources/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"

cp "$engine/bin/serve.exe" "$engine/bin/worker.exe" "$app/Contents/Resources/Engine/"
cp -R "$engine/lib/." "$app/Contents/Resources/Engine/lib/"
cp "$stdlib"/*.cmi "$app/Contents/Resources/Engine/lib/stdlib/"
cp "$kernel" "$app/Contents/Resources/Kernel/kernel-host"
cp "$scad" "$app/Contents/Resources/scad-import"
cp "$mcp" "$app/Contents/Resources/openvcad-mcp"

sign() {
    codesign --force --sign - "$1" >/dev/null 2>&1 \
        || echo "note: could not sign $1" >&2
}

for nested in "Engine/serve.exe" "Engine/worker.exe" "Kernel/kernel-host" "scad-import" "openvcad-mcp"; do
    sign "$app/Contents/Resources/$nested"
done
sign "$app"
require_occt "$app/Contents/Resources/Kernel/kernel-host"

echo "built $app"
echo "run it with: open '$app'"
