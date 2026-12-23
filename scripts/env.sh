export PATH="$HOME/.cargo/bin:$PATH"
if [ "$(uname)" = Linux ] && [ -d "$HOME/.local/sysroot-gpui/root" ]; then
  export RAICA_SYSROOT="$HOME/.local/sysroot-gpui/root"
  export PKG_CONFIG="$RAICA_SYSROOT/usr/bin/pkgconf"
  export PKG_CONFIG_PATH="$RAICA_SYSROOT/usr/lib/x86_64-linux-gnu/pkgconfig:$RAICA_SYSROOT/usr/share/pkgconfig"
  export PKG_CONFIG_SYSROOT_DIR="$RAICA_SYSROOT"
  export PKG_CONFIG_LIBDIR="$PKG_CONFIG_PATH"
  export LD_LIBRARY_PATH="$RAICA_SYSROOT/usr/lib/x86_64-linux-gnu"
  export LIBRARY_PATH="$RAICA_SYSROOT/usr/lib/x86_64-linux-gnu"
  export RUSTFLAGS="-L native=$RAICA_SYSROOT/usr/lib/x86_64-linux-gnu -L native=/usr/lib/x86_64-linux-gnu"
  export RUST_FONTCONFIG_DLOPEN=on
  export CXX_x86_64_unknown_linux_gnu="$HOME/.local/sysroot-gpui/bin/zig-cxx"
  export CXX="$HOME/.local/sysroot-gpui/bin/zig-cxx"
  export CC_x86_64_unknown_linux_gnu="$HOME/.local/sysroot-gpui/bin/zig-cc"
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$HOME/.local/sysroot-gpui/bin/zig-cc"
fi
