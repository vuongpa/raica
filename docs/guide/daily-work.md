# Daily work

## Find things in the tree

Open a connection to see its databases, schemas, tables, views, functions, sequences, triggers, and types. Type in **Filter objects** to narrow the tree. Press `Ctrl+Shift+D` to find a table or view by name.

Right-click a table to open its data, start a script, generate `SELECT`, `INSERT`, `UPDATE`, `DELETE`, or DDL, export it, import a CSV file into it, or copy its name.

## Rename, truncate, or drop a table

Right-click a table and choose **Rename**, **Truncate**, or **Drop**. Raica writes the statement in a new script and runs nothing. Check it, then press `Ctrl+Enter`. It gets the same confirmation and Safe run as a statement you type.

- **Rename** fills in the current name twice. Change the second one.
- On SQLite, **Truncate** writes `DELETE FROM`.
- Raica never adds `CASCADE`. If another table depends on this one, the server's refusal is what you see.

Views and read-only connections have no such items.

## Sessions and locks

On PostgreSQL, MySQL, and MariaDB, right-click a connection or a database and choose **Sessions and locks**. The tab lists each session with its user, database, client, state, time, and current statement. **Blocked by** and **Blocks** show who is waiting for whom. The list changes only when you press **Refresh** or `F5`.

Select a session, then choose **Cancel statement** to stop what it is running, or **Terminate session** to disconnect it and roll back its open transaction. Raica asks first and names the session and the connection.

- If the session has ended, or now runs another statement, Raica does nothing and says so. MySQL tells two runs of the same statement apart by the second they started.
- Both buttons are off on a read-only connection, and for the session that reads the list.
- To see other users' statements, a PostgreSQL account needs `pg_read_all_stats`, and a MySQL account needs `PROCESS`. To stop them, the account needs `pg_signal_backend`, or `CONNECTION_ADMIN`.
- MySQL reports who blocks whom only when `performance_schema` is on and your account can read it.

## Look at a table

Double-click a table to open it. The **Data** view shows the rows. The **Properties** view shows columns, keys, foreign keys, referencing tables, indexes, and DDL.

- Type a condition such as `status = 'paid'` in the box above the grid and press `Enter` to filter.
- Click a column header to sort. `Alt`+click adds the column to the sort.
- Right-click a cell and choose **Filter by this value**.
- Rows load 200 at a time. Scroll to the end, or use the buttons under the grid, to load more.
- Press `Tab` to switch between the grid and a record view of one row.
- Press `F7` or `Shift+Enter` to see a long value, format JSON, or save it to a file.

## Follow foreign keys

Click the link in a foreign key cell, or press `Alt+Space`, to open the referenced row. `Ctrl`+click opens it in a new tab. To go the other way, right-click a cell and choose **Referencing tables**. `Alt+Left` and `Alt+Right` go back and forward.

## Get back to where you were

`Alt+Left` returns to a table with the same sort, cursor, and scroll position. Table tabs with the same name add the connection or the schema to their label.

In the SQL editor, the editor takes the whole height until there is a result. Drag the divider once and Raica keeps that editor height for every script, also after a restart.

After a grid save, server notices and warnings show under the grid, also when the save fails.

## Edit data

1. Double-click a cell, or press `Enter` or `F2`, and type the new value.
2. Use `Alt+Insert` to add a row, `Ctrl+Alt+Insert` to duplicate one, and `Alt+Delete` to delete one.
3. Check the statements with **Script**.
4. Press `Ctrl+S` to save, or `Ctrl+R` to discard.

A save writes all changes or none. You cannot edit views and query results. In a table without a primary key you can only add rows.

Raica also refuses a save when the value shown for a key cannot name one row, such as a MySQL `TIMESTAMP` in the hour that repeats when clocks go back. Change that row with a SQL statement. If you changed a session setting such as the time zone or character set after the table loaded, set it back and reload the table.

## Import a CSV file

1. Right-click a table and choose **Import CSV**, or choose **Import** under its grid.
2. Choose the file, its delimiter, whether the first line holds column names, and which text means `NULL`.
3. Match each column of the file to a column of the table, or **Skip** it. Columns are matched by name, or by position when the file has no names.
4. Check the first 20 rows, then choose **Import**.

On a Production connection the rows are tried in a safe run first, and nothing is kept until you choose **Commit**. Imported rows cannot be undone from History.

- All rows go in one transaction. If one row fails, none is kept, and Raica shows its line in the file with the server's message.
- Only an unquoted value can become `NULL`, so `""` stays an empty text. A file that Raica exported reads back the same way.
- The file must be UTF-8. There is no option to empty or recreate the table first.
- A MySQL import uses strict mode, so a value that does not fit is an error. SQLite stores any text in any column unless the table is `STRICT`.
- You cannot import into binary or MySQL `BIT` columns, views, or read-only connections.
- **Stop** ends the import and keeps nothing of the file. With manual commit, edits already waiting stay, and **Commit** is available again when the import has finished.

