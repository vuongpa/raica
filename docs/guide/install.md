# Install Raica

## Linux

You need an x86_64 computer with glibc 2.35 or newer, which means Ubuntu 22.04 or a distribution of the same age or later.

### Install with one command

```sh
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | sh
```

The script downloads the latest release, checks its SHA-256 sum, and installs into `~/.local`. It does not need root. It adds Raica to the application menu and lists any system library that is missing.

To install a particular version, set `RAICA_VERSION`:

```sh
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | RAICA_VERSION=0.5.0 sh
```

### Debian and Ubuntu package

Download [raica-linux-x86_64.deb](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.deb), then install it from the folder that holds it:

```sh
sudo apt install ./raica-linux-x86_64.deb
```

### Archive

Download [raica-linux-x86_64.tar.gz](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.tar.gz), unpack it, and run the program:

```sh
tar -xzf raica-linux-x86_64.tar.gz
./raica-linux-x86_64/raica
```

### What else Linux needs

- A Wayland or X11 session.
- Vulkan, or OpenGL through EGL.
- A Secret Service keyring such as GNOME Keyring or KWallet, to save passwords. Without one, Raica keeps them in a private file and says so.
- The `ssh` command, only for SSH tunnels.

## macOS

You need a Mac with Apple Silicon. Raica is used on macOS, but the automated tests run only on Linux, so please report what breaks.

1. Download [raica-macos-arm64.dmg](https://github.com/vuongpa/raica/releases/latest/download/raica-macos-arm64.dmg).
2. Open it and drag Raica to **Applications**.
3. Open Raica. macOS blocks the first launch, because the app is not signed with an Apple developer certificate and is not notarized.
4. Open **System Settings > Privacy & Security** and choose **Open Anyway**.

You can also remove the download mark in Terminal:

```sh
xattr -dr com.apple.quarantine /Applications/Raica.app
```

## Windows

There is no Windows package, and Raica has not been tested on Windows.

## Check a download

Every package has a `.sha256` file next to it. Download both into the same folder and compare:

```sh
sha256sum -c raica-linux-x86_64.deb.sha256
```

On macOS use `shasum -a 256 -c raica-macos-arm64.dmg.sha256`.

## Update

Raica does not update itself and does not check for updates in the background. **Help > Check for updates on GitHub** opens the releases page. Install the new package over the old one.

If you come from 0.2, your passwords move from `secrets.json` into the system keyring on the first launch. Going back to 0.2 means typing them again.

If you go from 0.5.0 to the next release, read **Before you update** in the [changelog](../../CHANGELOG.md#unreleased): 0.5.0 cannot open the connection file that the next release saves.

## Uninstall

For the `.deb` package:

```sh
sudo apt remove raica
```

For an install made by the script:

```sh
rm -r ~/.local/opt/raica ~/.local/bin/raica ~/.local/share/applications/raica.desktop ~/.local/share/icons/hicolor/1024x1024/apps/raica.png
```

On macOS, move Raica to the Trash.

Your connections, scripts, and history stay in `~/.config/raica`. Passwords stay in the system keyring. To remove them too, delete your connections in Raica before you uninstall.
