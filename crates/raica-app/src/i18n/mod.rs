mod english;
mod message;
mod vietnamese;

pub use message::Message;

use gpui::{App, Context, Global, Subscription, Window};
use raica_domain::{
    CertificateFault, Dialect, Environment, Error, ImportFault, ImportNote, Language, NoUndo,
    PasswordHome, Refusal, RowEffect, Skip, SkipReason, SslMode, Totals, Transport, Uncounted,
    UrlFault, sql::Hazard,
};
use raica_ui::{Labels, set_labels};

use crate::{
    connections::DraftError,
    export::Folder,
    format::{compact, grouped},
    grid::Lock,
    safety::Action,
};

pub trait Strings: Sync {
    fn language_name(&self) -> &'static str;
    fn thousands_separator(&self) -> char;
    fn decimal_separator(&self) -> char;
    fn date_time_format(&self) -> &'static str;

    fn number(&self, value: u64) -> String {
        grouped(value, self.thousands_separator())
    }

    fn compact_number(&self, value: u64) -> String {
        compact(value, self.decimal_separator())
    }

    fn duration(&self, elapsed: std::time::Duration) -> String {
        let millis = elapsed.as_millis() as u64;
        if millis < 1000 {
            format!("{millis} ms")
        } else {
            let tenths = millis / 100;
            format!(
                "{}{}{} s",
                self.number(tenths / 10),
                self.decimal_separator(),
                tenths % 10
            )
        }
    }

    fn app_name(&self) -> &'static str;
    fn command_help(&self) -> &'static str;
    fn unknown_argument(&self, argument: &str) -> String;
    fn ai_access_option(&self) -> &'static str;
    fn ai_access_note(&self) -> &'static str;
    fn ai_access_needs_saved_password(&self) -> &'static str;
    fn ai_access_prod_title(&self) -> &'static str;
    fn ai_access_prod_message(&self) -> &'static str;
    fn ai_access_allow(&self) -> &'static str;
    fn history_from_ai(&self) -> &'static str;
    fn error(&self, error: &Error) -> String;
    fn refusal(&self, refusal: &Refusal) -> String;
    fn no_undo(&self, reason: &NoUndo) -> String;

