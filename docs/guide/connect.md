# Connect to a database

On the first start the window offers three buttons: **New connection**, **Paste URL**, and **Import**. Later, use the new connection and import buttons at the left of the toolbar, or press `Ctrl+Shift+N`. The new connection dialog has its own **Paste URL** box.

## Paste a connection URL

Choose **Paste URL** and paste the URL. Raica fills in the form. You can also paste a URL into the **Host** field.

| Scheme | Database |
|---|---|
| `postgres://`, `postgresql://` | PostgreSQL |
| `mysql://` | MySQL |
| `mariadb://` | MariaDB |
| `cockroachdb://`, `cockroach://` | CockroachDB |
| `tidb://` | TiDB |
| `sqlite:` followed by a file path | SQLite |
| `mongodb://` | MongoDB, next release |
| `redis://`, `valkey://` | Redis, next release |
| `oracle://` | Oracle, next release |

Raica reads the user, password, host, port, database, and the parameters `sslmode`, `ssl`, `sslrootcert`, and `ssl-ca`. It names the parameters it did not apply. It never lowers the TLS level a URL asks for, and it refuses a value it cannot honour, such as `sslmode=allow`.

If the password contains `#`, `?`, or `/`, write it percent-encoded, for example `%23` for `#`. A URL with several hosts is not supported.

## Fill in the form

1. Choose the **Database type**: PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB, or SQLite. The next release adds MongoDB, Redis, and Oracle.
2. For a server, enter **Host**, **Port**, **Database**, **Username**, and **Password**. An empty host means `localhost`, and an empty port means the default port. For SQLite, choose the database file.
3. Enter a **Connection name**, or leave it empty to use the host and database.
4. Choose the **Connection type**. You cannot save a connection without it.
5. Choose **Test connection**, then **Finish**. Raica saves the connection and connects.

## What MariaDB does differently

Choose **MariaDB** to browse, run, use Safe run and undo, edit rows, import CSV, watch sessions, compare schemas and data, and open the connection to AI tools. Explain plans and slow queries come with the next release.

A connection saved as **MySQL** that reaches a MariaDB server keeps working, and the status bar says MariaDB.

- With changes waiting, `BACKUP` and `EXECUTE` are refused, because they can commit them. `SET STATEMENT … FOR` and `ANALYZE` are judged by the statement they run.
- Raica keeps `sql_mode=ORACLE` off and refuses a `SET` that turns it on, because it cannot read statements written in that mode.
- `CREATE OR REPLACE` of a table, database, schema, or sequence asks first, like `DROP`.
- Sequences are listed apart from tables.
- A system-versioned table has no undo.
- A table with a `uuid` or `inet6` column has no undo. `JSON` columns show as text, which is how MariaDB stores them.
- **Sessions** names who waits for a row lock. Who waits for a change of a table is not shown while `performance_schema` is off, and the tab says so.

## What CockroachDB does differently

Choose **CockroachDB** to browse, run, use Safe run, edit rows, import CSV, cancel a statement, and open the connection to AI tools. The default port is 26257, the default user `root`, and the default database `defaultdb`. Undo, sessions, explain plans, schema and data compare, and slow queries are not available for CockroachDB yet.

A connection saved as **PostgreSQL** that reaches CockroachDB is now refused. Edit it and choose **CockroachDB**.

- Raica keeps `autocommit_before_ddl` and `force_savepoint_restart` off, so a schema change or a released savepoint does not commit your pending changes. `SHOW COMMIT TIMESTAMP` and `RELEASE SAVEPOINT cockroach_restart` commit, and Raica then shows nothing left to roll back.
- Safe run offers Rollback for `INSERT`, `UPSERT`, `UPDATE`, `DELETE`, and reads. Every other statement runs only after you confirm it.
- Row counts come from the answer of each statement. A statement with `RETURNING`, or with a write inside a query, is listed as not counted. Cascades and triggers are listed, not counted. Writes made by a function you call are not shown.
- A table without a primary key of its own has only a hidden `rowid`. Its rows cannot be edited. Neither can the rows of a table whose primary key has a `NOT VISIBLE` column.
- A `crdb_internal` function is treated as a write.
- **Stop** ends a `SELECT` because Raica reads the whole result instead of using a cursor. A very large result takes as long as the server needs to send it.

## What TiDB does differently

Choose **TiDB** to browse, run, use Safe run, edit rows, import CSV, and cancel a statement. The default port is 4000 and the default user `root`. Undo, sessions, explain plans, schema and data compare, slow queries, and AI tools are not available for TiDB.

A connection saved as **MySQL** or **MariaDB** that reaches TiDB is now refused. Edit it and choose **TiDB**.

- **TiDB cannot enforce read-only.** On a read-only connection Raica accepts only one statement at a time that it reads as a plain query, with no row lock and no function that acts outside a transaction. `USE` is accepted too. `SET`, also of a user variable, is refused. Use an account without write permission when nothing may be written.
- Safe run offers Rollback for `INSERT`, `UPDATE`, `DELETE`, `REPLACE`, and reads. `BATCH … DELETE`, `UPDATE`, and `INSERT` run as many transactions of their own, so they ask first and cannot be rolled back.
- Raica uses pessimistic transactions.
- Cascades are listed, not counted.
- With changes waiting, statements such as `FLASHBACK` and `EXECUTE` are refused, because they can commit them.
- A plain `SET` cannot change a setting of the whole server. SQL inside `/*T! … */` counts, because TiDB runs it.

## MongoDB, Redis, and Oracle

These three are new in the next release. Version 0.5.0 does not have them.

