#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
source "$root/scripts/env.sh"
target="${CARGO_TARGET_DIR:-$root/target}"
cargo build --release --manifest-path "$root/Cargo.toml" -p raica-app
if [ "$(uname)" = Darwin ]; then
  bundle="$HOME/Applications/Raica.app"
  "$root/scripts/macos-bundle.sh" "$target/release/raica" "$bundle"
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
sed -e "s#^Exec=.*#Exec=$HOME/.local/bin/raica#" \
  -e "s#^Icon=.*#Icon=$HOME/.local/share/icons/hicolor/1024x1024/apps/raica.png#" \
  "$root/packaging/raica.desktop" > "$HOME/.local/share/applications/raica.desktop"
echo "Installed: run 'raica' or open Raica from the app menu"
