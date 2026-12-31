# Changelog

## Unreleased

Changed:

- Buttons, text fields, selects, segmented controls, tabs, menus and dialogs are larger and easier to hit, with a clearer tab marker. The grid, the object tree, the editor, the toolbar and the controls around data keep their size, so a window shows as much data as before.
- A neutral look: white, grey and near black, with no tinted backgrounds. Colour is left for what carries meaning, such as production, errors, destructive items and syntax.
- The default accent is black in the light theme and white in the dark theme. It replaces blue, so a saved blue accent becomes this one. Teal, green, violet and graphite stay.
- New icons from Phosphor. The selected button or tab shows its icon filled.
- A new logo: an otter face drawn as one R, white on black.
- A selected segment, tab or settings section is no longer bold, so what sits beside it does not shift.
- Dialogs open near the top of the window and keep one size while you use them: switching a tab, a section or a source, ticking a box or getting a message no longer resizes them.

Also fixed:

- Dialog and history panel headers and footers no longer show square corners outside the rounded frame.
- The statement history filter no longer touches the edges of its panel.
- A line now separates the object tree from the work area, and each split pane from the next.
- The app icon is now the same size as other icons in the Dock and the app menu.

## 0.6.0

Raica is free:

- There is no Pro tier any more. Schema compare, data compare and slow queries lose their Pro label, and there is no paid account to come.
- All code is open source under Apache 2.0. The compare and slow query code, under Elastic License 2.0 until 0.5.0, is now Apache 2.0.

Before you update:

- Once this version saves your connections, 0.5.0 and older cannot open the file. A copy of the old file stays next to it as `connections.json.v6.bak`.

Changed:

- A new look for the interface, with a new logo. On macOS the interface uses the system font.

New:

- **MongoDB:** read-only support. Browse databases and collections, run `find` and `aggregate` queries written as JSON, view documents in a tree with type badges, autocomplete collections, fields and query operators, and export results as JSON, CSV or Markdown. A find or aggregate can carry `maxTimeMS`, and a query that skips past 10,000 documents says so before it runs. Connections take an optional auth source and replica set. Writes, raw commands and `mongodb+srv` URIs are refused by design.
- **Redis:** read-only support: browse servers, databases, keys and values.
- **Oracle:** read-only support: browse schemas and tables and run queries.
- **MariaDB:** explain plans and slow-query digests. Raica never proposes `EXPLAIN ANALYZE`, which would execute the statement.

Also fixed:

- A new connection to another machine for MongoDB, Redis, or Oracle no longer starts with TLS required, which those three refuse. They start unencrypted until TLS is supported for them.

## 0.5.0

MariaDB, CockroachDB and TiDB are database types of their own. PostgreSQL, MySQL and SQLite connections work as before, apart from the fixes below.

Before you update:

- A MySQL connection to a TiDB server, and a PostgreSQL connection to a CockroachDB server, are now refused. Edit the connection and choose TiDB or CockroachDB. A MySQL connection to a MariaDB server keeps working, and the status bar says MariaDB.
- Once this version saves your connections, older versions cannot open the file. A copy of the old file stays next to it as `connections.json.v3.bak`.

Fixes that protect your data. Please update if you use MySQL, MariaDB or TiDB:

- A comment could hide a write, which then ran without a question, also on Production. Examples are `/*!99999 ' */ DELETE …` and `SELECT 1 --/*!00000 1*/; DELETE …` on MySQL, MariaDB and TiDB, and on TiDB `/*T![…] */` comments that name a feature the server knows beside one it does not.
- A read-only connection to MariaDB, with an account that may change server settings, could change them through a comment that MariaDB skips.
- On TiDB, a setting name written in backticks could turn on changing the whole server with a plain `SET`, without a question.

New:

- **MariaDB:** Safe run, undo, grid editing, CSV import, sessions, schema and data compare, and AI tools. Explain plans and slow queries are not available yet. `mariadb://` URLs and DBeaver MariaDB connections choose it.
- **CockroachDB:** browsing, Safe run, grid editing, CSV import, cancel, and AI tools. Undo, sessions, explain plans, compare and slow queries are not available yet, and the Safe run dialog says it cannot list who is waiting on you. `cockroach://`, `cockroachdb://` and DBeaver CockroachDB connections choose it.
- **TiDB:** browsing, Safe run, grid editing, CSV import and cancel. Undo, sessions, explain plans, compare, slow queries and AI tools are not available, and the Safe run dialog says it cannot list who is waiting on you. TiDB cannot enforce read-only, so Raica checks the text of each statement; use an account without write permission when nothing may be written. `tidb://` URLs and DBeaver TiDB connections choose it.
- The connection dialog shows a sample URL for the chosen database type.
- Interface and object tree text is 14 by default. The data grid and the SQL editor stay at 12.

