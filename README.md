<img src="design/logo/raica.png" width="96" alt="Raica logo">

# Raica

A native database client for Linux and macOS that makes it hard to wreck production.

Raica connects to PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB, and SQLite. The next release adds [read-only MongoDB, Redis, and Oracle](docs/guide/connect.md#mongodb-redis-and-oracle). Raica is written in Rust. It is free and [open source](#license), with no paid tier, no account, and no telemetry.

[Website](https://vuongpa.github.io/raica/) · [Download](#download) · [Documentation](docs/guide/README.md) · [Tài liệu tiếng Việt](docs/guide/vi/README.md)

![A DELETE on a production connection. Raica lists the rows it touched in three tables and one waiting session, then rolls back.](docs/images/safe-run.gif)

On a connection you mark as production, a write runs inside a transaction first. Raica shows the rows it touched in each table and the sessions that wait for you. Nothing is committed until you say so.

## Download

| System | Package | Checksum |
|---|---|---|
| Ubuntu, Debian (x86_64) | [raica-linux-x86_64.deb](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.deb) | [sha256](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.deb.sha256) |
| Other Linux (x86_64) | [raica-linux-x86_64.tar.gz](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.tar.gz) | [sha256](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.tar.gz.sha256) |
| macOS (Apple Silicon) | [raica-macos-arm64.dmg](https://github.com/vuongpa/raica/releases/latest/download/raica-macos-arm64.dmg) | [sha256](https://github.com/vuongpa/raica/releases/latest/download/raica-macos-arm64.dmg.sha256) |

Or install on Linux with one command, without root:

```sh
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | sh
```

Linux needs glibc 2.35 or newer, which means Ubuntu 22.04 or later. The macOS build is not signed or notarized, so macOS blocks the first launch. [Install](docs/guide/install.md) has the steps. There is no Windows package, and Raica has not been tested on Windows.

The latest release is 0.5.0. Some of what this page describes is only on `main` and comes with the next release. The [changelog](CHANGELOG.md#unreleased) lists it.

## What is different

- **Safe run.** See what a write does before you commit it. No answer in 30 seconds means rollback.
- **Undo.** Take back a committed `UPDATE`, `DELETE`, or data grid save for 7 days, without overwriting what others changed since.
- **Production looks like production.** Each connection has a type. Destructive statements name what they would destroy.
- **Promises you can check.** [What Raica promises](docs/safety.md) names the test behind each one, marks the ones checked by hand, and says what Raica cannot stop.

[![The undo dialog restores four rows, and waits for Commit or Rollback](docs/images/undo-dialog.png)](docs/images/undo.gif)

Select the image to watch an `UPDATE` being committed and undone. The data in these images is made up.

## Features

| Area | What you get |
|---|---|
| Production safety | Safe run, undo from history, confirmation for `DROP`, `TRUNCATE`, and `DELETE` or `UPDATE` without `WHERE`, read-only connections |
| Connecting | TLS with certificate checks, SSH tunnels through your `ssh`, passwords in the system keyring, connection URLs, import from DBeaver or `.pgpass` |
| SQL editor | Completion with joins from foreign keys, `*` expansion, find and replace, `:name` parameters, formatting, server notices and warnings, query plans as a tree, saved scripts, history |
| Data | Edit in the grid, filter, sort, find, follow foreign keys, import CSV, export to CSV or JSON |
| Compare and analyze | Schema compare and data compare that open a script for you to run, slow queries from the server |
| Object tree | Tables, views, functions, sequences, triggers, types, find a table by name, write a rename, truncate or drop statement |
| Sessions and locks | On PostgreSQL, MySQL, and MariaDB, see who blocks whom, cancel a statement, terminate a session |
| AI tools | `raica mcp` lets tools such as Claude and Cursor [read a database](docs/guide/ai-tools.md), off until you turn it on for a connection |
| Interface | English or Vietnamese, light, dark, or system theme, adjustable fonts and sizes, keyboard shortcuts |

## Documentation

- [Install](docs/guide/install.md)
- [Connect to a database](docs/guide/connect.md)
- [Safe run and undo](docs/guide/safe-run.md)
- [Daily work](docs/guide/daily-work.md)
- [Compare and analyze](docs/guide/analyze.md)
- [AI tools](docs/guide/ai-tools.md)
- [Keyboard shortcuts](docs/guide/shortcuts.md)
- [Privacy and safety](docs/guide/privacy.md)
- [Troubleshooting and FAQ](docs/guide/troubleshooting.md)
- [Changelog](CHANGELOG.md) and [security policy](SECURITY.md)

## What has been tested

| System | State |
|---|---|
| Ubuntu | Packages tried in 22.04 and 24.04 containers, and used on 26.04. The automated tests run on Linux |
| macOS, Apple Silicon | Used by the author. No automated tests run there |
| Windows | Not tested. There is no package |
| Fedora, Arch, Debian | Not tested |

Also not tested:

- Wayland. The checks ran under X11.
- Oracle against a real server.
- Valkey.

The main test suite uses PostgreSQL 17, MySQL 8.4, and SQLite. The tests for MariaDB 11.8, CockroachDB 26.4, TiDB 8.5, MongoDB, and Redis run [separately](docs/develop.md#test-compatible-servers).

## Build from source

[Build and develop Raica](docs/develop.md) covers the build, the tests, and the measured startup time and memory use.

`main` does not build from a fresh clone: it depends on a style package that is not published yet. To build from source, check out the latest release, `git checkout v0.5.0`.

## License

Raica is free. All of its code is open source under [Apache 2.0](LICENSE).

Releases up to 0.5.0 label schema compare, data compare, and slow queries as Pro and ship them under Elastic License 2.0. Those features are free, and from the next release they are Apache 2.0 like the rest.

Bundled assets keep their own licenses:

| Asset | License |
|---|---|
| [Lucide icons](https://lucide.dev) | [ISC](crates/raica-ui/assets/LICENSE-LUCIDE) |
| Meslo Wide 105 and Ubuntu Sans derivative fonts | [License files](crates/raica-ui/assets/fonts) |

Every package also carries `crate-licenses.txt`, which lists the Rust crates built into Raica with their license texts.

Raica is not affiliated with DBeaver.
