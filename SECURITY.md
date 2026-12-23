# Security

## Reporting a vulnerability

Report it privately through [GitHub security advisories](https://github.com/vuongpa/raica/security/advisories/new). Please do not open a public issue. Fixes go into the latest release.

## Network

Raica has no telemetry, no crash reporting and no automatic update check. It makes no network connection except to the database servers you configure, and to their SSH hosts through your system `ssh` when a connection uses a tunnel; resolving their host names is left to the operating system. No HTTP client is built into it.

**Check for updates** in the Help menu opens the releases page in your browser. **Copy diagnostics** puts the version, operating system, display server and graphics adapter on your clipboard, with no host, user name or password, and sends nothing.

It also talks to local services on your computer: the display server, D-Bus and the system keyring.

You can check this yourself on Linux:

```bash
strace -f -qq -e trace=connect -o raica.connect raica
grep AF_INET raica.connect
```

## Passwords

| Where | What |
|---|---|
| Linux | A lasting collection of the Secret Service (GNOME Keyring, KWallet) |
| macOS | One Keychain item. The macOS build has not been tested yet |
| No keyring available | `~/.config/raica/secrets.json`, mode `0600`, not encrypted. The connection dialog says so |
| "Ask every time" | Nowhere |

A keyring protects passwords at rest. It does not protect them from other programs running as you while it is unlocked.

After upgrading from 0.2, `secrets.json.bak` holds the old passwords (mode `0600`) until a later launch has read every one of them back from the keyring.

Import reads DBeaver's `data-sources.json` or your `.pgpass` when you open the Import dialog. DBeaver's `credentials-config.json` is never read. Passwords from `.pgpass` are saved only if you tick the box for them.

## Other files

`~/.config/raica` also holds your connections (host, port, user, database, SSH host and key file path), your saved SQL scripts and the statement history. The history and the scripts are plain text, so a password typed into a statement such as `CREATE USER` stays there.

## What Raica protects, and what it does not

See [docs/safety.md](docs/safety.md).
