#!/bin/sh
set -eu

repository="https://github.com/vuongpa/raica"
releases="${RAICA_RELEASES:-$repository/releases}"

fail() {
  echo "raica: $1" >&2
  exit 1
}

main() {
  [ "$(uname -s)" = Linux ] || fail "this installer is for Linux, on macOS download the .dmg from $repository/releases"
  [ "$(uname -m)" = x86_64 ] || fail "there is no package for $(uname -m), build from source: $repository"
  for tool in curl tar sha256sum; do
    command -v "$tool" >/dev/null || fail "$tool is needed"
  done

  name="raica-linux-x86_64"
  if [ -n "${RAICA_VERSION:-}" ]; then
    from="$releases/download/v$RAICA_VERSION"
  else
    from="$releases/latest/download"
  fi

  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  curl -fsSL -o "$work/$name.tar.gz" "$from/$name.tar.gz" || fail "could not download $from/$name.tar.gz"
  curl -fsSL -o "$work/$name.tar.gz.sha256" "$from/$name.tar.gz.sha256" || fail "could not download the checksum"
  (cd "$work" && sha256sum -c --quiet "$name.tar.gz.sha256") || fail "the download does not match its checksum"
  tar -xzf "$work/$name.tar.gz" -C "$work"

  program="$HOME/.local/opt/raica"
  icon="$HOME/.local/share/icons/hicolor/1024x1024/apps/raica.png"
  mkdir -p "$program" "$HOME/.local/bin" "$HOME/.local/share/applications" "$(dirname "$icon")"
  install -m 755 "$work/$name/raica" "$program/raica"
  rm -rf "$program/licenses"
  cp -R "$work/$name/licenses" "$program/licenses"
  install -m 644 "$work/$name/raica.png" "$icon"
  ln -sf "$program/raica" "$HOME/.local/bin/raica"
  sed -e "s#^Exec=.*#Exec=$HOME/.local/bin/raica#" -e "s#^Icon=.*#Icon=$icon#" \
    "$work/$name/raica.desktop" >"$HOME/.local/share/applications/raica.desktop"

  echo "Installed Raica in $program"
  missing="$(ldd "$program/raica" 2>/dev/null | awk '/not found/ { print $1 }')"
  if [ -n "$missing" ]; then
    echo "These libraries are missing:"
    echo "$missing"
    echo "  Ubuntu, Debian:  sudo apt install libxkbcommon-x11-0 libxcb-xkb1"
    echo "  Fedora:          sudo dnf install libxkbcommon-x11 libxcb"
    echo "  Arch:            sudo pacman -S libxkbcommon-x11 libxcb"
  fi
  case ":$PATH:" in
    *":$HOME/.local/bin:"*) echo "Run: raica" ;;
    *) echo "Add $HOME/.local/bin to your PATH, or run: $HOME/.local/bin/raica" ;;
  esac
}

main