## Copy and count

Select cells with `Shift`+click or `Shift`+arrows. The status bar shows their count, sum, average, minimum, and maximum. `Ctrl+C` copies them with tabs between columns. The right-click menu copies as CSV, JSON, Markdown, or SQL `INSERT`.

`Ctrl+V` puts the whole clipboard text into each selected cell.

## Write SQL

Press `Ctrl+]` for a new script. Raica saves scripts as you type and opens your tabs again after a restart. `F3` lists the scripts of the connection, and `F2` renames one. `Ctrl+O` opens a `.sql` file and `Ctrl+Shift+S` saves the script as a file.

A semicolon or a blank line ends a statement.

| To | Press |
|---|---|
| Run the statement at the cursor, or the selection | `Ctrl+Enter` |
| Run it into a new result tab | `Ctrl+\` |
| Run the whole script | `Alt+X` |
| Show the plan as a tree, without running the statement | `Ctrl+Shift+E` |
| Cancel a running statement | `Esc` |

Completion opens as you type, or with `Ctrl+Space`. After `JOIN` or `ON` it offers joins from foreign keys. Right after `*` it offers the list of columns. `Ctrl`+click a table name or alias, or press `F4` on it, to open the table.

## Parameters

Write `:name` where a value goes, for example `select * from users where email = :email`. When you run or explain the statement, Raica asks for each value:

- **Text** becomes a quoted string. Quotes and backslashes inside it cannot end the string.
- **NULL** writes `NULL`.
- **Raw** puts what you typed into the statement as it is. Use it for a number in MySQL's `LIMIT`, a list, or an expression. Raw text is SQL, so type it with the same care. On SQLite, use it also to compare a number with an expression such as `sum(total)`, because a Text value never matches a number there.

The dialog shows the statement that will run. The Production confirmation, Safe run, and History see that same statement. Raica remembers the values for the connection until you quit.

A colon is not a parameter inside a string, a comment, a quoted name, or a `$$` body, nor in `::`, `:=`, or an array slice. Put a space, `(`, `,`, or an operator such as `=` before the colon.

PostgreSQL text cannot hold a NUL character, so Raica refuses such a value. For MySQL, a value with a backslash or a NUL is written in hexadecimal. If a statement with parameters has a string that could be read two ways, such as `'it\'s'`, Raica does not run it. Write a quote inside a string as `''`.

## Format SQL

Press `Ctrl+Shift+F` to format the selection, or the whole script when nothing is selected. Formatting changes only spaces, line breaks, and the case of keywords. Raica compares the statement before and after, and leaves the text as it was if anything else would differ. `Ctrl+Z` undoes it in one step.

The bodies of routines and triggers keep their layout.

## Server messages

PostgreSQL notices and warnings, and MySQL warnings, appear under the result of the statement that raised them, also when the statement fails. Safe run shows them before you choose Commit. Raica keeps the first 200 and counts the rest.

## Work with results

Each run shows its rows under the editor. Pin a result tab with `Ctrl+Shift+P` to keep it. You can filter and sort query results too.

Choose **Export** under the results to write CSV, JSON, or Markdown. If only part of the rows are loaded, you can export **All rows**. Raica then runs the query again, and on Production it asks first. MongoDB and Redis query results export only the loaded rows.

## History

Press `Ctrl+H` outside the SQL editor, or choose the clock button. History shows the last 500 statements with their time, connection, and duration, and marks the ones that were cancelled, rolled back, or failed. Type to filter. Click a statement to open it in a new script.

## Language and theme

The toolbar switches between English and Vietnamese, and between the light, dark, and system themes.

## Settings

Press `Ctrl+,` or choose the gear button. Every change shows at once and is kept with your open tabs.

- **Appearance**: theme, language, accent colour (black and white by default, or teal, green, violet, or graphite), font, text size from 11 to 18 (14 by default), compact or comfortable density, and corner rounding.
- **Object tree**: its own text size, the side it sits on, and whether it shows estimated row counts.
- **SQL editor**: code font, text size from 10 to 22 (12 by default), line spacing, tab width, line wrapping, line numbers, suggestions while typing, and the keyword case used by Format SQL.
- **Data grid**: interface or code font, text size from 10 to 18 (12 by default), row density, stripes, grid lines, the text shown for NULL, and how many rows each load brings. NULL text cannot be empty.
- **Window**: the status bar, and whether the last tabs open again. The status bar still shows while a transaction is open or a connection is being made.

In a narrow window the toolbar leaves out the language and theme buttons. Both are in Settings. With large text in a small window it also leaves out the clock button; press `Ctrl+H` outside the SQL editor to open History.

**Restore defaults** resets the section you are looking at, and **Restore all** resets every section. Neither changes the language.

The colours of Production and Staging, the Safe run time limit, and the questions asked before destructive statements cannot be changed.
