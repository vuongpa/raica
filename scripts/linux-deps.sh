#!/usr/bin/env bash
set -euo pipefail
elevate=()
[ "$(id -u)" = 0 ] || elevate=(sudo)
"${elevate[@]}" apt-get update
"${elevate[@]}" apt-get install -y --no-install-recommends \
  build-essential pkg-config \
  libfontconfig-dev libfreetype-dev libwayland-dev libxcb-xkb-dev libxcb1-dev \
  libxkbcommon-dev libxkbcommon-x11-dev
