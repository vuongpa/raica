# Let AI tools read your database

An AI tool such as Claude or Cursor can list your tables and run reading queries through Raica. The tool starts `raica mcp`, which speaks the Model Context Protocol (MCP) over standard input and output. It opens no window and no network port. AI tools work with PostgreSQL, CockroachDB, MySQL, MariaDB, and SQLite. They do not work with TiDB, MongoDB, Redis, or Oracle.

**What the tool reads is sent to the AI service behind it.** Turn this on only for data you are allowed to send there.

## Turn it on for a connection

1. Right-click the connection and choose **Edit connection**.
2. Tick **Let AI tools read**. It is off for every connection until you tick it.
3. Choose **Finish**. For a Production connection, Raica asks a second time.

Raica turns it off again, or asks again, when the connection may no longer be what you agreed to:

- A duplicate starts with it off.
- Marking a connection Production in the review of Local connections turns it off.
- Changing the server of a Production connection asks again.

A connection with **Ask every time** cannot be used, because `raica mcp` has no window to ask you in.

## Add Raica to your tool

Claude Code:

```sh
claude mcp add raica -- raica mcp
```

Claude Desktop (`claude_desktop_config.json`) and Cursor (`~/.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "raica": { "command": "raica", "args": ["mcp"] }
  }
}
```

If the tool cannot find `raica`, give the full path. On Linux it is what `command -v raica` prints. On macOS it is `/Applications/Raica.app/Contents/MacOS/raica`.

### If the password cannot be read

Some tools start servers with only part of your environment. If a query answers **The system keyring is not available** on Linux, pass the address of your session bus. `echo $DBUS_SESSION_BUS_ADDRESS` prints your value.

```json
{
  "mcpServers": {
    "raica": {
      "command": "raica",
      "args": ["mcp"],
      "env": { "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus" }
    }
  }
}
```

For an SSH tunnel that uses an SSH agent, pass `SSH_AUTH_SOCK` the same way.

## What the tool can do

| Tool | What it returns |
|---|---|
| `list_connections` | The connections you opened: name, id, engine, type, and database. A SQLite database shows its file name only. No host, user, or password |
| `list_tables` | The schemas of a connection, and the tables and views in one of them |
| `describe_table` | The columns, keys, and indexes of one table or view |
| `run_query` | The rows of one reading statement |

A query returns 100 rows, or up to 1,000 when the tool asks. An answer holds at most 128 KiB, and a single value at most 4 KiB. A statement is stopped after 15 seconds. A SQLite query may hold at most 256 MiB of memory and a single value of 16 MiB. If a statement cannot be interrupted, `raica mcp` answers that after 45 seconds and exits, and the tool has to start it again.

## How Raica holds it to reading

A statement has to pass all of these:

1. The text must be one statement that starts with `SELECT`, `WITH`, `VALUES`, `TABLE`, `SHOW`, `EXPLAIN`, `DESCRIBE`, or `DESC`.
2. Raica must classify it as a read. Row locks such as `FOR UPDATE` are refused.
3. Functions that act outside a transaction are refused by name, such as `pg_terminate_backend`, `dblink`, `nextval`, `load_file`, and `get_lock`. On MySQL and MariaDB, any statement containing `/*!`, `/*M!`, `/*T!`, `outfile`, or `dumpfile` is refused, also inside quoted text.
4. It runs on a connection of its own, in a read-only transaction that is always rolled back. A SQLite file is opened read-only.

The checks do not all cover the same things. On MySQL and MariaDB a read-only transaction does not stop a procedure that commits by itself, or `INTO OUTFILE`. Only the first three checks stop those.

Every statement the tool sends through `run_query` goes into History, marked **run by AI**, including the refused ones. If History cannot be written, the tool gets no rows.

## Use a read-only account

These checks are not a permission system, and they are not a guarantee. What protects a database is an account that cannot write. [Create a read-only account](../safety.md#use-a-read-only-account) and use it for the connections you open to AI tools.

Raica cannot stop the following:

- A function or view in your database can act outside the transaction under a name Raica does not know.
- The tool can read everything the account can read, including tables that hold password hashes or tokens.