Also fixed:

- On MariaDB 11.8, an undo failed with "Illegal mix of collations".
- On MySQL, a Safe run of `EXPLAIN ANALYZE DELETE` or `UPDATE` showed the number of plan lines as the number of rows changed. It now says those rows are not counted.
- On CockroachDB, Safe run failed, the tree could not list tables, and primary keys were not found.
- On TiDB, exporting all rows failed.
- On MariaDB, `CREATE OR REPLACE TABLE`, `DATABASE`, `SCHEMA` and `SEQUENCE` now ask first, and `sql_mode=ORACLE` is refused.
- On TiDB, `BATCH` statements now ask first.
- On macOS, the toolbar wrapped into a second row on a laptop screen, with buttons against the top of the window. The toolbar now stays on one row with even space above and below, the window buttons are centred on it, and button labels hide only when they do not fit.

## 0.4.1

- Fixed: on MariaDB, CockroachDB and TiDB, connected through the MySQL or PostgreSQL choice, some statements that write were taken for reads or session settings and ran without Safe run or a warning: MariaDB `SET STATEMENT … FOR` and `ANALYZE` of a write; CockroachDB `SET CLUSTER SETTING`, `RESET CLUSTER SETTING`, `EXPLAIN ANALYZE` of a write or a table change, and `[DELETE …]` inside a query; TiDB `SET CONFIG`, `SET BINDING`, `DESC ANALYZE` of a write, and instance settings changed with a plain `SET`. `SET DEFAULT ROLE`, on MySQL and MariaDB too, committed pending work behind Safe run. On CockroachDB a schema change no longer commits the changes waiting before it, a statement that already committed is no longer offered Rollback, and a `SELECT` no longer fails. A commit the server cannot confirm is reported as unknown. A TiDB server set to ignore read-only now refuses a read-only connection instead of accepting and ignoring it.
- Fixed: on PostgreSQL, a script with `ROLLBACK` or `ABORT` between its writes ran in Safe run, committed the writes after it, and Rollback did not take them back. Such a script is now refused before anything runs.
- Fixed: on PostgreSQL, some statements that write were taken for reads and ran on Production without a question: `EXPLAIN ("analyze")` and other quoted or escaped option names, `EXPLAIN ANALYZE` of a `WITH RECURSIVE … SEARCH` or `CYCLE` that deletes or updates, `DECLARE … CURSOR` for a query that writes, `COMMIT PREPARED` and `ROLLBACK PREPARED`, also on a read-only connection, and a setting with an escaped name such as `SET U&"…"`.
- Fixed: `COPY … FROM PROGRAM` was offered Rollback after the program had already run.
- Fixed: on TiDB, SQL inside a `/*T! … */` comment was not checked, so it could write on Production without a question.
- Fixed: `EXPLAIN` options with values, such as `(analyze 1)`, `serialize none` or TiDB `format=row`, hid a `DELETE` without `WHERE` from the warning, and made a read-only connection refuse a `SELECT`.
- Fixed: on CockroachDB, `EXPLAIN ANALYZE SET autocommit_before_ddl`, `SHOW COMMIT TIMESTAMP` and releasing a restart savepoint committed the changes waiting while Rollback was still offered.
- Fixed: with changes waiting on MySQL, MariaDB or TiDB, `EXECUTE`, `BACKUP`, `FLASHBACK` and `RECOVER` could commit them. A statement that may commit is now refused until you commit or roll back.
- Fixed: on a TiDB server that ignores locking clauses, `LOCK IN SHARE MODE`, `SQL_CALC_FOUND_ROWS` and exporting all rows failed.

## 0.4.0

