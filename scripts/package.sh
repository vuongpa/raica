#!/usr/bin/env bash
set -euo pipefail
umask 022
root="$(cd "$(dirname "$0")/.." && pwd)"
source "$root/scripts/env.sh"
target="${CARGO_TARGET_DIR:-$root/target}"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml")"
out="$target/dist"
cargo build --release --locked --manifest-path "$root/Cargo.toml" -p raica-app
binary="$target/release/raica"
rm -rf "$out"
mkdir -p "$out"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
chmod 755 "$work"

licenses() {
  local fonts="$root/crates/raica-ui/assets/fonts"
  mkdir -p "$1/fonts"
  install -m 644 "$root/LICENSE" "$1/raica-LICENSE"
  install -m 644 "$root/crates/raica-app/src/pro/LICENSE" "$1/raica-pro-LICENSE"
  install -m 644 "$root/packaging/LICENSING.txt" "$1/LICENSING.txt"
  install -m 644 "$root/crates/raica-ui/assets/LICENSE-LUCIDE" "$1/lucide-LICENSE"
  install -m 644 "$root/design/logo/sources/noto-LICENSE" "$1/noto-emoji-LICENSE"
  python3 -I "$root/scripts/crate-licenses.py" >"$1/crate-licenses.txt"
  chmod 644 "$1/crate-licenses.txt"
  install -m 644 "$fonts/LICENSE" "$fonts/NOTICE" "$fonts/"*.txt "$1/fonts/"
}

checksum() {
  if command -v sha256sum >/dev/null; then
    (cd "$out" && sha256sum "$1" >"$1.sha256")
  else
    (cd "$out" && shasum -a 256 "$1" >"$1.sha256")
  fi
}

dmg() {
  local name
  name="raica-macos-$(uname -m).dmg"
  "$root/scripts/macos-bundle.sh" "$binary" "$work/Raica.app"
  licenses "$work/Raica.app/Contents/Resources/licenses"
  codesign --force --sign - "$work/Raica.app"
  ln -s /Applications "$work/Applications"
  hdiutil create -quiet -volname "Raica $version" -srcfolder "$work" -format UDZO "$out/$name"
  checksum "$name"
}

tarball() {
  local name
  name="raica-linux-$(uname -m)"
  local stage="$work/$name"
  mkdir -p "$stage"
  install -m 755 "$binary" "$stage/raica"
  install -m 644 "$root/packaging/raica.desktop" "$stage/raica.desktop"
  install -m 644 "$root/design/logo/raica.png" "$stage/raica.png"
  licenses "$stage/licenses"
  tar --owner=0 --group=0 -czf "$out/$name.tar.gz" -C "$work" "$name"
  checksum "$name.tar.gz"
}

deb() {
  local name
  name="raica-linux-$(uname -m).deb"
  local stage="$work/deb"
  local glibc
  glibc="$(objdump -T "$binary" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
  install -Dm755 "$binary" "$stage/usr/bin/raica"
  install -Dm644 "$root/packaging/raica.desktop" "$stage/usr/share/applications/raica.desktop"
  install -Dm644 "$root/design/logo/raica.png" "$stage/usr/share/pixmaps/raica.png"
  mkdir -p "$stage/usr/share/doc/raica" "$stage/DEBIAN"
  licenses "$stage/usr/share/doc/raica"
  cat >"$stage/DEBIAN/control" <<CONTROL
Package: raica
Version: $version
Section: database
Priority: optional
Architecture: $(dpkg --print-architecture)
Installed-Size: $(du -ks "$stage/usr" | cut -f1)
Depends: libc6 (>= ${glibc#GLIBC_}), libvulkan1, libwayland-client0, libxcb1, libxcb-xkb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: libegl1, mesa-vulkan-drivers, openssh-client, xdg-utils
Maintainer: vuongpa <50232832+vuongpa@users.noreply.github.com>
Homepage: https://github.com/vuongpa/raica
Description: Database client that makes it hard to wreck production
 Native desktop client for PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB and SQLite.
CONTROL
  dpkg-deb --root-owner-group --build "$stage" "$out/$name" >/dev/null
  checksum "$name"
}

if [ "$(uname)" = Darwin ]; then
  dmg
else
  tarball
  deb
fi
ls -l "$out"
