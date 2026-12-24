<img src="design/logo/raica.png" width="96" alt="Raica logo">

# Raica

A native database client for Linux and macOS that makes it hard to wreck production.

Raica connects to PostgreSQL, MySQL/MariaDB and SQLite. It is written in Rust, it is open source, and it has no account and no telemetry.

![A DELETE on a Prod connection. Raica lists the rows it touched in three tables and one waiting session, then rolls back.](docs/images/safe-run.gif)

On a connection you mark **Prod**, a write runs inside a transaction first. Raica shows the rows it touched in each table and the sessions that are waiting for you. Nothing is committed until you say so.

## Install

On Linux (x86_64, Ubuntu 22.04 or another distribution with glibc 2.35 or newer):

```bash
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | sh
```

The script downloads the latest release, checks its SHA-256 sum and installs into `~/.local`. It does not need root. It lists any system library that is missing. To install a particular version, put `RAICA_VERSION=0.3.0` before `sh`.

On Debian and Ubuntu you can instead download `raica-linux-x86_64.deb` from [releases](https://github.com/vuongpa/raica/releases) and run `sudo apt install ./raica-linux-x86_64.deb`.

On macOS (Apple Silicon), download `raica-macos-arm64.dmg` from [releases](https://github.com/vuongpa/raica/releases) and drag Raica to Applications. The app is not signed or notarized, so macOS blocks the first launch. Open **System Settings > Privacy & Security** and choose **Open Anyway**, or run:

```bash
xattr -dr com.apple.quarantine /Applications/Raica.app
```

To remove a Linux install made by the script:

```bash
rm -r ~/.local/opt/raica ~/.local/bin/raica ~/.local/share/applications/raica.desktop ~/.local/share/icons/hicolor/1024x1024/apps/raica.png
```

Your connections stay in `~/.config/raica`.

## Screenshots

The data in these images is made up.

![Light theme with a Prod connection, a query and its result grid](docs/images/light.png)

![Dark theme with the Safe run dialog and a session waiting on it](docs/images/dark.png)

## Undo

A plain `UPDATE` or `DELETE` can be undone from History for 7 days after you commit it.

![An UPDATE on Prod is committed, then undone from History](docs/images/undo.gif)

## Features

| Area | What you get |
|---|---|
| Databases | PostgreSQL, MySQL/MariaDB, SQLite |
| Production safety | Safe run on Prod connections, undo from History, confirmation for `DROP`, `TRUNCATE` and for `DELETE` or `UPDATE` without `WHERE`, read-only connections |
| Connecting | TLS with certificate checks, SSH tunnels through your system `ssh`, passwords in the system keyring, paste a connection URL, import from DBeaver or `.pgpass`, reconnect after sleep |
| SQL editor | Completion with joins from foreign keys, `*` expansion, find and replace, query plans as a tree, saved scripts, statement history |
| Data | Edit in the grid, filter, sort, find, follow foreign keys, export to CSV, TSV or JSON |
| Object tree | Tables, views, functions, sequences, triggers and types, find a table by name |
| Interface | English or Vietnamese, light, dark or system theme, keyboard shortcuts |

## Startup time and memory

| Measure | Result |
|---|---|
| From launch until the window is drawn | 303 ms median, 280 to 328 ms over 11 runs |
| Resident memory 5 seconds after launch, not connected | 176 MB median |
| Download | 24 MB (`.tar.gz`), 17 MB (`.deb`) |

These numbers are for version 0.3.0, a release build on Ubuntu 26.04 with a Xeon E5-2699 v3. Raica ran in a virtual X server with software rendering, with its files already cached. About 69 MB of the memory belongs to the software renderer's libraries. A computer with a graphics driver will give different numbers, which have not been measured. The download sizes are for packages built on Ubuntu 22.04.

To measure on your machine:

```bash
sudo apt install xvfb python3-xlib
cargo build --release
xvfb-run -a -s "-screen 0 1440x900x24" python3 scripts/measure-startup.py target/release/raica
./scripts/package.sh && ls -l target/dist
```

## Known limits

- Safe run applies only to connections you mark Prod. It is not a permission system. [docs/safety.md](docs/safety.md) lists what it cannot stop.
- Undo covers one plain `UPDATE` or `DELETE` on one table. The dialog says why when a statement has no undo.
- On Ubuntu 22.04 without a graphics driver, for example in a virtual machine without 3D acceleration, the window can stay black. Start it with `VK_ICD_FILENAMES=/nonexistent raica` to draw with software OpenGL. This was seen with Mesa 23.2. Ubuntu 24.04 draws normally.
- If the network disappears while a statement runs, Raica reports a lost PostgreSQL connection after about 40 seconds. For MySQL on Linux the estimate is about 11 minutes, worked out from the kernel's keepalive settings and not measured.
- Client certificates are not supported.
- Packages are built for x86_64 Linux and Apple Silicon Macs only. There is no Windows version.

## Not verified yet

- **macOS.** The code has only been type-checked for Apple Silicon from Linux. It has never been built, linked or run on a Mac, including the Keychain code and the `.dmg`.
- **Other Linux distributions.** The packages were tried in Ubuntu 22.04 and 24.04 containers. Fedora, Arch and Debian have not been tried.
- **Wayland.** The checks for this release ran under X11.
- **MariaDB.** The automated tests run against PostgreSQL 17, MySQL 8.4 and SQLite.

## Build from source

You need Rust stable 1.100 or newer.

```bash
git clone https://github.com/vuongpa/raica.git
cd raica
./scripts/linux-deps.sh
./scripts/install.sh
```

`linux-deps.sh` installs the development packages with `apt`. On macOS, skip it and install the Command Line Tools with `xcode-select --install`. Without root on Linux, `scripts/env.sh` uses headers unpacked under `~/.local/sysroot-gpui` and `zig` as the C compiler.

## Develop

```bash
. scripts/env.sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The driver integration tests need PostgreSQL on `127.0.0.1:55433` (user `postgres`) and MySQL on `127.0.0.1:53306` (user `root`), both with password and database `raica`:

```bash
docker run -d --rm --name raica-pg -e POSTGRES_PASSWORD=raica -e POSTGRES_DB=raica -p 127.0.0.1:55433:5432 postgres:17-alpine
docker run -d --rm --name raica-mysql -e MYSQL_ROOT_PASSWORD=raica -e MYSQL_DATABASE=raica -p 127.0.0.1:53306:3306 mysql:8.4
```

The TLS tests need a PostgreSQL and a MySQL server with certificates from a throwaway authority, on `127.0.0.1:55434` and `127.0.0.1:53307`. The script generates the certificates under `target/tls-test` and needs Docker and `openssl`:

```bash
./scripts/tls-servers.sh up
./scripts/tls-servers.sh down
```

The SSH tunnel tests also need those TLS servers, plus an SSH server in a container. The script keeps its throwaway keys under `target/ssh-test`:

```bash
./scripts/ssh-server.sh up
./scripts/ssh-server.sh down
```

The keyring code has its own test, which starts a private D-Bus and `gnome-keyring-daemon` in a temporary directory and never touches your keyring:

```bash
./scripts/keyring-test.sh
```

The widgets live in `crates/raica-ui`. Scope and design are in [docs/spec.md](docs/spec.md), [docs/spec-ui-0.2.md](docs/spec-ui-0.2.md) and [docs/spec-0.3.md](docs/spec-0.3.md).

## TLS

| Mode | What it does |
|---|---|
| `disable` | No encryption |
| `prefer` | Encrypts if the server offers it, otherwise connects in the clear. The server is not verified |
| `require` | Always encrypts. The server is not verified |
| `verify-ca` | Checks the certificate against your CA file, not the host name. A CA file is required |
| `verify-full` | Checks the certificate chain and the host name you typed. Without a CA file, the system certificates are used |

A new connection to a host other than this machine starts at `require`. The status bar shows what the open connection actually got: not encrypted, encrypted but not verified, or verified. Client certificates are not supported.

## Paste a connection URL

Paste a `postgres://`, `postgresql://`, `mysql://`, `mariadb://` or `sqlite:` URL into the Paste URL box, or straight into Host. The TLS level a URL asks for is never lowered, a value Raica cannot honour is refused, and parameters it ignores are listed.

## Import connections

Import reads DBeaver's workspace (connections with their SSH tunnel, SSL and read-only settings) or `~/.pgpass`, and shows the list before anything is saved. Production becomes Prod and Test becomes Staging. A Development server on another machine, and every `.pgpass` line, wait for you to choose. Passwords saved in DBeaver are not read.

## SSH tunnel

The SSH page of a connection sends it through your system `ssh`, so `~/.ssh/config`, ssh-agent and jump hosts work as they do in a terminal. Host and port on the Main page are then the address as the SSH machine sees it.

Raica never asks for an SSH password or passphrase and never accepts an unknown host key. When `ssh` refuses, its message is shown with the command to run once in a terminal. A tunnelled connection is never treated as this computer, and `verify-full` still checks the host you typed.

## Writing to production

A connection marked Prod opens in **Safe run**. Every statement that writes, including edits made in the data grid, runs inside a transaction first. Raica then shows the SQL and the rows it touched in each table, and waits:

- Rollback has the focus. `Esc` rolls back, and after 30 seconds it rolls back by itself.
- Commit applies the changes.
- The server gets its own time limits, so a sleeping laptop or a dropped network does not leave rows locked.

A plain `UPDATE` or `DELETE` can also be undone from History for 7 days after Commit. The dialog shows the rows before and after, or says why there is no undo. Undo writes back only rows nobody has changed since, and is itself a safe run. The old rows are stored unencrypted in `~/.config/raica/undo`, readable only by your account.

A statement that cannot be rolled back (for example MySQL DDL and `TRUNCATE`, or a write to a table without transactions) asks before it runs and says it cannot be undone. `BEGIN` and `COMMIT` are refused in this mode.

Manual commit is still available. On Prod the status bar shows the pending rows and how long they have been held, and a transaction left idle for 5 minutes is rolled back after a warning at 4 minutes.

[docs/safety.md](docs/safety.md) lists every promise with the test that proves it, and what Raica cannot stop. [SECURITY.md](SECURITY.md) covers the network, where passwords live and how to report a vulnerability.

## Passwords

Connections are stored in `~/.config/raica`. Passwords go into the system keyring: a lasting Secret Service collection on Linux, one Keychain item on macOS. A connection can also be set to ask every time, which saves nothing.

- On a computer without a keyring, passwords are kept in `secrets.json`, readable only by your account, and the connection dialog says so.
- A keyring that is only unavailable for the moment (locked, or its service stopped) is not treated as missing: you are asked for the password and nothing is written to a file.

### Upgrading from 0.2

On the first launch the passwords in `secrets.json` are moved into the keyring and the file is renamed to `secrets.json.bak`. The backup is removed by a later launch that can read every password back. Going back to 0.2 means typing the passwords again.

## Shortcuts

| Keys | Action |
|---|---|
| `Ctrl+Shift+N` | New connection |
| `Ctrl+]` | New SQL script |
| `F3` | Open a saved SQL script; each row can be renamed or deleted |
| `F2` | Rename the current script |
| `Ctrl+O` / `Ctrl+Shift+S` | Open a `.sql` file / save the script as a file |
| `Ctrl+Enter` | Run the statement at the cursor or the selection; on the tree, open the recent script |
| `Ctrl+\` | Run into a new result tab |
| `Alt+X` | Run the whole script |
| `Ctrl+Shift+E` | Show the plan of the statement as a tree, without running it |
| `Ctrl+Shift+P` / `Ctrl+T` | Pin the result tab / show or hide results |
| `Ctrl+Space` | Completion; after `JOIN`/`ON` it offers joins from foreign keys, right after `*` the column list |
| `Ctrl`+click / `F4` | Open the table named or aliased in SQL |
| `Ctrl+/` / `Ctrl+Shift+/` | Comment lines / block comment |
| `Ctrl+F` / `Ctrl+H` | Find / find and replace in the SQL editor |
| `Ctrl+F` on a grid | Find in the loaded rows |
| `Shift`+click or `Shift`+arrows | Select cells; the status bar shows count, sum, average, min and max |
| `F4` | Open the selected object or edit the selected connection |
| `Ctrl+Shift+D` | Find a table by name |
| `Tab` | Switch the grid between grid and record view |
| `F7` / `Shift+Enter` | Value panel |
| Click / `Alt`+click a column header | Sort by it / add it to the sort |
| `Alt+Insert` / `Ctrl+Alt+Insert` / `Alt+Delete` | Add / duplicate / delete row |
| `Ctrl+Backspace` / `Esc` | Set NULL / revert the cell |
| `Ctrl+S` / `Ctrl+R` | Save / discard data changes; `Ctrl+S` in a script opened from a file writes the file |
| `Ctrl+C` / `Ctrl+Shift+C` | Copy cell / copy row |
| `Alt+Space` | Follow a foreign key |
| `Alt+Left` / `Alt+Right` | Back / forward after following foreign keys |
| `Ctrl+Alt+Shift+K` / `Ctrl+Alt+Shift+R` | Commit / rollback |
| `Ctrl+H` | Statement history (outside the SQL editor) |
| `Ctrl+W` or `Ctrl+F4` | Close tab |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `F5` | Refresh |
| `Esc` | Cancel the running statement or close a dialog |

On macOS use `Cmd` in place of `Ctrl`.

## License

Raica is licensed under [Apache 2.0](LICENSE). Bundled assets keep their own licenses:

| Asset | License |
|---|---|
| [Lucide icons](https://lucide.dev) | [ISC](crates/raica-ui/assets/LICENSE-LUCIDE) |
| Meslo Wide 105 and Ubuntu Sans derivative fonts | [license files](crates/raica-ui/assets/fonts) |
| Otter artwork from [Noto Emoji](https://github.com/googlefonts/noto-emoji) | [Apache 2.0](design/logo/sources/noto-LICENSE) |

Every package also carries `crate-licenses.txt`, which lists the Rust crates built into Raica with their license texts.

Raica is not affiliated with DBeaver.
