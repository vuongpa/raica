#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
source "$root/scripts/env.sh"
target="${CARGO_TARGET_DIR:-$root/target}"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")"
cargo build --release --manifest-path "$root/Cargo.toml" -p raica-app
if [ "$(uname)" = Darwin ]; then
  bundle="$HOME/Applications/Raica.app"
  mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
  iconset="$(mktemp -d)/raica.iconset"
  mkdir "$iconset"
  for size in 16 32 128 256 512; do
    sips -z $size $size "$root/design/logo/raica.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) "$root/design/logo/raica.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$iconset" -o "$bundle/Contents/Resources/raica.icns"
  rm -rf "$(dirname "$iconset")"
  install -m 755 "$target/release/raica" "$bundle/Contents/MacOS/raica"
  cat > "$bundle/Contents/Info.plist" <<PLIST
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
  echo "Installed: open $bundle"
  exit 0
fi
dest="$HOME/.local/opt/raica"
mkdir -p "$dest/lib" "$HOME/.local/bin" "$HOME/.local/share/applications"
install -m 755 "$target/release/raica" "$dest/raica"
if [ -n "${RAICA_SYSROOT:-}" ]; then
  for library in libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    cp -L "$RAICA_SYSROOT/usr/lib/x86_64-linux-gnu/$library" "$dest/lib/$library"
  done
fi
install -Dm644 "$root/design/logo/raica.png" "$HOME/.local/share/icons/hicolor/1024x1024/apps/raica.png"
cat > "$HOME/.local/bin/raica" <<WRAPPER
#!/bin/sh
LD_LIBRARY_PATH="$dest/lib\${LD_LIBRARY_PATH:+:\$LD_LIBRARY_PATH}" exec "$dest/raica" "\$@"
WRAPPER
chmod +x "$HOME/.local/bin/raica"
cat > "$HOME/.local/share/applications/raica.desktop" <<ENTRY
[Desktop Entry]
Type=Application
Name=Raica
Comment=Database client for PostgreSQL, MySQL and SQLite
Exec=$HOME/.local/bin/raica
Icon=$HOME/.local/share/icons/hicolor/1024x1024/apps/raica.png
StartupWMClass=raica
Categories=Development;Database;
Terminal=false
ENTRY
echo "Installed: run 'raica' or open Raica from the app menu"
