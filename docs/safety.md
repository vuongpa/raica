# What Raica promises, and what it cannot stop

Raica is built so that damaging production data by accident is hard. It is not a permission system. The only thing that reliably stops a write is a database account that is not allowed to make it.

Every promise below names the test that proves it. `cargo test --workspace` runs them against real PostgreSQL, MySQL and SQLite, as described in the [README](../README.md#develop). Promises marked "by hand" have no automated test and were checked on screen.

## Production writes

These apply to a connection marked **Prod**, in its default mode, Safe run.

| Promise | Proof |
|---|---|
| A Prod connection starts in Safe run | `production_starts_in_safe_run`, `only_production_tries_writes_first_and_confirms_them` |
| A statement classified as a write is refused by the driver unless it goes through Safe run | `postgres_tries_writes_before_committing_them`, `mysql_tries_writes_before_committing_them`, `sqlite_tries_writes_before_committing_them` |
| Statements are told apart as reads, writes that can be rolled back, writes that cannot, and transaction control | `separates_what_a_rollback_can_undo_from_what_it_cannot`, `a_script_takes_one_route` |
| Rollback and the timeout leave no change; Commit applies exactly what ran; a script with a failing statement leaves nothing | the three `*_tries_writes_before_committing_them` tests |
| Edits made in the data grid go through Safe run too | the three `*_tries_writes_before_committing_them` tests |
| Cascaded and trigger writes are counted per table (PostgreSQL, SQLite) or listed as not counted (MySQL) | `cascaded_rows_are_counted_or_listed_on_every_engine`, `trigger_writes_are_counted_or_listed_on_every_engine` |
| Sessions blocked by your open transaction are listed (PostgreSQL, MySQL) | `blocked_sessions_are_listed_while_a_safe_run_waits` |
| A safe run gives up after 5 seconds on a lock held by someone else | `a_lock_held_by_someone_else_gives_up_after_five_seconds` |
| Server-side time limits apply while a safe run is open and are put back afterwards | `postgres_limits_apply_only_inside_the_safe_run`, `mysql_limits_are_restored_after_the_safe_run` |
| A statement that cannot be rolled back runs only after you confirm it, and no Rollback is offered | `statements_that_cannot_be_rolled_back_run_only_when_confirmed`, `mysql_tables_without_transactions_are_named_before_writing` |
| If the connection drops while the dialog is open, nothing is committed | `a_connection_lost_during_the_wait_commits_nothing` |
| If the connection drops during `COMMIT`, Raica says it does not know the outcome and does not run it again | `a_safe_run_commit_cut_off_is_reported_as_unknown`, `a_connection_lost_during_commit_is_reported_as_unknown` |
| Rollback has the focus; Enter, `Esc` and the close button all roll back | by hand |

With manual commit on Prod, a transaction left idle for 5 minutes is rolled back (the three `*_tries_writes_before_committing_them` tests). The pending row count in the status bar and the warning one minute earlier were checked by hand.

## Any connection

| Promise | Proof |
|---|---|
| Destructive statements (`DROP`, `TRUNCATE`, `DELETE` or `UPDATE` without `WHERE`) are confirmed, with the target named | `names_what_each_destructive_statement_would_destroy`, `a_delete_without_where_names_the_table_on_the_button`, `a_safe_run_replaces_the_write_confirmation_but_not_the_destructive_one` |
| A write that was cut off at a blank line is confirmed | `a_write_cut_at_a_blank_line_is_confirmed_on_any_connection` |
| A read-only connection refuses writes, in the app and on the server | `enforces_read_only` |
| Saving grid edits changes all rows or none when a row no longer matches | `applies_changes_and_rolls_back_conflicts` |
| Losing a connection with uncommitted work is reported, not silently retried | `a_lost_connection_with_pending_work_is_reported` |
| MySQL statements that would commit your pending work by themselves are refused | `mysql_statements_that_would_commit_pending_work_are_refused`, `refuses_to_commit_pending_work_as_a_side_effect` |

## Choosing the connection type

| Promise | Proof |
|---|---|
| A new connection is not saved until you choose its type | `a_connection_is_not_saved_before_its_type_is_chosen` |
| Marking a server on another machine as Local is questioned | `only_a_server_elsewhere_marked_local_is_questioned`, `only_this_machine_counts_as_local` |
| Older connections that point elsewhere and are marked Local are shown once for review | detection as above; showing it once, by hand |

## Imported connections

| Promise | Proof |
|---|---|
| A type is filled in only where DBeaver's answer is certain: a Development server elsewhere is left for you to choose | `the_type_follows_dbeaver_only_where_it_is_certain`, `a_shared_network_profile_supplies_the_tunnel_and_a_missing_one_is_said` |
| A `.pgpass` line never gets a type by itself | `pgpass_lines_become_connections_that_still_need_a_type` |
| A tunnel whose settings could run a command is not imported | `a_tunnel_that_could_run_a_command_is_not_imported` |
| Nothing is imported while a ticked connection has no type | by hand |

## Server identity

| Promise | Proof |
|---|---|
| `verify-ca` and `verify-full` accept your authority and reject another, saying why | `the_right_authority_verifies_the_server`, `another_authority_is_rejected_with_the_reason` |
| Only `verify-full` checks the host name | `only_verify_full_checks_the_host_name` |
| `verify-ca` needs a CA file; `verify-full` without one trusts only the system store | `verify_ca_needs_a_readable_authority_file`, `verify_ca_cannot_be_saved_without_an_authority_file`, `verify_full_without_a_file_trusts_only_the_system_store` |
| The status bar reports what the connection got, not what was asked | `the_transport_reports_what_happened_not_what_was_asked` |
| Cancelling and reconnecting use the same TLS settings | `cancelling_and_reconnecting_keep_the_same_tls_settings` |
| A new remote connection starts at `require` | `a_new_remote_connection_asks_for_tls_unless_told_otherwise` |

## SSH tunnel

These are proved by `crates/raica-drivers/tests/tunnel.rs` against an SSH server in a container.

| Promise | Proof |
|---|---|
| A tunnelled connection never counts as this computer | `a_tunnelled_connection_never_counts_as_local` |
| `verify-full` checks the host you typed, not the local end of the tunnel | `verify_full_checks_the_typed_host_not_the_loopback_end_of_the_tunnel` |
| An unknown host key is refused | `an_unknown_host_key_is_refused_with_the_command_to_run` |
| Nothing is sent to the local port before `ssh` itself says it is forwarding it | `nothing_is_sent_to_the_local_port_before_ssh_says_it_is_forwarding` |
| SSH settings that could be read as options or shell text are refused | `ssh_settings_that_could_be_read_as_options_or_shell_text_are_refused` |
| Disconnecting leaves no `ssh` process | `disconnecting_leaves_no_ssh_behind` |

An `ssh` left behind by a killed app is closed at the next launch. This was checked by hand.

## Passwords and settings

| Promise | Proof |
|---|---|
| With a keyring, passwords are in no file of Raica | `passwords_go_to_the_keyring_and_not_to_any_file` |
| Moving from the old file loses no password, even if the keyring fails halfway | `a_migration_that_fails_midway_loses_no_password`, `the_old_file_is_backed_up_and_the_backup_goes_on_a_later_launch`, `the_backup_stays_while_the_keyring_cannot_give_it_back` |
| A locked keyring gets nothing written to a file and nothing overwritten | `a_locked_keyring_gets_nothing_written_to_a_file_and_nothing_overwritten`, `a_machine_that_used_its_keyring_does_not_fall_back_to_a_file` |
| Without a keyring the password file is readable only by your account | `without_a_keyring_passwords_stay_in_a_private_file` |
| A duplicate gets its own copy of the password, or is not made when the password cannot be read | `a_duplicate_keeps_the_settings_and_the_password_under_its_own_id`, `a_connection_whose_password_cannot_be_read_is_not_duplicated` |
| Deleting a connection deletes its password | `saves_updates_and_deletes_profiles_with_private_secrets`, `a_password_deleted_while_the_keyring_was_locked_is_removed_later` |
| Settings from a newer version are not overwritten; older ones are backed up before upgrading | `refuses_to_touch_files_written_by_a_newer_version`, `backs_up_files_of_an_older_version_before_upgrading_them` |

The Linux keyring is also tested against a real, private `gnome-keyring-daemon` with `./scripts/keyring-test.sh`. The macOS Keychain code has never been run.

## What Raica cannot stop

**The connection type is your answer.** Safe run only happens on connections marked Prod. A port forward you set up yourself makes a remote server look like this computer, so Raica will not question marking it Local.

**Reads are not held back.** A `SELECT` that calls a function which writes is classified as a read and runs straight away.

**A rollback does not undo everything.** PostgreSQL sequences and MySQL auto-increment counters keep their new values. Triggers, functions and procedures that reach outside the transaction (`dblink`, a request to another service, a table without transactions) have already acted. MySQL reports the last case and Raica shows it; the others are invisible.

**Row counts have limits.**

- MySQL counts only the statement's own rows, and for `UPDATE` the rows matched. Cascades and triggers are listed, not counted. Triggers are not listed if your account lacks the `TRIGGER` privilege.
- PostgreSQL gives no row count for `TRUNCATE` or `DROP`, and none at all when `track_counts` is off.
- SQLite writes to virtual tables are not counted.

**The list of waiting sessions can be incomplete.** MySQL sessions waiting for a metadata lock are not listed. PostgreSQL hides their SQL from accounts without `pg_read_all_stats`, and MySQL needs access to `performance_schema`.

**Raica reads SQL as text.** Its classification is careful but it is not the server's parser.

**`prefer` and `require` do not verify the server.** Use `verify-full` or `verify-ca` on networks you do not trust.

## Use a read-only account

For looking at production, connect with an account that cannot write.

PostgreSQL 14 or newer:

```sql
CREATE ROLE reader LOGIN PASSWORD 'choose-one';
GRANT pg_read_all_data TO reader;
ALTER ROLE reader SET default_transaction_read_only = on;
```

MySQL:

```sql
CREATE USER 'reader'@'%' IDENTIFIED BY 'choose-one';
GRANT SELECT, SHOW VIEW ON shop.* TO 'reader'@'%';
```

The grants are what protect you. A `SECURITY DEFINER` function or procedure the account may execute still runs with its owner's rights.
