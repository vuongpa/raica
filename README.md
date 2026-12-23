# Raica

Desktop database client for PostgreSQL, MySQL/MariaDB and SQLite, written in Rust with GPUI. Scope and design: [docs/spec.md](docs/spec.md) and [docs/spec-ui-0.2.md](docs/spec-ui-0.2.md). The widgets live in `crates/raica-ui`.

<img src="design/logo/raica.png" width="128" alt="Raica logo">

## Get the source

```bash
git clone https://github.com/vuongpa/raica.git
cd raica
```

Rust stable 1.100 or newer is required. On macOS also install the Command Line Tools with `xcode-select --install`.

## Install on Linux

```bash
./scripts/install.sh
raica
```

Without root, the build headers live in `~/.local/sysroot-gpui` and `zig` is the C compiler; `scripts/env.sh` sets this up. With the usual development packages installed, plain `cargo run --release` works.

## macOS

```bash
./scripts/install.sh
open ~/Applications/Raica.app
```

Needs rustup and the Xcode Command Line Tools; shaders compile at run time, so full Xcode is not required. Not built or tested on macOS yet.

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

Raica is not affiliated with DBeaver.
