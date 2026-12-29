# What Raica promises, and what it cannot stop

Raica is built so that damaging production data by accident is hard. It is not a permission system. The only thing that reliably stops a write is a database account that is not allowed to make it.

Every promise below names the test that proves it. `cargo test --workspace` runs them against real PostgreSQL, MySQL and SQLite, as described in [Build and develop Raica](develop.md#run-the-tests). The tests in `compatible.rs` need MariaDB, CockroachDB or TiDB and [run separately](develop.md#test-compatible-servers). So do the server tests for MongoDB, Redis, and Oracle. The Oracle one has not been run yet. Promises marked "by hand" have no automated test and were checked on screen.

## Production writes

These apply to a connection marked **Prod**, in its default mode, Safe run.

| Promise | Proof |
|---|---|
| A Prod connection starts in Safe run | `production_starts_in_safe_run`, `only_production_tries_writes_first_and_confirms_them` |
| A statement classified as a write is refused by the driver unless it goes through Safe run | `postgres_tries_writes_before_committing_them`, `mysql_tries_writes_before_committing_them`, `sqlite_tries_writes_before_committing_them` |
| Statements are told apart as reads, writes that can be rolled back, writes that cannot, and transaction control | `separates_what_a_rollback_can_undo_from_what_it_cannot`, `a_script_takes_one_route`, `a_statement_that_only_advances_a_sequence_offers_no_rollback` |
| A function known to write or to outlive a rollback is seen also when its name is quoted or qualified | `a_function_that_writes_is_seen_however_its_name_is_written`, `a_lasting_function_is_seen_however_its_name_is_written`, `a_quoted_function_that_outlives_a_rollback_needs_confirming`, `enforces_read_only` |
| Rollback and the timeout leave no change; Commit applies exactly what ran; a script with a failing statement leaves nothing | the three `*_tries_writes_before_committing_them` tests |
| Edits made in the data grid go through Safe run too | the three `*_tries_writes_before_committing_them` tests |
| Cascaded and trigger writes are counted per table (PostgreSQL, SQLite) or listed as not counted (MySQL) | `cascaded_rows_are_counted_or_listed_on_every_engine`, `trigger_writes_are_counted_or_listed_on_every_engine` |
| Sessions blocked by your open transaction are listed (PostgreSQL, MySQL, MariaDB) | `blocked_sessions_are_listed_while_a_safe_run_waits`, `mariadb_names_who_blocks_whom` |
| A safe run gives up after 5 seconds on a lock held by someone else | `a_lock_held_by_someone_else_gives_up_after_five_seconds` |
| Server-side time limits apply while a safe run is open and are put back afterwards | `postgres_limits_apply_only_inside_the_safe_run`, `mysql_limits_are_restored_after_the_safe_run` |
| A script that rolls back its own transaction is refused before anything runs | `postgres_a_rollback_inside_a_script_cannot_commit_the_rest`, `a_script_takes_one_route` |
| A plan that runs its statement is judged by that statement, however its options are written | `postgres_a_quoted_plan_option_is_still_an_option`, `postgres_a_plan_option_with_a_value_is_not_the_statement`, `plan_options_are_read_by_their_shape` |
| A `DELETE` or `UPDATE` after a `SEARCH` or `CYCLE` clause is a write | `postgres_a_write_after_a_search_or_cycle_clause_is_not_a_read` |
| A cursor is judged by the query it runs | `postgres_a_held_cursor_runs_its_query` |
| `COMMIT PREPARED`, `ROLLBACK PREPARED` and `COPY … FROM PROGRAM` are writes with no Rollback | `postgres_a_prepared_transaction_is_not_settled_as_a_read`, `postgres_a_program_run_by_copy_is_not_offered_a_rollback` |
| A statement that cannot be rolled back runs only after you confirm it, and no Rollback is offered | `statements_that_cannot_be_rolled_back_run_only_when_confirmed`, `mysql_tables_without_transactions_are_named_before_writing` |
| If the connection drops while the dialog is open, nothing is committed | `a_connection_lost_during_the_wait_commits_nothing` |
| If the connection drops during `COMMIT`, Raica says it does not know the outcome and does not run it again | `a_safe_run_commit_cut_off_is_reported_as_unknown`, `a_connection_lost_during_commit_is_reported_as_unknown` |
| Enter, `Esc` and the close button roll back, also when `Tab` has moved to Commit; from the keyboard only `Space` on Commit commits | by hand |

With manual commit on Prod, a transaction left idle for 5 minutes is rolled back (the three `*_tries_writes_before_committing_them` tests). The pending row count in the status bar and the warning one minute earlier were checked by hand.

## Undo

A safe run of one plain `UPDATE` or `DELETE`, or of a save from the data grid, can be undone from History for 7 days after it is committed. Raica keeps the old rows on your computer and writes them back through another safe run.

**Undo writes a row only if it still holds exactly what your statement left there.** A row changed, deleted or recreated since is listed and left alone.

| Promise | Proof |
|---|---|
| A grid save that changes, deletes and adds rows is undone as a whole, in the reverse order, on all three engines | `grid_undo_reverses_updates_deletes_and_new_rows`, `grid_undo_writes_back_in_the_reverse_order` |
| Undoing an added row removes exactly that row, by the key the server gave it | `grid_undo_removes_exactly_the_row_the_server_numbered`, `mysql_grid_undo_follows_a_number_typed_as_zero` |
| After a grid save, rows someone else changed, deleted or recreated are listed and left alone | `grid_undo_leaves_rows_someone_else_touched` |
| A grid save that cannot be undone says why before Commit, and can still be committed | `grid_saves_that_cannot_be_undone_say_why`, `mysql_grid_undo_is_refused_when_the_new_key_cannot_be_known` |
| `NULL`, decimals, timestamps with time zones, binary, JSON, unicode and quotes come back exactly | `postgres_undo_puts_every_value_back`, `mysql_undo_puts_every_value_back`, `sqlite_undo_puts_every_value_back` |
| Session settings at the time of the undo do not change what is written | `postgres_undo_is_not_moved_by_session_settings`, `mysql_undo_is_not_moved_by_session_settings`, `postgres_undo_puts_text_back_whatever_character_set_the_session_uses`, `mysql_undo_puts_text_back_whatever_character_set_the_session_uses` |
| Columns the statement did not change are not written, and an automatic update time keeps its old value | `undo_leaves_columns_the_statement_did_not_change`, `mysql_undo_keeps_an_automatic_update_time`, `sqlite_undo_gives_a_deleted_row_its_rowid_back` |
| Rows changed by someone else are listed and not overwritten, even when only the case of a letter differs | `a_row_someone_else_changed_is_listed_and_not_overwritten`, `a_change_of_case_counts_as_someone_elses_change` |
| Rows the statement left as they were are not part of the undo | `rows_the_statement_left_as_they_were_are_not_part_of_the_undo` |
| Only plain statements qualify: no subquery, join, `LIMIT`, or function whose value may differ a second time | `reads_a_plain_update_and_delete`, `refuses_what_it_cannot_prove` |
| Tables with triggers, cascading foreign keys in either direction, generated or identity columns, partitions, inheritance, no primary key, or types that may not be written back exactly are refused with the reason; so is changing the key itself | `postgres_refuses_what_it_cannot_undo_and_says_why`, `mysql_refuses_what_it_cannot_undo_and_says_why`, `sqlite_refuses_what_it_cannot_undo_and_says_why`, `mysql_refuses_json_that_would_come_back_as_a_string`, `sees_a_conflict_clause_that_replaces_rows` |
| A MySQL account that may not be able to see every trigger and foreign key gets no undo | `mysql_refuses_an_account_that_cannot_see_every_trigger_and_key` |
| At most 1,000 rows and 8 MiB of old values | `a_thousand_rows_can_be_undone_and_one_more_cannot`, `old_values_too_large_to_keep_are_refused` |
| The rows read beforehand must be exactly the rows the statement changed, and nothing else may have been written | `postgres_refuses_when_a_row_appears_between_the_read_and_the_statement`, `postgres_refuses_when_written_tables_are_not_reported` |
| If the old rows cannot be read, the statement still runs and the dialog says it cannot be undone | `postgres_still_runs_a_statement_whose_old_rows_cannot_be_read` |
| The undo is refused on another server, database or file, or once the table has changed | `postgres_undo_is_refused_on_another_database`, `sqlite_undo_is_refused_when_the_file_was_replaced`, `undo_is_refused_once_the_table_is_not_the_same`, `undo_goes_back_to_the_same_table_whatever_the_search_path_says` |
| Every restored row is read back before Commit is offered; one difference and nothing is written | `an_undo_that_would_not_read_back_writes_nothing` |
| The old rows are in files only your account can read, deleted after 7 days or with their connection | `keeps_undo_data_private_and_shrinks_it_in_place`, `deletes_undo_data_after_seven_days`, `deleting_a_connection_deletes_its_undo_data` |
| The old rows are saved before Commit is possible, and dropped when nothing was committed | by hand |

## Compare and analyze

| Promise | Proof |
|---|---|
| A schema script leaves out drops and type changes unless you tick them | `postgres_schema_script_makes_the_target_like_the_source`, `mysql_schema_script_makes_the_target_like_the_source`, `sqlite_schema_script_makes_the_target_like_the_source` |
| A data script has no `DELETE` unless you tick it | `postgres_data_script_makes_the_target_like_the_source`, `mysql_data_script_makes_the_target_like_the_source`, `sqlite_data_script_makes_the_target_like_the_source` |
| A table without a primary key is not compared | `data_compare_refuses_a_table_without_a_primary_key` |
| A stopped data compare shows no result | `a_stopped_data_compare_reports_no_result` |
| More than 10,000 differences give counts and no script | `more_than_ten_thousand_changes_get_a_count_and_no_script` |
| Slow queries enables nothing on the server | `postgres_slow_queries_say_what_is_missing_and_enable_nothing` |
| On MariaDB, EXPLAIN shows the plan without running the statement, and Raica never proposes `ANALYZE`, which would run it | `reads_a_mariadb_plan_with_rows_and_cost`, `explains_only_what_a_planner_takes_and_never_runs_it` |
| A data script changes the rows it names, whatever the time zone, character set or quoting rules of the session that runs it | `postgres_data_script_changes_the_rows_it_names_whatever_the_session_settings`, `mysql_data_script_changes_the_rows_it_names_whatever_the_session_settings` |
| A data script run as a whole that stops midway leaves the session time zone, `sql_mode`, and character set as they were | `a_mysql_data_script_that_fails_midway_leaves_the_session_as_it_began`, `a_postgres_data_script_that_fails_midway_leaves_the_session_as_it_began`; the editor's own loop by hand |
| A SQLite compare stops at text that could not be written back as it is | `sqlite_data_compare_refuses_text_it_could_not_write_back` |
| These screens connect read-only and open scripts in the editor without running them | by hand |

## Any connection

| Promise | Proof |
|---|---|
| What an engine cannot do safely is refused by the driver, not only hidden on screen | `an_engine_refuses_what_it_does_not_declare`, `only_profiles_and_drivers_name_an_engine` |
| An engine declared to roll back row writes only lets nothing else into Safe run | `row_writes_only_keeps_everything_else_out_of_a_safe_run` |
| Destructive statements (`DROP`, `TRUNCATE`, `DELETE` or `UPDATE` without `WHERE`) are confirmed, with the target named | `names_what_each_destructive_statement_would_destroy`, `a_delete_without_where_names_the_table_on_the_button`, `a_safe_run_replaces_the_write_confirmation_but_not_the_destructive_one` |
| A write that was cut off at a blank line is confirmed | `a_write_cut_at_a_blank_line_is_confirmed_on_any_connection` |
| A read-only connection refuses writes, in the app and on the server | `enforces_read_only` |
| Saving grid edits changes all rows or none when a row no longer matches | `applies_changes_and_rolls_back_conflicts` |
| A save is rolled back, not reported as done, when a SQLite table skips a new row | `sqlite_a_row_the_table_skips_is_not_reported_as_added` |
| In a confirmation, Enter never presses the red button | by hand |
| A grid edit changes the row the grid showed, whatever date format the session uses | `a_grid_save_changes_the_row_it_showed_whatever_the_session_formats` |
| A grid save or deletion changes the row that was shown, or nothing | `postgres_a_grid_save_changes_the_shown_row_or_nothing`, `mysql_a_grid_save_changes_the_shown_row_or_nothing`, `sqlite_a_grid_save_changes_the_shown_row_or_nothing` |
| A key that cannot name one row, or a session setting that would read it differently, stops the save | `mysql_a_timestamp_key_in_a_repeated_hour_is_refused`, `mysql_a_save_is_refused_when_the_session_reads_keys_differently`, `postgres_a_save_is_refused_when_the_session_reads_keys_differently` |
| A new grid row is added as typed, or not at all | `postgres_a_new_row_is_added_as_typed_or_not_at_all_after_client_encoding_changes` |
| Exported dates and floating point numbers load back unchanged | `postgres_exported_values_load_back_unchanged`, `mysql_exported_floats_load_back_unchanged`, `sqlite_exported_reals_load_back_unchanged` |
| Losing a connection with uncommitted work is reported, not silently retried | `a_lost_connection_with_pending_work_is_reported` |
| A connection that went silent, as after sleep or a network drop, is replaced, and uncommitted work on it is reported as lost (PostgreSQL, MySQL) | the four `*_after_the_network_goes_silent` and `*_when_the_network_goes_silent` tests |
| Cancel drops what is waiting for the connection first; the statement running ahead of it is stopped only by cancelling again | `cancelling_what_is_waiting_leaves_the_running_statement_alone` |
| Exporting all rows runs only a single query that reads, again, inside a read-only transaction | `only_a_single_read_that_returns_rows_can_be_run_again`, the three `exporting_every_row_reads_again_without_writing` tests |
| On Prod, exporting all rows asks before it runs the query again | by hand |
| MySQL statements that would commit your pending work by themselves are refused, and so is one Raica cannot tell, such as `EXECUTE`. A procedure you `CALL` can still commit; Raica then says the work is gone | `mysql_statements_that_would_commit_pending_work_are_refused`, `refuses_to_commit_pending_work_as_a_side_effect`, `mysql_a_prepared_statement_cannot_commit_pending_writes`, `mysql_ordinary_statements_run_while_writes_are_pending` |

## CSV import

Imported rows cannot be undone, and the safe run says so before Commit.

| Promise | Proof |
|---|---|
| On Prod an import goes through Safe run; Rollback keeps nothing and Commit writes every value as it is in the file | `production_and_read_only_connections_hold_an_import_back`, `a_file_arrives_exactly_on_every_engine` |
| An import writes what the file holds or nothing, whatever character set the session uses | `an_import_writes_what_the_file_holds_or_nothing_whatever_character_set_the_session_uses` |
| One bad row keeps nothing and is named by its line in the file | `one_bad_row_leaves_nothing_and_names_its_line`, `a_nul_character_stops_a_postgres_import_at_its_line` |
| A read-only connection takes no import | `production_and_read_only_connections_hold_an_import_back` |
| A cancelled import keeps nothing, also when it is stopped during its last rows or while it waits for a lock | `a_running_import_can_be_cancelled_and_leaves_nothing`, `stop_is_obeyed_while_the_last_rows_are_going_in`, `stop_frees_an_import_that_waits_for_a_lock` |
| Stopping an import keeps the edits already waiting for your Commit, also when the stop reaches the server late | `stopping_an_import_keeps_the_edits_already_waiting_for_commit`, `a_cleanup_statement_that_fails_once_keeps_the_edits_waiting_for_commit` |
| Commit is not reported as done when PostgreSQL has already given up the transaction, after a late Stop or any other failed statement, whether you press Commit or type it | `a_commit_is_not_reported_once_postgres_has_given_up_the_transaction`, `commit_is_refused_after_a_late_stop_hits_the_schema_read_that_follows_a_set`, `a_typed_commit_is_refused_when_postgres_has_given_up_the_transaction` |
| Commit is not reported as done when the server rolled the transaction back by itself: a MySQL deadlock or a procedure, a SQLite trigger | `commit_is_refused_after_a_mysql_deadlock_on_a_read_rolled_the_transaction_back`, `commit_is_refused_after_a_mysql_procedure_ended_the_transaction`, `commit_is_refused_after_sqlite_rolls_the_transaction_back_by_itself`; a full rollback on MySQL lock wait timeout by hand |
| After MySQL rolled the transaction back, your next statement is refused instead of committing by itself | `nothing_is_written_by_itself_after_a_mysql_deadlock_rolled_the_transaction_back` |
| Nothing is committed when the check right before `COMMIT` fails, for manual commit, grid saves and Safe run | `a_commit_whose_check_fails_is_not_reported_as_done`, `a_grid_save_whose_check_fails_writes_nothing`, `a_safe_run_whose_check_fails_is_not_reported_as_committed` |
| Commit is refused while an import is running | `a_commit_pressed_while_an_import_runs_does_not_commit_it` |
| With manual commit the import joins your transaction and Rollback removes it | `an_import_runs_on_its_own_or_joins_an_open_transaction` |
| A file whose first line changed since the preview is refused | `a_file_that_changed_since_the_preview_is_refused`, `a_headerless_file_that_changed_since_the_preview_is_refused` |
| MySQL does not shorten or convert a value to make it fit | `mysql_does_not_bend_values_to_fit` |
| A table without transactions is refused | `mysql_tables_without_transactions_take_no_import` |
| An import never replaces a row, even in a SQLite table declared `ON CONFLICT REPLACE` | `sqlite_never_replaces_a_row_on_import` |

## Sessions and table changes

| Promise | Proof |
|---|---|
| Rename, Truncate and Drop from the tree name the table's schema and add no `CASCADE` | `a_table_change_names_its_schema_and_cascades_nothing`, `postgres_runs_the_statements_the_tree_writes`, `mysql_runs_the_statements_the_tree_writes_in_the_table_s_own_database`, `sqlite_runs_the_statements_the_tree_writes` |
| They open the statement in the editor without running it, and are absent on read-only connections | by hand |
| Cancel statement stops only the statement the list showed | `postgres_cancels_only_the_statement_that_was_shown`, `mysql_cancels_only_the_statement_that_was_shown` |
| Terminate session ends only the session the list showed, never the one asking, and is refused on a read-only session | `postgres_terminates_the_chosen_session_and_no_other`, `mysql_terminates_the_chosen_session_and_no_other` |
| Both ask first, naming the session and the connection | by hand |
| The list shows who blocks whom | `postgres_lists_sessions_and_who_blocks_whom`, `mysql_lists_sessions_and_who_blocks_whom`, `mysql_names_who_holds_up_a_change_of_a_table` |
| An account that cannot see everything is told so | `postgres_says_when_other_sessions_statements_are_hidden`, `mysql_says_when_it_shows_only_your_own_sessions` |

## Compatible servers

MariaDB has its own choice and can also be reached through the MySQL choice. CockroachDB and TiDB have their own choices.

| Promise | Proof |
|---|---|
| A statement wrapped in another is judged by what it runs: MariaDB `SET STATEMENT … FOR` and `ANALYZE`, CockroachDB and TiDB `EXPLAIN ANALYZE`, TiDB `DESC ANALYZE` and `TRACE` | `mariadb_set_statement_cannot_skip_a_safe_run`, `mariadb_analyze_of_a_write_is_warned_and_stays_pending`, `mariadb_a_block_hidden_in_a_comment_is_not_a_read`, `cockroach_explain_analyze_is_judged_by_what_it_runs`, `tidb_desc_analyze_cannot_skip_a_safe_run` |
| A write inside the square brackets of a CockroachDB query is a write | `cockroach_a_write_inside_a_query_is_not_a_read` |
| A `SET` or `RESET` that reaches past the session is a write | `cockroach_cluster_settings_cannot_skip_a_safe_run`, `tidb_bindings_and_roles_are_not_session_settings`, `a_set_that_reaches_past_the_session_is_a_write` (`SET CONFIG`, by the text check only) |
| `SET DEFAULT ROLE`, which commits pending work on MySQL and MariaDB, never runs behind a Safe run or a pending change | `mysql_set_default_role_cannot_commit_behind_a_safe_run`, `mariadb_set_default_role_cannot_commit_behind_a_safe_run` |
| A comment that only TiDB runs, `/*T! … */`, is read as every TiDB would read it, whichever of the features it names that server knows. With more than six feature names in one text, it counts as destructive | `tidb_a_write_inside_a_tidb_comment_is_not_a_read`, `a_write_is_seen_whichever_tidb_features_a_server_knows`, `tidb_features_past_what_can_be_tried_count_as_destructive` |
| A comment a server skips ends where that server ends it, and code a comment uncovers is read in turn, so neither hides a write | `a_write_exposed_by_an_executable_comment_is_seen`, `mysql_a_write_exposed_by_an_executable_comment_is_not_a_read`, `mariadb_a_write_exposed_by_an_executable_comment_is_not_a_read` |
| MariaDB skips `/*!50700` to `/*!99999` comments, and they are read that way too | `a_version_comment_mariadb_ignores_is_read_as_mariadb_reads_it`, `mariadb_a_read_only_session_cannot_change_a_global` |
| A statement that may commit is refused while writes are waiting on MariaDB and TiDB | `mariadb_a_statement_that_commits_is_refused_while_writes_are_pending`, `tidb_a_statement_that_commits_is_refused_while_writes_are_pending` |
| A schema change on CockroachDB does not commit the changes waiting before it | `cockroach_ddl_never_commits_pending_writes`, `cockroach_no_setting_lets_a_schema_change_commit_pending_writes` |
| A CockroachDB statement that commits your transaction is shown as a commit | `cockroach_a_statement_that_commits_is_never_offered_a_rollback` |
| A statement CockroachDB already committed is not offered Rollback | `cockroach_a_finished_statement_is_never_offered_a_rollback` |
| A plain `SET` on TiDB cannot change a setting of the whole server | `tidb_a_session_setting_never_changes_the_server` |
| A read-only TiDB connection, where the server cannot refuse writes, accepts only statements that pass the text check | `tidb_read_only_refuses_every_write` |
| Locking reads and export keep working on a TiDB server that ignores such clauses | `tidb_reads_still_work_where_the_server_ignores_clauses` |
| A commit the server cannot confirm is reported as unknown | `a_commit_the_server_cannot_confirm_is_reported_as_unknown` |
| A MariaDB server opened through the MySQL choice is recognised as MariaDB | `a_mariadb_server_opens_under_a_mysql_connection` |
| `sql_mode=ORACLE`, under which Raica would misread statements, stays off on MariaDB | `mariadb_oracle_mode_stays_off` |
| `CREATE OR REPLACE` of a table, database, schema, or sequence asks first and never runs in a Safe run | `mariadb_replacing_a_table_needs_confirming`, `replacing_what_already_holds_rows_is_destructive` |
| Rows a plan reports are not counted as rows changed, on MySQL | `mysql_rows_run_through_explain_analyze_are_not_counted_from_the_plan` |
| Undo on MariaDB works again after a try that was rolled back | `mariadb_undo_puts_rows_back_after_a_try_that_was_rolled_back` |
| A PostgreSQL connection refuses a CockroachDB server, and the other way round | `a_postgres_connection_refuses_a_cockroach_server`, `a_cockroach_connection_refuses_a_postgres_server` |
| Writes on CockroachDB are tried in a Safe run before they are committed | `cockroach_tries_writes_before_committing_them`, `cockroach_saves_grid_edits_imports_and_exports` |
| A CockroachDB Safe run counts the rows each statement changed, and says when it cannot | `cockroach_counts_the_rows_a_safe_run_changed`, `cockroach_lists_the_cascades_and_triggers_it_cannot_count` |
| Exporting all rows inside your CockroachDB transaction keeps your pending changes usable, and a read-only transaction stays read-only | `cockroach_an_export_leaves_pending_writes_usable`, `cockroach_an_export_keeps_a_read_only_transaction_read_only` |
| A CockroachDB table with only a hidden `rowid` cannot be edited | `a_cockroach_hidden_rowid_is_not_editable` |
| AI tools and read-only connections refuse writes and `crdb_internal` functions on CockroachDB | `cockroach_answers_reads_and_refuses_every_write` |
| A MySQL or MariaDB connection refuses a TiDB server, and the other way round | `a_mysql_connection_refuses_a_tidb_server`, `a_tidb_connection_refuses_a_mysql_server` |
| Oracle runs only through the text check: one read statement, with PL/SQL, packages, `FOR UPDATE`, dblinks, sequences and `EXPLAIN PLAN` treated as writes | `oracle_read_only_text_check_accepts_one_select_or_with_only`, `oracle_never_reads_what_can_write_or_reach_outside`, `oracle_plsql_and_writes_are_never_reads` |
| Oracle is read-only for now: writes, editing, undo, import, sessions, explain, compare and AI tools are refused | `oracle_reads_and_refuses_writes`, `tools_cannot_run_queries_on_oracle` |
| MongoDB runs only through the text check: one JSON find or read-only aggregation, with `$where`, `$function`, `$accumulator`, `$eval`, `$out`, `$merge` and unknown stages rejected at every depth | `mongo_reads_accepts_one_find_or_read_pipeline`, `mongo_reads_rejects_raw_commands_arrays_and_writes`, `mongo_reads_checks_keys_at_every_depth`, `mongo_pipeline_reads_accepts_only_read_stages`, `mongo_filter_reads_accepts_empty_and_plain_objects_only` |
| MongoDB is read-only for now: writes, editing, undo, import, sessions, explain, compare and AI tools are refused | `mongo_reads_and_refuses_writes`, `tools_cannot_run_queries_on_mongo`, `refuses_unsafe_queries_and_unsupported_features` |
| Redis runs only through an allowlist of read commands, default-deny, with every command checked against the server's `COMMAND INFO` read-only flag | `redis_reads_accepts_only_allowlisted_single_commands`, `redis_reads_rejects_every_write_admin_and_multi_command_form`, `denies_dangerous_commands_even_if_readonly`, `rejects_write_admin_blocking_and_unknown_commands` |
| Redis is read-only for now: writes, editing, undo, import, sessions, explain, compare and AI tools are refused, and so is `SELECT` | `redis_reads_and_refuses_writes`, `tools_cannot_run_queries_on_redis`, `redis_reads_rejects_every_write_admin_and_multi_command_form` |
| Writes on TiDB are tried in a Safe run before they are committed | `tidb_tries_writes_before_committing_them`, `tidb_browses_edits_imports_and_exports` |
| TiDB `BATCH` statements, which commit as they go, ask first and never run in a Safe run | `tidb_batch_dml_needs_confirming`, `dml_split_into_transactions_of_its_own_is_destructive` |
| Stop on TiDB ends only your own statement | `tidb_cancel_stops_only_its_own_statement` |
| A system-versioned MariaDB table has no undo | `mariadb_a_system_versioned_table_is_not_undone` |
| Sessions waiting for a row lock on MariaDB are named, and what cannot be seen is said | `mariadb_names_who_blocks_whom` |
| On CockroachDB and TiDB the Safe run dialog says it cannot list the sessions waiting on you | `a_safe_run_says_when_waiting_sessions_cannot_be_listed` |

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

The Linux keyring is also tested against a real, private `gnome-keyring-daemon` with `./scripts/keyring-test.sh`. The macOS Keychain code has no automated test.

## AI tools

These apply to `raica mcp`. The guide is [Let AI tools read your database](guide/ai-tools.md).

| Promise | Proof |
|---|---|
| Only a connection you opened to AI tools can be used, and no password is returned | `only_connections_opened_to_ai_tools_can_be_used` |
| Writes are refused on every engine, including a second statement after `COMMIT;` or hidden in a comment, writing functions, data-modifying CTEs, `SELECT INTO`, MySQL executable comments, and SQLite `ATTACH` and `PRAGMA` | `postgres_answers_reads_and_refuses_every_write`, `mysql_answers_reads_and_refuses_every_write`, `sqlite_answers_reads_and_refuses_every_write` |
| Comments, escape strings and MySQL executable comments cannot hide a function or a file write from that check | `a_comment_the_server_does_not_see_hides_nothing`, `a_skipped_version_comment_ends_where_the_server_ends_it`, `a_postgres_escape_string_continued_on_the_next_line_hides_nothing`, `functions_that_change_the_server_behind_a_rollback_are_refused` |
| The text is checked before it reaches the server: one statement, a query, classified as a read, no row lock, no function known to act outside a transaction | `a_second_statement_is_refused_wherever_it_hides`, `only_query_statements_open_the_door`, `the_classifier_refuses_every_way_to_write_from_a_query`, `row_locks_are_refused`, `functions_that_outlive_a_rollback_are_refused_however_they_are_written` |
| Without that check, the server or SQLite still refuses a plain write and a second statement | `postgres_read_only_queries_cannot_write_even_without_the_classifier`, `mysql_read_only_queries_cannot_write_even_without_the_classifier`, `sqlite_read_only_queries_cannot_write_or_reach_other_files`, `postgres_read_only_queries_take_one_statement_only`, `mysql_read_only_queries_take_one_statement_only` |
| Rows, size of an answer, size of a value, and running time are limited | `rows_bytes_and_cells_are_capped`, `a_slow_statement_is_stopped_at_the_time_limit` |
| Large answers are not held in memory whole, and a statement SQLite cannot interrupt ends `raica mcp` after 45 seconds | `large_answers_do_not_grow_the_server`, `a_statement_that_cannot_be_interrupted_does_not_outlive_the_time_limit` |
| A request line over 1 MiB, or one that is not text, is refused and the server goes on | `a_line_too_long_or_not_text_is_refused_and_the_server_goes_on` |
| Listing and describing a SQLite file does not rewrite it | `looking_at_a_sqlite_file_does_not_rewrite_it` |
| A MySQL `FLOAT` is returned in full | `mysql_read_only_queries_show_floats_in_full` |
| No rows are returned when History cannot be written | `nothing_is_returned_when_history_cannot_be_written` |
| Opening a Production connection to AI tools is asked again when its server changes | `opening_production_to_ai_tools_is_asked_once_per_server` |
| A duplicate is not open to AI tools, nor is a connection you mark Production in the review of Local connections | `a_duplicate_keeps_the_settings_and_the_password_under_its_own_id`, `marking_a_connection_production_in_the_review_closes_it_to_ai_tools` |
| Enter does not confirm the Production question | by hand |

On MySQL and MariaDB a read-only transaction does not stop a procedure that commits on its own, `INTO OUTFILE`, or server administration statements. Only the check of the text stops those. MariaDB was checked by hand.

One PostgreSQL row can be up to 1 GB, and `raica mcp` holds such a row whole before it cuts the values, so a statement built to return one can make it use about 2 GB for that moment.

## What Raica cannot stop

**TiDB cannot enforce read-only.** Raica checks the text of each statement instead. Only an account without write permission stops every write.

**The connection type is your answer.** Safe run only happens on connections marked Prod. A port forward you set up yourself makes a remote server look like this computer, so Raica will not question marking it Local.

**Undo is narrow and compares values, not history.** Scripts with several statements and writes made outside a safe run have no undo. On MySQL, a new row whose key comes from a default other than `AUTO_INCREMENT`, or is stored differently from what was typed, has no undo. A row that someone changed and then set back to exactly what your statement had written looks untouched, and undo will restore it. Whatever the write set in motion elsewhere, such as replication consumers, caches or messages, is not taken back. A copy of a server answering at the same address with the same identity cannot be told from the original.

**Undo keeps production values on your disk.** The files are not encrypted. They are removed after 7 days while Raica is running, or the next time it starts.

**Reads are not held back.** A `SELECT` that calls a function which writes is classified as a read and runs straight away. Exporting all rows is stricter, because the server refuses the write inside its read-only transaction, except on MySQL while you have a transaction of your own open.

**A rollback does not undo everything.** PostgreSQL sequences and MySQL auto-increment counters keep their new values. Triggers, functions and procedures that reach outside the transaction (`dblink`, a request to another service, a table without transactions) have already acted. MySQL reports the last case and Raica shows it; the others are invisible.

**Row counts have limits.**

- MySQL counts only the statement's own rows, and for `UPDATE` the rows matched. Cascades and triggers are listed, not counted. Triggers are not listed if your account lacks the `TRIGGER` privilege.
- PostgreSQL gives no row count for `TRUNCATE` or `DROP`, and none at all when `track_counts` is off.
- SQLite writes to virtual tables are not counted.

**The list of waiting sessions can be incomplete.** CockroachDB and TiDB have none, and the dialog says so. MySQL sessions waiting for a metadata lock are not listed. PostgreSQL hides their SQL from accounts without `pg_read_all_stats`, and MySQL needs access to `performance_schema`.

**Raica reads SQL as text.** Its classification is careful but it is not the server's parser.

**AI tools are not contained by a permission system.** A function or view in your database can act outside a transaction under a name Raica does not know, and a tool reads everything the account can read.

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
