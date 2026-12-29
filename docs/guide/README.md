# Raica documentation

Raica is a free, open source database client for PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB, and SQLite on Linux and macOS. The next release adds [read-only MongoDB, Redis, and Oracle](connect.md#mongodb-redis-and-oracle). On a connection you mark as production, a write runs in a transaction first and waits for your decision.

- [Install](install.md). Packages for Linux and macOS, checksums, uninstall.
- [Connect to a database](connect.md). Paste a URL, import, SSH tunnel, TLS, passwords.
- [Safe run and undo](safe-run.md). What happens before and after you write to production.
- [Daily work](daily-work.md). Tables, filters, editing, the SQL editor, export, history.
- [Compare and analyze](analyze.md). Schema compare, data compare, slow queries.
- [AI tools](ai-tools.md). Let Claude or Cursor read a database, and nothing else.
- [Keyboard shortcuts](shortcuts.md).
- [Privacy and safety](privacy.md). Network use, files on your computer, limits.
- [Troubleshooting and FAQ](troubleshooting.md).

## How do I

| Task | Where |
|---|---|
| Open a connection from a URL | [Paste a connection URL](connect.md#paste-a-connection-url) |
| Bring my DBeaver connections | [Import from DBeaver or .pgpass](connect.md#import-from-dbeaver-or-pgpass) |
| Reach a database behind a bastion | [Connect through an SSH tunnel](connect.md#connect-through-an-ssh-tunnel) |
| Verify the server certificate | [Encrypt the connection with TLS](connect.md#encrypt-the-connection-with-tls) |
| Take back a committed change | [Undo a committed change](safe-run.md#undo-a-committed-change) |
| Keep a transaction open | [Commit by hand instead](safe-run.md#commit-by-hand-instead) |
| Filter and edit rows | [Look at a table](daily-work.md#look-at-a-table) and [Edit data](daily-work.md#edit-data) |
| See a query plan | [Write SQL](daily-work.md#write-sql) |
| Export to CSV or JSON | [Work with results](daily-work.md#work-with-results) |
| Block every write | [Choose the connection type](connect.md#choose-the-connection-type) |

[What Raica promises](../safety.md) lists each safety promise with the test that proves it, or says it was checked by hand.

![A query and its result on a connection marked production](../images/light.png)
