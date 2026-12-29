# Build and develop Raica

## Build from source

You need Rust stable 1.100 or newer.

```bash
git clone https://github.com/vuongpa/raica.git
cd raica
./scripts/linux-deps.sh
./scripts/install.sh
```

`linux-deps.sh` installs the development packages with `apt`. On macOS, skip it and install the Command Line Tools with `xcode-select --install`. Without root on Linux, `scripts/env.sh` uses headers unpacked under `~/.local/sysroot-gpui` and `zig` as the C compiler.

### Change the style package

The colors and widgets come from [kiki-style](https://github.com/vuongpa/kiki-style), and `Cargo.lock` pins the commit. To build against a local clone next to the `raica` folder, add these options to a `cargo` command:

```bash
cargo run -p raica-app \
  --config 'patch."https://github.com/vuongpa/kiki-style".kiki-style.path="../kiki-style"' \
  --config 'patch."https://github.com/vuongpa/kiki-style".kiki-ui.path="../kiki-style/ui"'
```

After you push a change to `kiki-style`, run `cargo update -p kiki-style -p kiki-ui` here and commit `Cargo.lock`.

## Run the tests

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

### Test compatible servers

The tests for MariaDB, CockroachDB and TiDB are skipped unless you ask for them. Start the servers you want to test. On a machine with little memory, start one at a time.

```bash
docker run -d --rm --name raica-mariadb -e MARIADB_ROOT_PASSWORD=raica -e MARIADB_DATABASE=raica -p 127.0.0.1:53310:3306 mariadb:11.8
docker run -d --rm --name raica-cockroach -p 127.0.0.1:53311:26257 cockroachdb/cockroach:v26.4.3 start-single-node --insecure --cache=256MiB --max-sql-memory=256MiB
docker run -d --rm --name raica-tidb -p 127.0.0.1:53312:4000 pingcap/tidb:v8.5.8
```

Then run the tests of that server, for example:

```bash
cargo test -p raica-drivers --test compatible -- --include-ignored mariadb_
```

The Oracle test needs Oracle Free, a host Oracle Instant Client (or `ORACLE_HOME`) and service `FREEPDB1`. It runs only when asked:

```bash
docker run -d --rm --name raica-oracle -e ORACLE_PASSWORD=raica -p 127.0.0.1:1521:1521 gvenzl/oracle-free:23.26.4-slim
cargo test -p raica-drivers --test oracle -- --include-ignored oracle_reads_and_refuses_writes
```

The Redis and MongoDB tests need Redis on `127.0.0.1:6379` and MongoDB on `127.0.0.1:27017`. They run only when asked:

```bash
docker run -d --rm --name raica-redis -p 127.0.0.1:6379:6379 redis:8
docker run -d --rm --name raica-mongo -p 127.0.0.1:27017:27017 mongo:8 --wiredTigerCacheSizeGB 0.25
cargo test -p raica-drivers --test redis -- --include-ignored redis_
cargo test -p raica-drivers --test mongo -- --include-ignored mongo_reads_and_refuses_writes
```

Both drivers accept only `sslmode=disable` and `prefer` for now; requiring or verifying TLS is refused.

To also exercise a real prepared transaction, add `-c max_prepared_transactions=10` at the end of the `raica-pg` command.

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

The widgets live in `crates/raica-ui`. Scope and design are in [spec.md](spec.md), [spec-ui-0.2.md](spec-ui-0.2.md), [spec-0.3.md](spec-0.3.md) and [spec-0.4.md](spec-0.4.md).

## Measure startup time and memory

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

## Build the website

The website renders the Markdown files in `docs/` and the pages in `site/pages/` into `site/dist`.

```bash
uv run --with markdown --with fonttools --with brotli python site/build.py
```

The build stops on a broken link, anchor, or image. A push to `main` publishes the site to the `gh-pages` branch.