- Settings (`Ctrl+,` or the gear button): theme, language, accent colour, fonts and text sizes, density, corners, the object tree, the SQL editor, the data grid, and the window. Changes show at once, and older workspace files still open.
- App text is larger by default. The data grid and the SQL editor stay small.
- The value panel uses its whole height and formats JSON by default (untick **Format JSON** to edit), and record view uses the whole width.
- In Vietnamese, **Cancel statement** in Sessions no longer reads like the button that closes the dialog.
- Saves from the data grid through Safe run can be undone from History for 7 days: changed rows get their old values, deleted rows come back, and added rows are removed. Rows someone touched since are left alone.
- Import a CSV file into a table from the tree or the table tab. All rows go in one transaction, a bad row is reported with its line, and on Production it goes through Safe run.
- With manual commit, Commit waits until a running import has finished. **Stop** keeps nothing of the file.
- Fixed: after the character set of a session was changed, adding a row could store text other than what you typed. It is now refused, like a change or a deletion. A CSV import and an undo are refused the same way.
- Fixed: with manual commit, **Stop** pressed at the wrong moment could lose the edits waiting for Commit, or leave PostgreSQL having dropped them while Commit still reported success.
- Fixed: Commit could still report success when the changes waiting for it were gone: on PostgreSQL after a late Stop, on MySQL and MariaDB after a deadlock, a lock wait timeout, or a procedure rolled the transaction back. Raica now checks the transaction right before every `COMMIT` (the button, your own statement, a grid save, Safe run) and says what happened instead. On MySQL and MariaDB it also refuses your next statement, which would have committed by itself.
- Fixed: a query that only advances a sequence, such as `select nextval(…)` inside `WITH`, offered Rollback although the sequence keeps its new value. On MariaDB, `next value for` was also taken for a read and ran without any check.
- PostgreSQL notices and warnings, and MySQL warnings, show under the result that raised them and in the Safe run dialog.
- `:name` parameters. Raica asks for each value as text, NULL, or raw, and shows the statement before it runs.
- `Ctrl+Shift+F` formats SQL. It changes only spacing, line breaks, and keyword case.
- `Tab` and `Shift+Tab` reach every control in dialogs, and `Space` presses the focused one. `Enter` never presses a red button.
- An SQL editor with no result takes the whole height, and Raica remembers where you put the divider.
- Going back in a table restores the sort, the cursor and the scroll position.
- A new connection is selected and opened in the tree.
- Tabs for tables with the same name say which connection or schema they belong to, and keep the environment colour when not selected.
- Fixed: a table tab showed no server notices after a save without Safe run, or after a save that failed.
- Fixed: on a SQLite table with `ON CONFLICT IGNORE`, a save could report a row added that the table had skipped. The save is now rolled back and says why.
- Fixed: cancelling the discard question after changing a filter left the new filter in the box.
- Fixed: a confirmed dialog could stay open when another one had opened above it.
- Fixed: row counts in the tree could sit under the scroll bar.
- `raica mcp` lets AI tools such as Claude and Cursor read a database over MCP. It is off for every connection until you tick **Let AI tools read**, and Production asks a second time. Statements the tool runs appear in History, marked as run by AI. A statement is limited in time, rows, size and memory. [What it can and cannot do](docs/guide/ai-tools.md).
- `raica --version` and `raica --help` print and exit without opening a window. An unknown argument now exits with an error.
- Fixed: a function written as a quoted name, such as `select "nextval"('s')`, was taken for a read. It ran without Safe run on Production, and `"set_config"` could lift a read-only PostgreSQL connection.
- Fixed: after a `--` comment followed by a control character on MySQL, or in a PostgreSQL `E'…'` string continued on the next line, Raica could read a statement differently from the server and so miss what it does.
- Fixed: typing in a long script that names one table many times could queue a read of that table for every mention, and Run waited behind them.
- Fixed: the close button of the selected tab could be cut off when the tabs first overflowed.
- Right-click a table to rename, truncate or drop it. Raica writes the statement in the SQL editor and runs nothing until you do. No `CASCADE`.
- Sessions and locks for PostgreSQL and MySQL: who is connected, what they run and who blocks whom, with Cancel statement and Terminate session.

### Pro

- Compare two schemas and open a script that makes the target like the source. Changes that lose data are not ticked.
- Compare the rows of two tables and open an `INSERT`, `UPDATE` and `DELETE` script. `DELETE` is not ticked. The script puts back the session settings it changes, also when it stops midway.
- See slow queries from `pg_stat_statements` or `performance_schema`, sorted by calls, time or rows.
- These three are Pro: free during the beta, and later versions will need a paid account for them. Everything else stays free.

### License

- The Pro features are under the Elastic License 2.0, which is source-available and not open source. The rest stays Apache 2.0.

## 0.3.1

**Upgrade if you edit rows in the data grid.** In 0.3.0, saving an edit or a deletion could change a different row from the one you selected, and still report one row.

It could happen when the key of the table held:

