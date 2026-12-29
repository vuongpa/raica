# Compare and analyze (Pro)

Three features are **Pro**: schema compare, data compare, and slow queries from the server. Compare works with PostgreSQL, MySQL, MariaDB, and SQLite, and slow queries with PostgreSQL and MySQL. They are free during the beta. Later versions will need a paid account for them. The price and the date are not decided, and they will be written in the release notes before anything changes. Everything else stays free, including Safe run, undo, read-only connections, and the confirmation before destructive statements.

Open them from **Analyze** in the toolbar. Each one opens in its own tab, on its own read-only connections, so a connection without a saved password asks for it again. These tabs do not come back after a restart.

None of them changes a database. A comparison opens a script in the SQL editor of the target connection. Read it, then run it yourself. On a Prod connection it goes through [Safe run](safe-run.md) like any other script.

## Compare schemas

1. Choose a **Source** and a **Target**: a connection and a schema. Both must use the same engine.
2. Press **Compare**. The list shows what differs in tables, columns, primary keys, unique and check constraints, indexes, foreign keys, and views.
3. Select a line to see both sides and the statements for it.
4. Tick what you want and press **Open script in SQL editor**.

The script makes the target like the source. A change that loses data, such as a dropped table, a dropped column, or a changed type, is marked **Destructive** and is not ticked. A difference that Raica cannot write correctly has no checkbox and says why.

- If a statement depends on a change you left unticked, the server rejects it. Tick that change too.
- A view that reads a column whose type changes is dropped and created again. Grants on that view are lost.
- Functions, triggers, sequences on their own, grants, owners, and comments are not compared. Neither are MySQL table options such as the engine or the default character set.
- Partitioned, inherited, foreign, and virtual tables are listed but not scripted.
- SQLite cannot change most things about a table without rebuilding it. Those differences are listed without a statement.

## Compare data

1. Choose a table on each side. Both need the same primary key.
2. Press **Compare**. Raica reads both tables in key order without keeping them in memory. **Stop** ends the run and shows no result.
3. Select a row to see both sides.
4. Choose **Insert**, **Update**, and **Delete**, then open the script. **Delete** is not ticked.

- A column is left out, with the reason, when it is missing on one side, has a different type, is generated, or cannot be written back exactly. Rows the script inserts do not fill those columns, so the server uses the default or rejects the row.
- With more than 10,000 differences Raica shows the counts and writes no script.
- The script compares against what was read. If the target changes in between, compare again.
- A data script may set the time zone, `sql_mode`, or character set of your session while it runs, and puts them back at the end. If it stops midway while run as a whole, Raica puts them back. If you run it statement by statement and stop early, run the restoring lines at the end yourself.
- In PostgreSQL, inserting explicit keys does not move the sequence forward.

## Slow queries

Choose a connection. The list shows calls, total time, average time, and rows for each statement the server has recorded for that database, up to 200. Select a column header to sort by it. Double-click a line to open the statement in the SQL editor. The server replaces values with placeholders, so a statement may need them filled in before it runs.

| Server | Source | What it needs |
|---|---|---|
| PostgreSQL | `pg_stat_statements` | `shared_preload_libraries` and `CREATE EXTENSION` in the database. To see other users' statements, `pg_read_all_stats`. |
| MySQL | `performance_schema` | `performance_schema = ON` and `SELECT` on `performance_schema`. |
| SQLite | none | SQLite keeps no statistics. |

When something is missing, the tab says what and shows the command. Raica does not run it and has no button to reset the statistics.

## License

The source of these three features is in `crates/raica-app/src/pro` under the [Elastic License 2.0](../../crates/raica-app/src/pro/LICENSE). You can read it, but it is not an open source license. The rest of Raica is open source under [Apache 2.0](../../LICENSE).
