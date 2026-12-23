#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
binary="$1"
bundle="$2"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
iconset="$scratch/raica.iconset"
mkdir "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size "$root/design/logo/raica.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) "$root/design/logo/raica.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/raica.icns"
install -m 755 "$binary" "$bundle/Contents/MacOS/raica"
cat >"$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Raica</string>
  <key>CFBundleIdentifier</key><string>io.github.vuongpa.raica</string>
  <key>CFBundleExecutable</key><string>raica</string>
  <key>CFBundleIconFile</key><string>raica</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$bundle"