All three are read-only: you can browse, run reading queries, and export. There is no editing, import, Safe run, undo, session list, explain plan, compare, slow queries, or AI tools.

Raica cannot make these servers refuse a write, so it checks each query as text before it sends it. Use an account that cannot write.

TLS is not supported for them yet, and the connection is not encrypted. A new connection to another machine starts at `require`, which they refuse. On **Driver properties**, set the SSL mode to `prefer` or `disable`. On a network you do not trust, use an SSH tunnel.

### MongoDB

The default port is 27017 and the default database `admin`. **Auth source** and **Replica set** are optional fields of the connection. `mongodb+srv` URLs and URLs with several hosts are not supported.

A query is one JSON object. A find takes `collection`, and optionally `filter`, `projection`, `sort`, `limit`, `skip`, and `maxTimeMS`:

```json
{"collection": "orders", "filter": {"status": "paid"}, "sort": {"total": -1}, "limit": 50}
```

An aggregation takes `collection`, `pipeline`, and optionally `maxTimeMS`:

```json
{"collection": "orders", "pipeline": [{"$match": {"status": "paid"}}, {"$group": {"_id": "$city", "orders": {"$sum": 1}}}]}
```

Raica refuses stages that write, such as `$out` and `$merge`, stages it does not know, and server-side JavaScript such as `$where` and `$function`.

### Redis

The default port is 6379 and the default user `default`. **Database** is a number, and empty means 0. The tree lists the databases that hold keys, and up to 10,000 keys in each.

A query is one command, such as `HGETALL cart:42` or `SCAN 0 MATCH user:*`. Raica sends only commands on its list of reading commands that the server also marks as read-only. `SELECT` is refused. To use another database, choose it in the toolbar. `rediss://` URLs ask for TLS, so they do not connect yet. Raica has not been tested against Valkey.

### Oracle

The default port is 1521 and the default user `system`. Put the service name, for example `FREEPDB1`, in **Database**.

Install Oracle Instant Client first. Raica does not include it. The system has to find its library, or it has to be in `$ORACLE_HOME/lib`.

A query is one `SELECT` or `WITH` statement. PL/SQL, `FOR UPDATE`, database links, and sequences are refused.

Oracle support has not been tested against a real server yet.

## Choose the connection type

The type decides how much Raica protects you. It is your answer, so choose the one that matches the data.

| Type | What changes |
|---|---|
| Local, Development | Writes run at once. Destructive statements ask first |
| Staging | Also asks before it saves edits made in the data grid |
| Production | Writes go through [Safe run](safe-run.md) |

If you mark a server on another machine, or one behind an SSH tunnel, as **Local**, Raica asks you to confirm.

Tick **Read-only** to block every write at session level, whatever the type. TiDB is the exception, described above. MongoDB, Redis, and Oracle are always read-only, and the text check is what holds them to it.

## Import from DBeaver or .pgpass

1. Choose **Import** on the toolbar.
2. Choose **DBeaver** or **.pgpass**. Raica looks in the usual places. **Choose file…** takes another file.
3. Tick the connections you want. Connections you already have are not ticked.
4. Give every ticked connection a type.
5. Choose **Import**.

From DBeaver, Raica reads connections with their SSH tunnel, SSL, and read-only settings. The DBeaver type Production becomes Production and Test becomes Staging. A Development server on this computer becomes Development. You choose the type for every other connection.

Raica reads `~/.pgpass`, or the file named by `PGPASSFILE`. Each line needs a type from you. Tick **Also import the passwords** to save them.

Raica does not read passwords saved in DBeaver. Add them after the import. It also does not import client certificates, proxies, SSH passwords, or jump hosts. It tells you which connections had one.

## Connect through an SSH tunnel

1. Open the **SSH** page of the connection and tick **Connect through an SSH tunnel**.
2. Enter the **SSH host**. Leave the port, user, and key file empty to take them from `~/.ssh/config`.
3. On the **Main** page, enter the database host and port as the SSH machine sees them. For a database on the SSH machine itself, that is `localhost`.
4. Choose **Test tunnel**.

Raica runs your system `ssh`, so `~/.ssh/config`, ssh-agent, and jump hosts work as in a terminal. It never asks for an SSH password or passphrase, and it never accepts an unknown host key. When `ssh` refuses, Raica shows the message and, if it can, a command to run once in a terminal.

## Encrypt the connection with TLS

Open the **Driver properties** page to choose the SSL mode.

| Mode | Encrypted | What Raica checks |
|---|---|---|
| `disable` | No | Nothing |
| `prefer` | If the server offers it | Nothing |
| `require` | Always | Nothing |
| `verify-ca` | Always | The certificate against your CA file, not the host name |
| `verify-full` | Always | The certificate and the host name you typed |

A new connection to another machine starts at `require`. A connection to this computer starts at `prefer`. Use `verify-full` on a network you do not trust. Without a CA file, `verify-full` uses the system certificates. `verify-ca` needs a CA file in PEM format. Client certificates are not supported.

The status bar shows what the open connection got: **Not encrypted**, **Encrypted, not verified**, or **Verified**.

## Passwords

Raica saves passwords in the system keyring: the Secret Service on Linux, and the Keychain on macOS. Tick **Ask every time** to save nothing. The dialog says where the password goes.

## Change or remove a connection

Right-click the connection in the tree. You can edit it, duplicate it, or delete it. Select it and press `F4` to edit.

Deleting a connection also deletes its saved password, its scripts in Raica, and its undo data. `.sql` files you saved yourself stay on disk.
