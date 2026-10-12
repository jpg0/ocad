#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$here"

configuration="${CONFIGURATION:-release}"
app="$here/OpenVCAD.app"

swift build -c "$configuration"
bin="$(swift build -c "$configuration" --show-bin-path)"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/OpenVCAD" "$app/Contents/MacOS/OpenVCAD"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$here/Resources/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"

codesign --force --sign - "$app" >/dev/null 2>&1 \
    || echo "note: codesign unavailable; leaving the bundle unsigned" >&2

echo "built $app"
echo "run it with: open '$app'"
