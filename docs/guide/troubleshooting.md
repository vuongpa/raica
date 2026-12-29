# Troubleshooting and FAQ

## Raica does not start

Run `raica` in a terminal. It prints why the window could not open.

If it reports no display, start Raica inside a Wayland or X11 desktop session.

If it reports no graphics driver, install one. Raica draws with Vulkan, or OpenGL through EGL.

```sh
sudo apt install mesa-vulkan-drivers libvulkan1
sudo dnf install mesa-vulkan-drivers vulkan-loader
sudo pacman -S vulkan-icd-loader vulkan-intel
```

Use the line for your distribution: Ubuntu or Debian, Fedora, Arch. On Arch with other graphics cards, use `vulkan-radeon` or `nvidia-utils`.

If a library is missing on Ubuntu or Debian, install `libxkbcommon-x11-0` and `libxcb-xkb1`.

## The window stays black

This was seen on Ubuntu 22.04 with no graphics driver, for example in a virtual machine without 3D acceleration. Start Raica with software OpenGL:

```sh
VK_ICD_FILENAMES=/nonexistent raica
```

## The certificate is refused

`verify-full` checks the certificate and the host name you typed. Type the name that is in the certificate, or choose the CA file that signed it. `verify-ca` skips the host name and needs a CA file.

## The SSH tunnel fails

- For an unknown host key, run the command Raica shows, check the key, accept it, and connect again.
- For `Permission denied`, add your key to ssh-agent with `ssh-add`, or set the key file on the SSH page. Raica cannot ask for a passphrase.
- The database host and port on the Main page are as seen from the SSH machine.

## My write was rolled back by itself

A safe run waits 30 seconds. A manual transaction on Production is rolled back after 5 idle minutes.

## Raica refuses my script

In Safe run, `BEGIN`, `COMMIT` and a `ROLLBACK` next to a write are refused, and so is a script that mixes statements that can and cannot be rolled back. Run the parts on their own, or choose **Manual commit**.

## Why is there no Undo

Only a plain `UPDATE` or `DELETE`, or a data grid save, that ran in Safe run can be undone, and only for 7 days. The dialog names the reason when it refuses. See [when there is no undo](safe-run.md#when-there-is-no-undo).

## Why can I not edit these cells

Views, query results, read-only connections, and binary values cannot be edited. Without a primary key you can add rows but not change them. Open the table from the tree to edit data that came from a query.

## The connection dropped

Raica notices a connection that died during sleep or a network drop and opens a new one. If work was not committed, it tells you that it was lost. If the network drops while a statement runs, Raica reports a lost PostgreSQL connection after about 40 seconds. For MySQL on Linux the estimate is about 11 minutes. It comes from the system's keepalive settings and was not measured.

## Raica asks for my password again

The keyring may be locked or its service stopped. Unlock it and connect again. Raica does not write the password to a file in that case.

## Start with empty settings

Point Raica at another folder:

```sh
RAICA_CONFIG_DIR=/tmp/raica-test raica
```

## Which systems are tested

The Linux packages were tried in Ubuntu 22.04 and 24.04 containers and used on Ubuntu 26.04. Raica is also used on macOS with Apple Silicon. Windows has not been tested and has no package. Fedora, Arch, and Debian have not been tried. The checks ran under X11, not Wayland.

The automated tests run on Linux. The main ones use PostgreSQL 17, MySQL 8.4, and SQLite. MariaDB 11.8, CockroachDB 26.4, TiDB 8.5, MongoDB, and Redis have their own tests, run separately. Oracle has not been tested against a real server.

## Report a bug

Choose **Help > Copy diagnostics**, then [open an issue](https://github.com/vuongpa/raica/issues/new/choose) and paste it.