- on PostgreSQL, a `timestamptz` while `DateStyle` is German, SQL or Postgres and the time zone has an abbreviation that PostgreSQL reads as another zone. With `Asia/Kolkata`, `IST` is read back as Israel time.
- on PostgreSQL, a `real` or `double precision` while `extra_float_digits` is 0 or lower, or anything below 3 before PostgreSQL 12.
- on PostgreSQL, text outside plain ASCII after `client_encoding` was changed.
- on MySQL and MariaDB, a `FLOAT`. 16777216 and 16777200 were both shown as 16777200.
- on MySQL and MariaDB, a `TIMESTAMP` in the hour that repeats when the clocks of the session's time zone go back, or any `TIMESTAMP` after `SET time_zone`.
- on MySQL and MariaDB, text after `SET NAMES` with another character set, or with a backslash after `NO_BACKSLASH_ESCAPES` was set.
- on SQLite, both the number 1 and the text '1' in a column without a type, or text that is not valid UTF-8.

The server, database or role can set the PostgreSQL ones, so you may have them without typing them. If you saved such rows with 0.3.0, check the rows you edited and the rows whose keys are close to theirs.

### Grid

- A save or deletion changes the row that was shown, or changes nothing and says why.
- PostgreSQL dates are read in ISO form and floats in full. A MySQL `FLOAT` is shown in full.
- A row is refused when its key cannot name one row: a `TIMESTAMP` in a repeated hour, two SQLite keys that look the same, or text that could not be decoded. Change it with a SQL statement.
- A save is refused after a change to a session setting that decides how keys are read: `time_zone`, the character set, `NO_BACKSLASH_ESCAPES`, `client_encoding` or `lc_monetary`. Set it back and reload the table.
- A MySQL table keyed by a `TIMESTAMP` has to be reloaded after you disconnect.

### SQL results and exports

- PostgreSQL connections now start with `DateStyle` ISO, `IntervalStyle` postgres and `extra_float_digits` 3, whatever the server, database or role sets. Exported dates and floats load back as they were.
- MySQL `FLOAT` values are no longer rounded.
- An infinite SQLite `REAL` is shown and exported as `9e999`, not as `inf`, which loaded back as text.

### Not fixed yet

- MySQL and MariaDB: in autocommit, a script with several statements, and the result of `CALL`, still show `FLOAT` rounded. Run the query on its own before you export it.
- MySQL and MariaDB: the two moments of a repeated hour are exported as the same `TIMESTAMP` text, so both load back as the earlier one.
- PostgreSQL: after your own `SET` or `RESET` of `DateStyle` or `extra_float_digits`, a script with several statements, or a query inside your own transaction, follows it. A single query in autocommit and Export all rows do not.
- CSV, TSV, JSON and Markdown write binary values as `<N bytes>`, not the bytes. SQL `INSERT` export refuses them.
- SQLite: exports of a column without a declared type do not keep the difference between the number 1 and the text '1'.

## 0.3.0

### Before you upgrade

- Passwords move from `secrets.json` into the system keyring on the first launch. **Going back to 0.2 means typing your passwords again.**
- The config files gain a version number. Raica copies an older file next to the original before it rewrites it.

### Writing to production

- Connections marked Prod open in Safe run. A write runs inside a transaction, shows the rows it touched in each table and the sessions that wait for you, then waits for Commit. It rolls back after 30 seconds.
- A plain `UPDATE` or `DELETE` can be undone from History for 7 days.
- A new connection needs a type (Local, Dev, Staging or Prod) before it can be saved.

### Connecting

- `verify-ca` and `verify-full` check the server certificate.
- SSH tunnels through your system `ssh`.
- Paste a connection URL, import from DBeaver or `.pgpass`, or duplicate a connection.
- "Ask every time" saves no password.
- Raica notices a connection that died during sleep or a network drop and opens a new one.

### Daily work

- Export every row of a query, not only the loaded ones.
- Sort and filter query results, sort by several columns, find in the grid.
- Find and replace in the SQL editor, comment toggling, and the position of a server error.
- Open a table from its name in SQL, join suggestions from foreign keys, `*` expansion.
- Rename, delete, open and save scripts. Reopen a closed tab.
- Count, sum, average, minimum and maximum of selected cells.
- Query plans as a tree, and functions, sequences, triggers and types in the object tree.
- Light, dark or system theme.
- Completion stays fast in schemas with thousands of tables.

### Installing and reporting problems

- Linux packages (`.tar.gz` and `.deb`), an unsigned macOS `.dmg`, and SHA-256 sums on each release.
- When no window can open, Raica prints why and how to fix it.
- The Help menu links to the releases page and copies diagnostics for a bug report.
