# Privacy and safety

## Network

Raica has no telemetry, no crash reports, and no automatic update check. This beta has no account and no license check, including for the [Pro features](pro.md). It connects only to the database servers you configure, and to their SSH hosts through your `ssh` when a connection uses a tunnel. It has no HTTP client.

**Help > Check for updates on GitHub** opens a page in your browser. **Help > Copy diagnostics** puts the Raica version, operating system, display server, and graphics adapter on your clipboard. It holds no host, user name, or password, and Raica sends nothing.

To check the network use yourself on Linux:

```sh
strace -f -qq -e trace=connect -o raica.connect raica
grep AF_INET raica.connect
```

## AI tools

Nothing is open to AI tools until you turn it on for a connection. When you do, the rows the tool reads leave your computer through that tool. The statements it sends are kept in `history.jsonl`. See [Let AI tools read your database](ai-tools.md).

## Files on your computer

Raica keeps its files in `~/.config/raica`, on Linux and macOS. It writes them so that only your account can read them.

| File | What it holds |
|---|---|
| `connections.json` | Host, port, user, database, SSH host, and key file path of each connection |
| `keyring.json` | Which connections have a password in the keyring |
| `secrets.json` | Passwords, not encrypted. Only on a computer without a keyring |
| `history.jsonl` | The statements you ran, in plain text |
| `scripts/` | Your saved scripts, in plain text |
| `workspace.json` | Open tabs, language, theme, and other settings |
| `undo/` | Old values of rows you can still undo, not encrypted, kept 7 days |

A password you type into a statement, such as `CREATE USER`, stays in the history and in the script.

A keyring protects passwords while they are stored. It does not protect them from other programs that run as you while the keyring is unlocked.

## What Raica does not protect you from

- The connection type is your answer. Safe run works only on Production connections.
- A port forward you set up yourself makes a remote server look like this computer.
- A `SELECT` that calls a function that writes counts as a read and runs at once.
- Raica reads SQL as text. It is not the server's parser.

[What Raica promises](../safety.md) lists every promise with how it was checked, and shows how to create a read-only database account.

## Report a security problem

Report it privately through [GitHub security advisories](https://github.com/vuongpa/raica/security/advisories/new). Do not open a public issue.