    fn settings_title(&self) -> &'static str;
    fn settings_hint(&self) -> &'static str;
    fn font(&self) -> &'static str;
    fn font_default(&self) -> &'static str;
    fn text_size(&self) -> &'static str;
    fn accent_colour(&self) -> &'static str;
    fn density(&self) -> &'static str;
    fn corners(&self) -> &'static str;
    fn tree_side(&self) -> &'static str;
    fn row_counts(&self) -> &'static str;
    fn line_spacing(&self) -> &'static str;
    fn tab_width(&self) -> &'static str;
    fn keyword_case(&self) -> &'static str;
    fn wrap_lines(&self) -> &'static str;
    fn line_numbers(&self) -> &'static str;
    fn suggest_while_typing(&self) -> &'static str;
    fn row_density(&self) -> &'static str;
    fn grid_lines(&self) -> &'static str;
    fn striped_rows(&self) -> &'static str;
    fn null_text(&self) -> &'static str;
    fn rows_per_load(&self) -> &'static str;
    fn show_status_bar(&self) -> &'static str;
    fn status_bar_note(&self) -> &'static str;
    fn reopen_tabs(&self) -> &'static str;
    fn restore_section(&self) -> &'static str;
    fn restore_all(&self) -> &'static str;
    fn formatted_value_note(&self) -> &'static str;
    fn settings_sections(&self) -> [&'static str; 5];
    fn densities(&self) -> [&'static str; 2];
    fn tree_sides(&self) -> [&'static str; 2];
    fn line_spacings(&self) -> [&'static str; 3];
    fn keyword_cases(&self) -> [&'static str; 3];
    fn grid_fonts(&self) -> [&'static str; 2];
    fn grid_line_choices(&self) -> [&'static str; 3];
    fn cancel(&self) -> &'static str;
    fn close(&self) -> &'static str;
    fn save(&self) -> &'static str;
    fn cancelled(&self) -> &'static str;
    fn loading(&self) -> &'static str;
    fn connecting(&self) -> &'static str;
    fn retry(&self) -> &'static str;
    fn read_only_tag(&self) -> &'static str;
    fn new_connection(&self) -> &'static str;
    fn new_sql_tab(&self) -> &'static str;
    fn new_query_tab(&self) -> &'static str;

    fn cut(&self) -> &'static str;
    fn copy(&self) -> &'static str;
    fn paste(&self) -> &'static str;
    fn select_all(&self) -> &'static str;

    fn language(&self) -> &'static str;
    fn restore_failed(&self, error: &Error) -> String;
    fn close_dirty_tab_title(&self) -> &'static str;
    fn close_dirty_tab_message(&self, rows: u64) -> String;
    fn close_and_discard(&self) -> &'static str;
    fn delete_connection_title(&self) -> &'static str;
    fn delete_connection_message(&self, name: &str) -> String;
    fn delete(&self) -> &'static str;
    fn delete_connection_closes(&self, tabs: u64, rows: u64, scripts: u64) -> String;
    fn quit_title(&self) -> &'static str;
    fn quit_message(&self, rows: u64, tabs: u64) -> String;
    fn discard_and_quit(&self) -> &'static str;
    fn statement_history(&self) -> &'static str;
    fn no_connection_selected(&self) -> &'static str;
    fn connected(&self) -> &'static str;
    fn not_connected(&self) -> &'static str;

    fn filter_objects(&self) -> &'static str;
    fn no_connections(&self) -> &'static str;
    fn connect(&self) -> &'static str;
    fn disconnect(&self) -> &'static str;
    fn edit_connection_item(&self) -> &'static str;
    fn delete_connection_item(&self) -> &'static str;
    fn copy_name(&self) -> &'static str;
    fn open_data(&self) -> &'static str;
    fn run_hint(&self) -> &'static str;
    fn run_script_hint(&self) -> &'static str;
    fn running(&self) -> &'static str;
    fn previous_still_running(&self) -> &'static str;
    fn nothing_to_run(&self) -> &'static str;
    fn format_refused(&self) -> &'static str;
    fn only_reads_load_more(&self) -> &'static str;
    fn rows_affected(&self, rows: u64) -> String;
    fn rows(&self, rows: u64) -> String;
    fn export_csv(&self) -> &'static str;
    fn export_json(&self) -> &'static str;
    fn export_markdown(&self) -> &'static str;
    fn result_file_stem(&self) -> &'static str;
    fn completion_table(&self) -> &'static str;

    fn where_placeholder(&self) -> &'static str;
    fn json_filter_placeholder(&self) -> &'static str;
    fn data(&self) -> &'static str;
    fn refresh(&self) -> &'static str;
    fn add_row(&self) -> &'static str;
    fn delete_row(&self) -> &'static str;
    fn discard_changes(&self) -> &'static str;
    fn view_sql(&self) -> &'static str;
    fn script(&self) -> &'static str;
    fn order(&self) -> &'static str;
    fn value_panel(&self) -> &'static str;
    fn save_count(&self, pending: u64) -> String;
    fn discard_title(&self) -> &'static str;
    fn discard_message(&self, rows: u64) -> String;
    fn save_connection_lost(&self, detail: &str) -> String;
    fn save_rejected(&self, detail: &str) -> String;
    fn no_changes(&self) -> &'static str;
    fn still_saving(&self) -> &'static str;
    fn cut_title(&self) -> &'static str;
    fn cut_message(&self, word: &str) -> String;
    fn run_cut(&self) -> &'static str;
    fn save_and_disconnect(&self) -> &'static str;
    fn sql_preview_title(&self) -> &'static str;
    fn rows_saved(&self, rows: u64) -> String;
    fn lock(&self, lock: &Lock) -> String;
    fn select_first(&self) -> &'static str;
    fn default_value(&self) -> &'static str;
    fn bytes(&self, length: u64) -> String;
    fn copy_row(&self) -> &'static str;
    fn edit_cell(&self) -> &'static str;
    fn set_null(&self) -> &'static str;
    fn revert_row(&self) -> &'static str;
    fn view_value(&self) -> &'static str;
    fn filter_by_value(&self) -> &'static str;
    fn value_is_null(&self) -> &'static str;
    fn apply(&self) -> &'static str;

    fn column(&self) -> &'static str;
    fn column_type(&self) -> &'static str;
    fn primary_key(&self) -> &'static str;
    fn nullable(&self) -> &'static str;
    fn column_default(&self) -> &'static str;
    fn yes(&self) -> &'static str;
    fn references(&self) -> &'static str;
    fn referenced_columns(&self) -> &'static str;
    fn no_ddl(&self) -> &'static str;

    fn history_filter(&self) -> &'static str;
    fn no_history(&self) -> &'static str;
    fn deleted_connection(&self) -> &'static str;
    fn history_cancelled(&self) -> &'static str;
    fn history_rolled_back(&self) -> &'static str;
    fn history_failed(&self) -> &'static str;

    fn copy_sql(&self) -> &'static str;
    fn more_statements(&self, count: u64) -> String;
    fn more_messages(&self, count: u64) -> String;
    fn parameters_title(&self) -> &'static str;
    fn parameter_text(&self) -> &'static str;
    fn parameter_raw(&self) -> &'static str;
    fn parameters_run(&self) -> &'static str;
    fn parameters_explain(&self) -> &'static str;

    fn destructive_title(&self) -> &'static str;
    fn destructive_prod_title(&self) -> &'static str;
    fn write_prod_title(&self) -> &'static str;
    fn writes_to_prod(&self, statements: u64) -> String;
    fn hazard(&self, hazard: &Hazard) -> String;
    fn action(&self, action: Action<'_>) -> String;
    fn write_to_prod(&self) -> &'static str;
    fn run_destructive(&self, statements: u64) -> String;

    fn exported(&self, rows: u64, path: &str) -> String;
    fn export_failed(&self, path: &str, reason: &str) -> String;
    fn folder(&self, folder: Folder) -> &'static str;
    fn export_partial(&self, rows: u64) -> String;
    fn export_all(&self, rows: u64) -> String;
    fn export_title(&self, format: &str) -> String;
    fn choose_folder(&self) -> &'static str;
    fn save_file(&self) -> &'static str;
    fn overwrite(&self) -> &'static str;
    fn file_exists(&self) -> &'static str;
    fn export_unsaved(&self, count: u64) -> String;
    fn no_folder_picker(&self) -> &'static str;

    fn edit_connection_title(&self) -> &'static str;
    fn name_placeholder(&self) -> &'static str;
    fn default_port_placeholder(&self) -> &'static str;
    fn database_placeholder(&self) -> &'static str;
    fn sqlite_path_placeholder(&self) -> &'static str;
    fn stored_password_unreadable(&self, detail: &str) -> String;
    fn testing_connection(&self) -> &'static str;
    fn connection_succeeded(&self) -> &'static str;
    fn saving(&self) -> &'static str;
    fn no_file_picker(&self) -> &'static str;
    fn database_kind(&self) -> &'static str;
    fn connection_name(&self) -> &'static str;
    fn password(&self) -> &'static str;
    fn ask_every_time(&self) -> &'static str;
    fn password_not_saved(&self) -> &'static str;
    fn password_home(&self, home: PasswordHome) -> &'static str;
    fn password_asked_every_time(&self) -> &'static str;
    fn environment_placeholder(&self) -> &'static str;
    fn local_remote_title(&self) -> &'static str;
    fn local_remote_message(&self, host: &str) -> String;
    fn keep_local(&self) -> &'static str;
    fn review_title(&self) -> &'static str;
    fn review_message(&self) -> &'static str;
    fn review_keep(&self) -> &'static str;
    fn database_file(&self) -> &'static str;
    fn choose_file(&self) -> &'static str;
    fn environment(&self) -> &'static str;
    fn read_only_by_text(&self) -> &'static str;
    fn read_only_option(&self) -> &'static str;
    fn read_only_option_by_text(&self) -> &'static str;
    fn test_connection(&self) -> &'static str;
    fn cancel_test(&self) -> &'static str;
    fn finish(&self) -> &'static str;
    fn main_tab(&self) -> &'static str;
    fn driver_properties(&self) -> &'static str;
    fn use_tunnel(&self) -> &'static str;
    fn ssh_user(&self) -> &'static str;
    fn ssh_key(&self) -> &'static str;
    fn ssh_default(&self) -> &'static str;
    fn ssh_note(&self) -> &'static str;
    fn through_ssh(&self, host: &str) -> String;
    fn tunnelled_local_message(&self, ssh_host: &str) -> String;
    fn test_tunnel(&self) -> &'static str;
    fn testing_tunnel(&self) -> &'static str;
    fn tunnel_succeeded(&self) -> &'static str;
    fn tunnel_failed_title(&self) -> &'static str;
    fn copy_command(&self) -> &'static str;
    fn paste_url(&self) -> &'static str;
    fn url_applied(&self) -> &'static str;
    fn url_not_applied(&self, parameters: &str) -> String;
    fn url_fault(&self, fault: &UrlFault) -> String;
    fn duplicate(&self) -> &'static str;
    fn duplicate_of(&self, name: &str) -> String;
    fn csv_import(&self) -> &'static str;
    fn csv_title(&self) -> &'static str;
    fn csv_into(&self, table: &str) -> String;
    fn csv_file(&self) -> &'static str;
    fn csv_delimiter(&self) -> &'static str;
    fn csv_tab(&self) -> &'static str;
    fn csv_header(&self) -> &'static str;
    fn csv_null(&self) -> &'static str;
    fn csv_empty_value(&self) -> &'static str;
    fn csv_column(&self, number: u64) -> String;
    fn csv_skip(&self) -> &'static str;
    fn csv_file_column(&self) -> &'static str;
    fn csv_first_value(&self) -> &'static str;
    fn csv_table_column(&self) -> &'static str;
    fn csv_preview(&self, rows: u64) -> String;
    fn csv_empty(&self) -> &'static str;
    fn csv_no_columns(&self) -> &'static str;
    fn csv_guarded_title(&self, environment: &str) -> String;
    fn csv_guarded_message(&self, file: &str, table: &str) -> String;
    fn csv_import_to(&self, environment: &str) -> String;
    fn csv_importing(&self, rows: u64) -> String;
    fn csv_imported(&self, rows: u64) -> String;
    fn csv_failed(&self, detail: &str) -> String;
    fn csv_unknown(&self, detail: &str) -> String;
    fn import_connections(&self) -> &'static str;
    fn import_short(&self) -> &'static str;
    fn import_count(&self, count: usize) -> String;
    fn import_reading(&self) -> &'static str;
    fn import_no_dbeaver(&self) -> &'static str;
    fn import_no_pgpass(&self) -> &'static str;
    fn import_nothing(&self) -> &'static str;
    fn import_unreadable(&self, file: &str, detail: &str) -> String;
    fn import_fault(&self, file: &str, fault: &ImportFault) -> String;
    fn import_note(&self, note: &ImportNote) -> String;
    fn import_skipped(&self, name: &str, reason: &SkipReason) -> String;
    fn import_already_saved(&self) -> &'static str;
    fn import_user(&self) -> &'static str;
    fn import_passwords(&self) -> &'static str;
    fn import_dbeaver_passwords(&self) -> &'static str;
    fn import_untyped(&self, count: usize) -> String;
    fn import_local_message(&self, names: &str) -> String;
    fn environment_name(&self, environment: Environment) -> &'static str;
    fn draft_error(&self, error: DraftError) -> &'static str;
    fn transport(&self, transport: Transport) -> &'static str;
    fn ssl_outcome(&self, mode: SslMode) -> &'static str;
    fn certificate_fault(&self, fault: &CertificateFault) -> String;
    fn identity_not_verified(&self) -> &'static str;
    fn connection_not_encrypted(&self) -> &'static str;
    fn ca_file(&self) -> &'static str;
    fn ca_file_required(&self) -> &'static str;
    fn ca_file_optional(&self) -> &'static str;
    fn undo(&self) -> &'static str;
    fn redo(&self) -> &'static str;
    fn minimize(&self) -> &'static str;
    fn maximize(&self) -> &'static str;
    fn restore(&self) -> &'static str;
    fn pin(&self) -> &'static str;
    fn unpin(&self) -> &'static str;
    fn open_tabs(&self) -> &'static str;
    fn show_password(&self) -> &'static str;
    fn hide_password(&self) -> &'static str;
    fn clear(&self) -> &'static str;
    fn auto_commit(&self) -> &'static str;
    fn manual_commit(&self) -> &'static str;
    fn back(&self) -> &'static str;
    fn forward(&self) -> &'static str;
    fn clear_filter(&self) -> &'static str;
    fn remove_filter(&self) -> &'static str;
    fn columns_folder(&self) -> &'static str;
    fn keys_folder(&self) -> &'static str;
    fn foreign_keys_folder(&self) -> &'static str;
    fn indexes_folder(&self) -> &'static str;
    fn databases_folder(&self) -> &'static str;
    fn schemas_folder(&self) -> &'static str;
    fn tables_folder(&self) -> &'static str;
    fn views_folder(&self) -> &'static str;
    fn materialized_folder(&self) -> &'static str;
    fn commit_hint(&self) -> &'static str;
    fn rollback_hint(&self) -> &'static str;
    fn copied(&self) -> &'static str;
    fn copy_as(&self) -> &'static str;
    fn copy_full_name(&self) -> &'static str;
    fn definition(&self) -> &'static str;
    fn duplicate_row(&self) -> &'static str;
    fn estimated_rows(&self) -> &'static str;
    fn export_data(&self) -> &'static str;
    fn filter_history(&self) -> &'static str;
    fn first_row(&self) -> &'static str;
    fn next_page(&self) -> &'static str;
    fn last_row(&self) -> &'static str;
    fn last_loaded_row(&self) -> &'static str;
    fn generate_sql(&self) -> &'static str;
    fn go_to_referenced(&self) -> &'static str;
    fn go_to_referenced_new_tab(&self) -> &'static str;
    fn referencing_tables(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn new_connection_hint(&self) -> &'static str;
    fn new_sql_hint(&self) -> &'static str;
    fn open_object(&self) -> &'static str;
    fn open_script(&self) -> &'static str;
    fn recent_script(&self) -> &'static str;
    fn properties(&self) -> &'static str;
    fn read_only_on(&self) -> &'static str;
    fn read_only_off(&self) -> &'static str;
    fn revert_cell(&self) -> &'static str;
    fn row_count(&self) -> &'static str;
    fn run_new_tab_hint(&self) -> &'static str;
    fn schema_placeholder(&self) -> &'static str;
    fn show_all_databases(&self) -> &'static str;
    fn sort_ascending(&self) -> &'static str;
    fn sort_descending(&self) -> &'static str;
    fn sort_none(&self) -> &'static str;
    fn sql_editor(&self) -> &'static str;
    fn query_console(&self) -> &'static str;
    fn table(&self) -> &'static str;
    fn transaction_failed(&self) -> &'static str;
    fn transaction_open(&self) -> &'static str;
    fn transaction_unknown(&self) -> &'static str;
    fn unique(&self) -> &'static str;
    fn value(&self) -> &'static str;
    fn view_object(&self) -> &'static str;
    fn rename_table(&self) -> &'static str;
    fn truncate_table(&self) -> &'static str;
    fn drop_table(&self) -> &'static str;
    fn sessions_and_locks(&self) -> &'static str;
    fn session_columns(&self) -> [&'static str; 9];
    fn cancel_statement(&self) -> &'static str;
    fn terminate_session(&self) -> &'static str;
    fn session_count(&self, sessions: u64) -> String;
    fn sessions_blocked(&self, sessions: u64) -> String;
    fn cancel_statement_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String;
    fn terminate_session_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String;
    fn cancel_sent(&self, session: u64) -> String;
    fn terminate_sent(&self, session: u64) -> String;
    fn sessions_read_only(&self) -> &'static str;
    fn sessions_others_hidden(&self, dialect: Dialect) -> &'static str;
    fn sessions_blockers_unknown(&self, reason: &str) -> String;
    fn sessions_this_list(&self) -> &'static str;
    fn lock_holder_without_session(&self) -> &'static str;
    fn sessions_stopped(&self) -> &'static str;
    fn caret(&self, line: u64, column: u64, statement: u64, total: u64) -> String;
    fn fetched(&self, rows: u64) -> String;
    fn fetched_more(&self, rows: u64) -> String;
    fn total_rows(&self, rows: u64) -> String;
    fn result_title(&self, index: u64) -> String;
    fn uncommitted(&self, writes: u64) -> String;
    fn uncommitted_lost(&self, writes: u64) -> String;
    fn transaction_lost(&self, writes: u64) -> String;
    fn save_guarded_title(&self, environment: &str) -> String;
    fn save_guarded_message(&self, rows: u64, table: &str) -> String;
    fn save_to(&self, environment: &str) -> String;

    fn safe_run(&self) -> &'static str;
    fn stop(&self) -> &'static str;
    fn safe_run_title(&self, environment: &str) -> String;
    fn rows_changed(&self, table: &str, effect: RowEffect, rows: u64) -> String;
    fn no_rows_changed(&self) -> &'static str;
    fn counts_not_reported(&self) -> &'static str;
    fn uncounted(&self, uncounted: &Uncounted) -> String;
    fn sessions_waiting(&self, sessions: u64) -> String;
    fn waiting_unknown(&self, engine: &str) -> String;
    fn rolls_back_in(&self, seconds: u64) -> String;
    fn undo_button(&self) -> &'static str;
    fn undo_ready(&self, days: u64) -> String;
    fn undo_refused(&self, reason: &NoUndo) -> String;
    fn undo_not_saved(&self, error: &Error) -> String;
    fn undo_restores(&self, rows: u64) -> String;
    fn undo_skipped(&self, rows: u64) -> String;
    fn skipped_row(&self, key: &str, why: Skip) -> String;
    fn more_rows(&self, rows: u64) -> String;
    fn undo_preparing(&self) -> &'static str;
    fn undo_gone(&self) -> &'static str;
    fn undo_nothing(&self) -> &'static str;
    fn undo_failed(&self) -> &'static str;
    fn safe_committed(&self) -> &'static str;
    fn safe_rolled_back(&self) -> &'static str;
    fn safe_expired(&self) -> &'static str;
    fn safe_partly(&self) -> &'static str;
    fn irreversible_title(&self) -> &'static str;
    fn irreversible_message(&self) -> &'static str;
    fn run_irreversible(&self) -> &'static str;
    fn pending_rows(&self, rows: u64, held: &str) -> String;
    fn rolls_back_when_idle(&self, left: &str) -> String;
    fn idle_warning(&self, connection: &str) -> String;
    fn idle_rolled_back(&self, connection: &str, rows: u64) -> String;

    fn export_fetched(&self, rows: u64) -> String;
    fn export_every(&self) -> &'static str;
    fn export_rerun(&self) -> &'static str;
    fn export_prod_title(&self, environment: &str) -> String;
    fn export_prod_message(&self) -> &'static str;
    fn export_run(&self) -> &'static str;
    fn exporting_title(&self) -> &'static str;
    fn rows_written(&self, rows: u64) -> String;
    fn export_cancelled(&self) -> &'static str;

    fn repeated_column(&self, name: &str) -> String;

    fn repeated_column_short(&self, name: &str) -> String;

    fn find(&self) -> &'static str;
    fn replace_with(&self) -> &'static str;
    fn replace(&self) -> &'static str;
    fn replace_all(&self) -> &'static str;
    fn replaced(&self) -> &'static str;
    fn match_case(&self) -> &'static str;
    fn whole_word(&self) -> &'static str;
    fn previous_match(&self) -> &'static str;
    fn next_match(&self) -> &'static str;
    fn no_results(&self) -> &'static str;

    fn format_json(&self) -> &'static str;
    fn save_to_file(&self) -> &'static str;
    fn save_value_title(&self) -> &'static str;
    fn saved_to(&self, path: &str) -> String;

    fn find_in_rows(&self) -> &'static str;
    fn searching_rows(&self, rows: u64) -> String;
    fn no_match_in_rows(&self, rows: u64) -> String;
    fn match_in_rows(&self, at: u64, count: u64, rows: u64) -> String;

    fn rename(&self) -> &'static str;
    fn rename_script(&self) -> &'static str;
    fn delete_script(&self) -> &'static str;
    fn delete_script_message(&self, name: &str) -> String;
    fn delete_script_keeps_file(&self, path: &str) -> String;
    fn open_sql_file(&self) -> &'static str;
    fn open_file(&self) -> &'static str;
    fn save_script_as(&self) -> &'static str;
    fn file_changed_title(&self) -> &'static str;
    fn file_changed_message(&self, path: &str) -> String;
    fn file_too_large(&self, path: &str) -> String;
    fn file_not_text(&self, path: &str) -> String;
    fn file_unreadable(&self, path: &str, error: &str) -> String;
    fn file_unwritable(&self, path: &str, error: &str) -> String;

    fn theme(&self) -> &'static str;
    fn theme_system(&self) -> &'static str;
    fn theme_light(&self) -> &'static str;
    fn theme_dark(&self) -> &'static str;

    fn help(&self) -> &'static str;
    fn check_for_updates(&self) -> &'static str;
    fn copy_diagnostics(&self) -> &'static str;
    fn diagnostics_copied(&self) -> &'static str;

    fn totals(&self, totals: &Totals) -> String;

    fn reopen_closed_tab(&self) -> &'static str;

    fn explain_hint(&self) -> &'static str;
    fn nothing_to_explain(&self) -> &'static str;
    fn plan_title(&self) -> &'static str;

    fn functions_folder(&self) -> &'static str;
    fn sequences_folder(&self) -> &'static str;
    fn triggers_folder(&self) -> &'static str;
    fn types_folder(&self) -> &'static str;
    fn view_definition(&self) -> &'static str;
    fn no_definition(&self) -> &'static str;

    fn deep_skip(&self, skip: u64) -> String;

    fn document(&self) -> &'static str;
}

pub fn strings(language: Language) -> &'static dyn Strings {
    match language {
        Language::English => &english::English,
        Language::Vietnamese => &vietnamese::Vietnamese,
    }
}

struct Active(Language);

impl Global for Active {}

pub fn language(cx: &App) -> Language {
    cx.try_global::<Active>()
        .map(|active| active.0)
        .unwrap_or_default()
}

pub fn tr(cx: &App) -> &'static dyn Strings {
    strings(language(cx))
}

pub fn apply(language: Language, cx: &mut App) {
    let texts = strings(language);
    set_labels(
        Labels {
            cut: texts.cut().into(),
            copy: texts.copy().into(),
            paste: texts.paste().into(),
            select_all: texts.select_all().into(),
            undo: texts.undo().into(),
            redo: texts.redo().into(),
            close: texts.close().into(),
            minimize: texts.minimize().into(),
            maximize: texts.maximize().into(),
            restore: texts.restore().into(),
            pin: texts.pin().into(),
            unpin: texts.unpin().into(),
            open_tabs: texts.open_tabs().into(),
            show_password: texts.show_password().into(),
            hide_password: texts.hide_password().into(),
            clear: texts.clear().into(),
            find: texts.find().into(),
            replace_with: texts.replace_with().into(),
            replace: texts.replace().into(),
            replace_all: texts.replace_all().into(),
            replaced: texts.replaced().into(),
            match_case: texts.match_case().into(),
            whole_word: texts.whole_word().into(),
            previous_match: texts.previous_match().into(),
            next_match: texts.next_match().into(),
            no_results: texts.no_results().into(),
        },
        cx,
    );
    cx.set_global(Active(language));
    cx.refresh_windows();
}

pub fn follow<T: 'static>(
    window: &mut Window,
    cx: &mut Context<T>,
    on_change: impl FnMut(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> Subscription {
    cx.observe_global_in::<Active>(window, on_change)
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::strings;

    #[test]
    fn counts_follow_the_rules_of_each_language() {
        let english = strings(Language::English);
        assert_eq!(english.rows(1), "1 row");
        assert_eq!(english.rows(100_000), "100,000 rows");
        assert_eq!(english.compact_number(4_200), "4.2k");

        let vietnamese = strings(Language::Vietnamese);
        assert_eq!(vietnamese.compact_number(4_200), "4,2k");
        assert!(vietnamese.rows(100_000).starts_with("100.000 "));
    }

    #[test]
    fn deleting_a_connection_names_only_what_is_lost() {
        let message = strings(Language::English).delete_connection_closes(0, 0, 3);

        assert_eq!(message, "This also deletes 3 saved SQL scripts.");
    }
}
