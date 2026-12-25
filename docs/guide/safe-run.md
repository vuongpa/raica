# Safe run and undo

A connection of type **Production** shows **Safe run** in the toolbar. Every statement that writes, and every save from the data grid, runs inside a transaction first. Nothing is committed until you choose **Commit**.

![The Safe run dialog: rows deleted in three tables, one session waiting, and the Commit and Rollback buttons](../images/safe-run-dialog.png)

## Read the dialog

- The target: the connection, user, host, and database.
- The SQL that ran.
- The rows changed in each table, and what could not be counted, such as rows written by triggers on MySQL.
- Whether the change can be undone, with up to three rows before and after.
- The sessions that wait for your locks. PostgreSQL, MySQL, and MariaDB report them. On CockroachDB and TiDB the dialog says it cannot list them.
- The time left. After 30 seconds Raica rolls back by itself.

**Rollback** is the default. `Enter`, `Esc`, and the close button all roll back, also after you move to **Commit** with `Tab`. To commit from the keyboard, move to **Commit** and press `Space`.

![A Safe run of an UPDATE that says it can be undone and shows rows before and after](../images/undo-preview.png)

## Limits that protect the server

A safe run gives up after 5 seconds if someone else holds a lock it needs. On PostgreSQL a statement is stopped after 60 seconds. If your computer sleeps or the network drops while the dialog is open, nothing is committed, and the server rolls back by itself. If the connection drops during the commit itself, Raica says it does not know the outcome and does not run the statement again. Check the data before you retry.

## Statements that cannot be rolled back

Some statements take effect at once, for example MySQL `TRUNCATE` and changes to MySQL table structure, or a write to a table without transactions. Raica asks first and says **This cannot be rolled back**. There is no preview and no undo.

In Safe run, Raica refuses `BEGIN`, `COMMIT`, a `ROLLBACK` next to a write, and other statements that control transactions. It also refuses a script that mixes statements that can be rolled back with statements that cannot.

## Destructive statements

On every connection, Raica asks before `DROP`, `TRUNCATE`, and a `DELETE` or `UPDATE` without `WHERE`, and names the table. On Production the statement then goes through Safe run if it can be rolled back.

A blank line ends a statement. If a blank line cuts off the rest of a write, for example its `WHERE`, Raica warns you before it runs.

## Commit by hand instead

Choose **Manual commit** in the toolbar to keep a transaction open over several statements. On Production, Raica asks before each write, and the status bar shows the pending rows and how long you have held them. A transaction that sits idle for 5 minutes is rolled back, with a warning one minute earlier.

Commit succeeds only if the server still holds your whole transaction. A server can give it up on its own, for example after a failed statement on PostgreSQL or a deadlock on MySQL. Raica then says so, and nothing is reported as saved. Check the data, choose **Rollback**, and run your changes again.

## Undo a committed change

After you commit a safe run of a plain `UPDATE` or `DELETE`, or of a save from the data grid, you can undo it for 7 days.

1. Press `Ctrl+H` outside the SQL editor, or choose the clock button.
2. Choose **Undo** on the statement.
3. Check the rows that will be restored, then choose **Commit**.

A save from the grid is one entry in History, and one undo takes back all of it: changed rows get their old values, deleted rows are added again, and added rows are removed. In the dialog, `+` marks a row that will be added and `-` a row that will be removed.

![Statement history with the Undo button](../images/history-undo.png)

![The undo runs as a safe run and lists the values it restores](../images/undo-dialog.png)

Undo writes a row only if it still holds what your statement left there. A row that someone changed, deleted, or created again since is listed and left alone.

## When there is no undo

The dialog tells you before you commit, with the reason. Undo works only for one `UPDATE` or `DELETE`, or one grid save, on one ordinary table that ran in Safe run. It is not offered in these cases:

- Scripts, and statements with a subquery, a join, or `LIMIT`.
- On MySQL, a new row whose key the server does not report, for example a UUID default.
- Functions whose result can differ on a second call.
- Tables with no primary key, with triggers, with cascading foreign keys, with partitions or inheritance, or with generated or identity columns.
- A change to the primary key itself.
- Column types that may not be written back exactly.
- More than 1,000 rows or 8 MiB of old values.

Undo keeps the old rows, unencrypted, in `~/.config/raica/undo`, readable only by your account.

## What Safe run does not do

Safe run is not a permission system. A rollback does not reset sequences or counters, and it does not take back what a trigger or function already sent outside the database. To look at production without risk, use a database account that cannot write. [What Raica promises](../safety.md) has the full list and how each promise was checked.
