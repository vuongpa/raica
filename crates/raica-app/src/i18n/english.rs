use raica_domain::{
    CertificateFault, Dialect, Environment, Error, ImportFault, ImportNote, NoUndo, PasswordHome,
    Refusal, RowEffect, Skip, SkipReason, SshFault, SslMode, Totals, Transport, Uncounted,
    UrlFault, sql::Hazard,
};

use super::Strings;
use crate::{connections::DraftError, export::Folder, grid::Lock, safety::Action};

pub struct English;

impl English {
    fn counted(&self, count: u64, one: &str, many: &str) -> String {
        let noun = if count == 1 { one } else { many };
        format!("{} {noun}", self.number(count))
    }
}

impl Strings for English {
    fn language_name(&self) -> &'static str {
        "English"
    }

    fn thousands_separator(&self) -> char {
        ','
    }

    fn decimal_separator(&self) -> char {
        '.'
    }

    fn date_time_format(&self) -> &'static str {
        "%d %b %H:%M:%S"
    }

    fn command_help(&self) -> &'static str {
        "Usage:
  raica              Open the window
  raica mcp          Read-only MCP server for AI tools, over stdin and stdout
  raica --version    Print the version
  raica --help       Print this help

`raica mcp` can only use connections with \"Let AI tools read\" turned on.
Guide: https://github.com/vuongpa/raica/blob/main/docs/guide/ai-tools.md"
    }

    fn unknown_argument(&self, argument: &str) -> String {
        format!("Unknown argument: {argument}\nRun raica --help to see what raica accepts.")
    }

    fn ai_access_option(&self) -> &'static str {
        "Let AI tools read"
    }

    fn ai_access_note(&self) -> &'static str {
        "Tools using raica mcp can query it. What they read is sent to the AI tool."
    }

    fn ai_access_needs_saved_password(&self) -> &'static str {
        "AI tools cannot use a connection that asks for its password every time."
    }

    fn ai_access_prod_title(&self) -> &'static str {
        "Let AI tools read Production?"
    }

    fn ai_access_prod_message(&self) -> &'static str {
        "AI tools will be able to query this Production database. The data they read is sent to the AI tool and to whoever runs it. A database account that can only read is the reliable protection."
    }

    fn ai_access_allow(&self) -> &'static str {
        "Let AI tools read"
    }

    fn history_from_ai(&self) -> &'static str {
        "run by AI"
    }

    fn app_name(&self) -> &'static str {
        "Raica"
    }

    fn error(&self, error: &Error) -> String {
        error.to_string()
    }

    fn refusal(&self, refusal: &Refusal) -> String {
        refusal.to_string()
    }

    fn no_undo(&self, reason: &NoUndo) -> String {
        reason.to_string()
    }

    fn settings_title(&self) -> &'static str {
        "Settings"
    }

    fn settings_hint(&self) -> &'static str {
        "Settings (Ctrl+,)"
    }

    fn font(&self) -> &'static str {
        "Font"
    }

    fn font_default(&self) -> &'static str {
        "Default"
    }

    fn text_size(&self) -> &'static str {
        "Text size"
    }

    fn accent_colour(&self) -> &'static str {
        "Accent colour"
    }

    fn density(&self) -> &'static str {
        "Density"
    }

    fn corners(&self) -> &'static str {
        "Corners"
    }

    fn tree_side(&self) -> &'static str {
        "Side"
    }

    fn row_counts(&self) -> &'static str {
        "Show estimated row counts"
    }

    fn line_spacing(&self) -> &'static str {
        "Line spacing"
    }

    fn tab_width(&self) -> &'static str {
        "Tab width"
    }

    fn keyword_case(&self) -> &'static str {
        "Format keywords"
    }

    fn wrap_lines(&self) -> &'static str {
        "Wrap long lines"
    }

    fn line_numbers(&self) -> &'static str {
        "Show line numbers"
    }

    fn suggest_while_typing(&self) -> &'static str {
        "Suggest while typing"
    }

    fn row_density(&self) -> &'static str {
        "Row density"
    }

    fn grid_lines(&self) -> &'static str {
        "Grid lines"
    }

    fn striped_rows(&self) -> &'static str {
        "Striped rows"
    }

    fn null_text(&self) -> &'static str {
        "Text for NULL"
    }

    fn rows_per_load(&self) -> &'static str {
        "Rows per load"
    }

    fn show_status_bar(&self) -> &'static str {
        "Show the status bar"
    }

    fn status_bar_note(&self) -> &'static str {
        "It still shows while a transaction is open."
    }

    fn reopen_tabs(&self) -> &'static str {
        "Reopen last tabs"
    }

    fn restore_section(&self) -> &'static str {
        "Restore defaults"
    }

    fn restore_all(&self) -> &'static str {
        "Restore all"
    }

    fn settings_sections(&self) -> [&'static str; 5] {
        [
            "Appearance",
            "Object tree",
            "SQL editor",
            "Data grid",
            "Window",
        ]
    }

    fn densities(&self) -> [&'static str; 2] {
        ["Compact", "Comfortable"]
    }

    fn tree_sides(&self) -> [&'static str; 2] {
        ["Left", "Right"]
    }

    fn line_spacings(&self) -> [&'static str; 3] {
        ["Tight", "Medium", "Loose"]
    }

    fn keyword_cases(&self) -> [&'static str; 3] {
        ["UPPER", "lower", "Keep"]
    }

    fn grid_fonts(&self) -> [&'static str; 2] {
        ["Interface", "Code"]
    }

    fn grid_line_choices(&self) -> [&'static str; 3] {
        ["Both", "Horizontal", "None"]
    }

    fn formatted_value_note(&self) -> &'static str {
        "Untick Format JSON to edit."
    }

    fn cancel(&self) -> &'static str {
        "Cancel"
    }

    fn close(&self) -> &'static str {
        "Close"
    }

    fn save(&self) -> &'static str {
        "Save"
    }

    fn cancelled(&self) -> &'static str {
        "Cancelled"
    }

    fn loading(&self) -> &'static str {
        "Loading…"
    }

    fn retry(&self) -> &'static str {
        "Retry"
    }

    fn connecting(&self) -> &'static str {
        "Connecting…"
    }

    fn read_only_tag(&self) -> &'static str {
        "read-only"
    }

    fn new_connection(&self) -> &'static str {
        "New connection"
    }

    fn new_sql_tab(&self) -> &'static str {
        "New SQL tab"
    }

    fn new_query_tab(&self) -> &'static str {
        "New query tab"
    }

    fn cut(&self) -> &'static str {
        "Cut"
    }

    fn copy(&self) -> &'static str {
        "Copy"
    }

    fn paste(&self) -> &'static str {
        "Paste"
    }

    fn select_all(&self) -> &'static str {
        "Select all"
    }

    fn language(&self) -> &'static str {
        "Language"
    }

    fn restore_failed(&self, error: &Error) -> String {
        format!("Could not reopen your tabs: {}", self.error(error))
    }

    fn close_dirty_tab_title(&self) -> &'static str {
        "Close tab with unsaved changes?"
    }

    fn close_dirty_tab_message(&self, rows: u64) -> String {
        format!(
            "{} will be discarded.",
            self.counted(rows, "changed row", "changed rows")
        )
    }

    fn close_and_discard(&self) -> &'static str {
        "Close and discard"
    }

    fn delete_connection_title(&self) -> &'static str {
        "Delete connection?"
    }

    fn delete_connection_message(&self, name: &str) -> String {
        format!(
            "The profile \"{name}\" and its saved password will be deleted. The database is not touched."
        )
    }

    fn delete(&self) -> &'static str {
        "Delete"
    }

    fn delete_connection_closes(&self, tabs: u64, rows: u64, scripts: u64) -> String {
        let mut effects = Vec::new();
        if tabs > 0 {
            effects.push(format!("closes {}", self.counted(tabs, "tab", "tabs")));
        }
        if rows > 0 {
            effects.push(format!(
                "discards {}",
                self.counted(rows, "unsaved row change", "unsaved row changes")
            ));
        }
        if scripts > 0 {
            effects.push(format!(
                "deletes {}",
                self.counted(scripts, "saved SQL script", "saved SQL scripts")
            ));
        }
        format!("This also {}.", effects.join(", "))
    }

    fn quit_title(&self) -> &'static str {
        "Quit with unsaved changes?"
    }

    fn quit_message(&self, rows: u64, tabs: u64) -> String {
        format!(
            "Unsaved: {} in {}. Quitting loses them.",
            self.counted(rows, "changed row", "changed rows"),
            self.counted(tabs, "tab", "tabs")
        )
    }

    fn discard_and_quit(&self) -> &'static str {
        "Discard and quit"
    }

    fn statement_history(&self) -> &'static str {
        "Statement history"
    }

    fn no_connection_selected(&self) -> &'static str {
        "No connection selected"
    }

    fn connected(&self) -> &'static str {
        "Connected"
    }

    fn not_connected(&self) -> &'static str {
        "Not connected"
    }

    fn filter_objects(&self) -> &'static str {
        "Filter objects"
    }

    fn no_connections(&self) -> &'static str {
        "No connections"
    }

    fn connect(&self) -> &'static str {
        "Connect"
    }

    fn disconnect(&self) -> &'static str {
        "Disconnect"
    }

    fn edit_connection_item(&self) -> &'static str {
        "Edit connection…"
    }

    fn delete_connection_item(&self) -> &'static str {
        "Delete connection…"
    }

    fn copy_name(&self) -> &'static str {
        "Copy name"
    }

    fn open_data(&self) -> &'static str {
        "Open data"
    }

    fn run_hint(&self) -> &'static str {
        "Ctrl+Enter: statement at the cursor, or the selection"
    }

    fn run_script_hint(&self) -> &'static str {
        "Alt+X: run every statement"
    }

    fn running(&self) -> &'static str {
        "Running…"
    }

    fn previous_still_running(&self) -> &'static str {
        "The previous run is still going, press Esc to cancel it"
    }

    fn format_refused(&self) -> &'static str {
        "Not formatted: the result would not have kept every token as it is"
    }

    fn nothing_to_run(&self) -> &'static str {
        "There is no statement to run"
    }

    fn only_reads_load_more(&self) -> &'static str {
        "Only read statements can load more rows"
    }

    fn rows_affected(&self, rows: u64) -> String {
        format!("Done: {} affected", self.counted(rows, "row", "rows"))
    }

    fn rows(&self, rows: u64) -> String {
        self.counted(rows, "row", "rows")
    }

    fn export_csv(&self) -> &'static str {
        "Export CSV"
    }

    fn export_json(&self) -> &'static str {
        "Export JSON"
    }

    fn export_markdown(&self) -> &'static str {
        "Export Markdown"
    }

    fn result_file_stem(&self) -> &'static str {
        "results"
    }

    fn completion_table(&self) -> &'static str {
        "table"
    }

    fn where_placeholder(&self) -> &'static str {
        "e.g. status = 'paid'  (Enter to filter)"
    }

    fn json_filter_placeholder(&self) -> &'static str {
        "JSON filter, e.g. {\"status\": \"paid\"}  (Enter to filter)"
    }

    fn data(&self) -> &'static str {
        "Data"
    }

    fn refresh(&self) -> &'static str {
        "Refresh"
    }

    fn add_row(&self) -> &'static str {
        "Add row"
    }

    fn delete_row(&self) -> &'static str {
        "Delete row"
    }

    fn discard_changes(&self) -> &'static str {
        "Discard changes"
    }

    fn order(&self) -> &'static str {
        "Order"
    }

    fn value_panel(&self) -> &'static str {
        "Panels"
    }

    fn script(&self) -> &'static str {
        "Script"
    }

    fn view_sql(&self) -> &'static str {
        "View SQL"
    }

    fn save_count(&self, pending: u64) -> String {
        format!("Save ({})", self.number(pending))
    }

    fn discard_title(&self) -> &'static str {
        "Discard unsaved changes?"
    }

    fn discard_message(&self, rows: u64) -> String {
        let verb = if rows == 1 { "has" } else { "have" };
        format!(
            "{} in this table {verb} not been saved.",
            self.counted(rows, "changed row", "changed rows")
        )
    }

    fn save_connection_lost(&self, detail: &str) -> String {
        format!("The connection dropped while saving, refresh to check the data: {detail}")
    }

    fn save_rejected(&self, detail: &str) -> String {
        format!("Not saved, nothing was written: {detail}")
    }

    fn no_changes(&self) -> &'static str {
        "There are no changes yet"
    }

    fn still_saving(&self) -> &'static str {
        "Still saving, wait until it finishes"
    }

    fn cut_title(&self) -> &'static str {
        "Statement cut at a blank line"
    }

    fn cut_message(&self, word: &str) -> String {
        format!(
            "The blank line ends the statement. The block starting with {word} will not be part of it."
        )
    }

    fn run_cut(&self) -> &'static str {
        "Run without it"
    }

    fn save_and_disconnect(&self) -> &'static str {
        "Save and disconnect"
    }

    fn sql_preview_title(&self) -> &'static str {
        "SQL that will run on save"
    }

    fn rows_saved(&self, rows: u64) -> String {
        format!("Saved {}", self.rows(rows))
    }

    fn lock(&self, lock: &Lock) -> String {
        match lock {
            Lock::GridResult => "This result is view-only".into(),
            Lock::QueryResult => "Query results are view-only, open the table to edit".into(),
            Lock::ReadOnlyConnection => self.error(&Error::ReadOnly),
            Lock::View => "Views are view-only and cannot be edited".into(),
            Lock::NoPrimaryKey => {
                "This table has no primary key: rows cannot be edited or deleted, only viewed and added"
                    .into()
            }
            Lock::BinaryKey => {
                "The primary key is binary data, so rows cannot be edited or deleted from the grid"
                    .into()
            }
            Lock::BinaryColumn(column) => {
                self.refusal(&Refusal::BinaryColumn(column.clone()))
            }
            Lock::BitColumn(column) => self.refusal(&Refusal::BitColumn(column.clone())),
            Lock::BinaryValue => "Binary data cannot be edited".into(),
            Lock::Engine => "Rows of this engine cannot be edited from the grid yet".into(),
            Lock::Busy => "Wait until saving or loading finishes".into(),
        }
    }

    fn select_first(&self) -> &'static str {
        "Select a cell or a row first"
    }

    fn default_value(&self) -> &'static str {
        "default"
    }

    fn bytes(&self, length: u64) -> String {
        format!("[{}]", self.counted(length, "byte", "bytes"))
    }

    fn copy_row(&self) -> &'static str {
        "Copy row"
    }

    fn edit_cell(&self) -> &'static str {
        "Edit cell"
    }

    fn set_null(&self) -> &'static str {
        "Set NULL"
    }

    fn revert_row(&self) -> &'static str {
        "Revert row changes"
    }

    fn filter_by_value(&self) -> &'static str {
        "Filter by this value"
    }

    fn view_value(&self) -> &'static str {
        "View value…"
    }

    fn value_is_null(&self) -> &'static str {
        "The value is NULL, it stays NULL unless you type something"
    }

    fn apply(&self) -> &'static str {
        "Apply"
    }

    fn column(&self) -> &'static str {
        "Column"
    }

    fn column_type(&self) -> &'static str {
        "Type"
    }

    fn primary_key(&self) -> &'static str {
        "Primary key"
    }

    fn nullable(&self) -> &'static str {
        "Nullable"
    }

    fn column_default(&self) -> &'static str {
        "Default"
    }

    fn yes(&self) -> &'static str {
        "yes"
    }

    fn references(&self) -> &'static str {
        "References"
    }

    fn referenced_columns(&self) -> &'static str {
        "Referenced columns"
    }

    fn no_ddl(&self) -> &'static str {
        "This database returns no DDL"
    }

    fn history_filter(&self) -> &'static str {
        "Filter by SQL text"
    }

    fn no_history(&self) -> &'static str {
        "No statements yet"
    }

    fn deleted_connection(&self) -> &'static str {
        "deleted connection"
    }

    fn history_cancelled(&self) -> &'static str {
        "cancelled"
    }

    fn history_rolled_back(&self) -> &'static str {
        "rolled back"
    }

    fn history_failed(&self) -> &'static str {
        "failed"
    }

    fn copy_sql(&self) -> &'static str {
        "Copy SQL"
    }

    fn more_statements(&self, count: u64) -> String {
        format!(
            "… and {}",
            self.counted(count, "more statement", "more statements")
        )
    }

    fn more_messages(&self, count: u64) -> String {
        format!(
            "… and {} not kept",
            self.counted(count, "more message", "more messages")
        )
    }

    fn parameters_title(&self) -> &'static str {
        "Parameter values"
    }

    fn parameter_text(&self) -> &'static str {
        "Text"
    }

    fn parameter_raw(&self) -> &'static str {
        "Raw"
    }

    fn parameters_run(&self) -> &'static str {
        "Run"
    }

    fn parameters_explain(&self) -> &'static str {
        "Explain"
    }

    fn destructive_title(&self) -> &'static str {
        "Destructive statement"
    }

    fn destructive_prod_title(&self) -> &'static str {
        "Destroy data on PROD?"
    }

    fn write_prod_title(&self) -> &'static str {
        "Run a write on PROD?"
    }

    fn writes_to_prod(&self, statements: u64) -> String {
        format!(
            "{} will write to the production database.",
            self.counted(statements, "statement", "statements")
        )
    }

    fn hazard(&self, hazard: &Hazard) -> String {
        match hazard {
            Hazard::DeleteAllRows(table) => {
                format!("DELETE without WHERE removes every row of {table}")
            }
            Hazard::UpdateAllRows(table) => {
                format!("UPDATE without WHERE changes every row of {table}")
            }
            Hazard::Truncate(table) => format!("TRUNCATE removes every row of {table}"),
            Hazard::Drop { kind, name } => format!("DROP {kind} removes {name} permanently"),
            Hazard::AlterDrop(table) => {
                format!("ALTER TABLE with DROP loses data of {table}")
            }
            Hazard::Other => "A statement deletes or overwrites data without a limit".into(),
        }
    }

    fn action(&self, action: Action<'_>) -> String {
        match action {
            Action::DeleteAll(table) => format!("Delete all of {table}"),
            Action::UpdateAll(table) => format!("Update all of {table}"),
            Action::Drop(name) => format!("Drop {name}"),
            Action::AlterStructure(table) => format!("Alter {table}"),
            Action::Unnamed => "Run destructive statement".into(),
        }
    }

    fn write_to_prod(&self) -> &'static str {
        "Write to prod"
    }

    fn run_destructive(&self, statements: u64) -> String {
        format!(
            "Run {}",
            self.counted(
                statements,
                "destructive statement",
                "destructive statements"
            )
        )
    }

    fn exported(&self, rows: u64, path: &str) -> String {
        format!("Exported {} to {path}", self.rows(rows))
    }

    fn export_failed(&self, path: &str, reason: &str) -> String {
        format!("Could not write {path}: {reason}")
    }

    fn folder(&self, folder: Folder) -> &'static str {
        match folder {
            Folder::Downloads => "Downloads",
            Folder::Documents => "Documents",
            Folder::Desktop => "Desktop",
            Folder::Home => "Home",
        }
    }

    fn export_partial(&self, rows: u64) -> String {
        format!(
            "Exports only the {} loaded so far, more rows are not loaded",
            self.rows(rows)
        )
    }

    fn export_all(&self, rows: u64) -> String {
        format!("Exports {}", self.rows(rows))
    }

    fn export_title(&self, format: &str) -> String {
        format!("Export to {format} file")
    }

    fn choose_folder(&self) -> &'static str {
        "Choose folder…"
    }

    fn save_file(&self) -> &'static str {
        "Save file"
    }

    fn overwrite(&self) -> &'static str {
        "Overwrite"
    }

    fn file_exists(&self) -> &'static str {
        "This file already exists. Saving replaces it."
    }

    fn export_unsaved(&self, count: u64) -> String {
        format!(
            "Not included because they are not saved: {}",
            self.counted(count, "change", "changes")
        )
    }

    fn no_folder_picker(&self) -> &'static str {
        "No system folder picker here, pick a folder button or edit the path"
    }

    fn edit_connection_title(&self) -> &'static str {
        "Edit connection"
    }

    fn name_placeholder(&self) -> &'static str {
        "Leave empty to use host/database"
    }

    fn default_port_placeholder(&self) -> &'static str {
        "default"
    }

    fn database_placeholder(&self) -> &'static str {
        "database name"
    }

    fn sqlite_path_placeholder(&self) -> &'static str {
        "/path/to/file.db"
    }

    fn ask_every_time(&self) -> &'static str {
        "Ask every time"
    }

    fn password_not_saved(&self) -> &'static str {
        "Not saved, you are asked when connecting"
    }

    fn password_home(&self, home: PasswordHome) -> &'static str {
        match home {
            PasswordHome::Keyring => "Saved in the system keyring",
            PasswordHome::File => "No keyring here, saved in a private file",
            PasswordHome::Unreachable => "Keyring not available, cannot save now",
        }
    }

    fn environment_placeholder(&self) -> &'static str {
        "Choose one"
    }

    fn local_remote_title(&self) -> &'static str {
        "Not this computer"
    }

    fn local_remote_message(&self, host: &str) -> String {
        format!(
            "{host} is another machine. Marked Local, writes to it get no warning and no protection."
        )
    }

    fn keep_local(&self) -> &'static str {
        "Keep as Local"
    }

    fn review_title(&self) -> &'static str {
        "Check your Local connections"
    }

    fn review_message(&self) -> &'static str {
        "These point at other machines but are marked Local, so writes to them get no protection."
    }

    fn review_keep(&self) -> &'static str {
        "Leave as they are"
    }

    fn password_asked_every_time(&self) -> &'static str {
        "The password of this connection is not saved"
    }

    fn stored_password_unreadable(&self, detail: &str) -> String {
        format!("Could not read the saved password: {detail}")
    }

    fn testing_connection(&self) -> &'static str {
        "Testing connection…"
    }

    fn connection_succeeded(&self) -> &'static str {
        "Connection succeeded"
    }

    fn saving(&self) -> &'static str {
        "Saving…"
    }

    fn no_file_picker(&self) -> &'static str {
        "No system file picker here, type the path"
    }

    fn database_kind(&self) -> &'static str {
        "Database type"
    }

    fn connection_name(&self) -> &'static str {
        "Connection name"
    }

    fn password(&self) -> &'static str {
        "Password"
    }

    fn database_file(&self) -> &'static str {
        "Database file"
    }

    fn choose_file(&self) -> &'static str {
        "Choose file…"
    }

    fn environment(&self) -> &'static str {
        "Connection type"
    }

    fn read_only_by_text(&self) -> &'static str {
        "The server cannot enforce read-only. Use an account without write permission."
    }
    fn read_only_option(&self) -> &'static str {
        "Read-only (blocks every write at session level)"
    }

    fn read_only_option_by_text(&self) -> &'static str {
        "Read-only (Raica checks each statement and refuses writes)"
    }

    fn test_connection(&self) -> &'static str {
        "Test connection"
    }

    fn cancel_test(&self) -> &'static str {
        "Cancel test"
    }

    fn finish(&self) -> &'static str {
        "Finish"
    }

    fn main_tab(&self) -> &'static str {
        "Main"
    }

    fn driver_properties(&self) -> &'static str {
        "Driver properties"
    }

    fn use_tunnel(&self) -> &'static str {
        "Connect through an SSH tunnel"
    }

    fn ssh_user(&self) -> &'static str {
        "SSH user"
    }

    fn ssh_key(&self) -> &'static str {
        "Key file"
    }

    fn ssh_default(&self) -> &'static str {
        "from ~/.ssh/config"
    }

    fn ssh_note(&self) -> &'static str {
        "Raica runs the system ssh, so ~/.ssh/config, ssh-agent and jump hosts apply. It never asks for a password or passphrase. Host and port on the Main page are as seen from the SSH machine."
    }

    fn through_ssh(&self, host: &str) -> String {
        format!("Through SSH {host}: host and port are as that machine sees them")
    }

    fn tunnelled_local_message(&self, ssh_host: &str) -> String {
        format!(
            "This goes through SSH to {ssh_host}, so it is not this computer. Marked Local, writes to it get no warning and no protection."
        )
    }

    fn test_tunnel(&self) -> &'static str {
        "Test tunnel"
    }

    fn testing_tunnel(&self) -> &'static str {
        "Opening the tunnel…"
    }

    fn tunnel_succeeded(&self) -> &'static str {
        "The tunnel works and the database port answers"
    }

    fn tunnel_failed_title(&self) -> &'static str {
        "SSH tunnel failed"
    }

    fn copy_command(&self) -> &'static str {
        "Copy command"
    }

    fn environment_name(&self, environment: Environment) -> &'static str {
        match environment {
            Environment::Local => "Local",
            Environment::Dev => "Development",
            Environment::Staging => "Staging",
            Environment::Prod => "Production",
        }
    }

    fn auto_commit(&self) -> &'static str {
        "Auto-commit"
    }

    fn manual_commit(&self) -> &'static str {
        "Manual commit"
    }

    fn back(&self) -> &'static str {
        "Back (Alt+Left)"
    }

    fn forward(&self) -> &'static str {
        "Forward (Alt+Right)"
    }

    fn clear_filter(&self) -> &'static str {
        "Remove filter and sorting"
    }

    fn remove_filter(&self) -> &'static str {
        "Remove filter"
    }

    fn columns_folder(&self) -> &'static str {
        "Columns"
    }

    fn keys_folder(&self) -> &'static str {
        "Keys"
    }

    fn foreign_keys_folder(&self) -> &'static str {
        "Foreign keys"
    }

    fn indexes_folder(&self) -> &'static str {
        "Indexes"
    }

    fn databases_folder(&self) -> &'static str {
        "Databases"
    }

    fn schemas_folder(&self) -> &'static str {
        "Schemas"
    }

    fn tables_folder(&self) -> &'static str {
        "Tables"
    }

    fn views_folder(&self) -> &'static str {
        "Views"
    }

    fn materialized_folder(&self) -> &'static str {
        "Materialized views"
    }

    fn commit_hint(&self) -> &'static str {
        "Commit the open transaction"
    }

    fn rollback_hint(&self) -> &'static str {
        "Roll back the open transaction"
    }

    fn copied(&self) -> &'static str {
        "Copied"
    }

    fn copy_as(&self) -> &'static str {
        "Copy as"
    }

    fn copy_full_name(&self) -> &'static str {
        "Copy full name"
    }

    fn definition(&self) -> &'static str {
        "Definition"
    }

    fn duplicate_row(&self) -> &'static str {
        "Duplicate row"
    }

    fn estimated_rows(&self) -> &'static str {
        "Estimated rows"
    }

    fn export_data(&self) -> &'static str {
        "Export"
    }

    fn filter_history(&self) -> &'static str {
        "Filter history"
    }

    fn first_row(&self) -> &'static str {
        "First row"
    }

    fn next_page(&self) -> &'static str {
        "Fetch next page"
    }

    fn last_row(&self) -> &'static str {
        "Fetch all and go to the last row"
    }

    fn last_loaded_row(&self) -> &'static str {
        "Go to the last loaded row"
    }

    fn generate_sql(&self) -> &'static str {
        "Generate SQL"
    }

    fn go_to_referenced(&self) -> &'static str {
        "Go to referenced row"
    }

    fn go_to_referenced_new_tab(&self) -> &'static str {
        "Open referenced row in a new tab"
    }

    fn referencing_tables(&self) -> &'static str {
        "Referencing tables"
    }

    fn name(&self) -> &'static str {
        "Name"
    }

    fn new_connection_hint(&self) -> &'static str {
        "New connection (Ctrl+Shift+N)"
    }

    fn new_sql_hint(&self) -> &'static str {
        "SQL editor (recent script)"
    }

    fn open_object(&self) -> &'static str {
        "Open database object"
    }

    fn open_script(&self) -> &'static str {
        "Open SQL script"
    }

    fn recent_script(&self) -> &'static str {
        "Recent SQL script"
    }

    fn properties(&self) -> &'static str {
        "Properties"
    }

    fn read_only_on(&self) -> &'static str {
        "Read-only, click to allow writes"
    }

    fn read_only_off(&self) -> &'static str {
        "Writable, click to make read-only"
    }

    fn revert_cell(&self) -> &'static str {
        "Revert cell"
    }

    fn row_count(&self) -> &'static str {
        "Row count"
    }

    fn run_new_tab_hint(&self) -> &'static str {
        "Ctrl+\\: run in a new result tab"
    }

    fn schema_placeholder(&self) -> &'static str {
        "Schema"
    }

    fn show_all_databases(&self) -> &'static str {
        "Show all databases"
    }

    fn sort_ascending(&self) -> &'static str {
        "Sort ascending"
    }

    fn sort_descending(&self) -> &'static str {
        "Sort descending"
    }

    fn sort_none(&self) -> &'static str {
        "Remove sorting"
    }

    fn sql_editor(&self) -> &'static str {
        "SQL editor"
    }

    fn query_console(&self) -> &'static str {
        "Query console"
    }

    fn table(&self) -> &'static str {
        "Table"
    }

    fn transaction_failed(&self) -> &'static str {
        "Transaction failed, roll back to continue"
    }

    fn transaction_open(&self) -> &'static str {
        "Transaction open"
    }

    fn transaction_unknown(&self) -> &'static str {
        "Commit result unknown, check the data, then roll back to continue"
    }

    fn unique(&self) -> &'static str {
        "Unique"
    }

    fn value(&self) -> &'static str {
        "Value"
    }

    fn view_object(&self) -> &'static str {
        "View object"
    }

    fn rename_table(&self) -> &'static str {
        "Rename…"
    }

    fn truncate_table(&self) -> &'static str {
        "Truncate…"
    }

    fn drop_table(&self) -> &'static str {
        "Drop…"
    }

    fn sessions_and_locks(&self) -> &'static str {
        "Sessions and locks"
    }

    fn session_columns(&self) -> [&'static str; 9] {
        [
            "Session",
            "User",
            "Database",
            "Client",
            "State",
            "Time",
            "Blocked by",
            "Blocks",
            "Statement",
        ]
    }

    fn cancel_statement(&self) -> &'static str {
        "Cancel statement"
    }

    fn terminate_session(&self) -> &'static str {
        "Terminate session"
    }

    fn session_count(&self, sessions: u64) -> String {
        self.counted(sessions, "session", "sessions")
    }

    fn sessions_blocked(&self, sessions: u64) -> String {
        format!(
            "{} waiting for a lock",
            self.counted(sessions, "session is", "sessions are")
        )
    }

    fn cancel_statement_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String {
        format!(
            "Cancel the statement of session {session} (user {user}, database {database}) \
             on {connection}? The session stays open."
        )
    }

    fn terminate_session_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String {
        format!(
            "Terminate session {session} (user {user}, database {database}) on {connection}? \
             It is disconnected and its open transaction is rolled back."
        )
    }

    fn cancel_sent(&self, session: u64) -> String {
        format!("Asked the server to cancel the statement of session {session}")
    }

    fn terminate_sent(&self, session: u64) -> String {
        format!("Asked the server to end session {session}")
    }

    fn sessions_read_only(&self) -> &'static str {
        "This connection is read-only, so no statement can be cancelled and no session ended."
    }

    fn sessions_others_hidden(&self, dialect: Dialect) -> &'static str {
        match dialect {
            Dialect::Mysql => {
                "This account lacks the PROCESS privilege and sees only its own sessions."
            }
            Dialect::Postgres | Dialect::Sqlite => {
                "This account is not a member of pg_read_all_stats, so the statements and states \
                 of other users are hidden."
            }
            Dialect::Oracle => {
                "Oracle hides the statements and states of other users from this account."
            }
            Dialect::Mongo | Dialect::Redis => {
                "This engine does not list sessions of other connections."
            }
        }
    }

    fn sessions_blockers_unknown(&self, reason: &str) -> String {
        format!("Who blocks whom could not be read: {reason}")
    }

    fn sessions_this_list(&self) -> &'static str {
        "(Raica, reading this list)"
    }

    fn lock_holder_without_session(&self) -> &'static str {
        "no session"
    }

    fn sessions_stopped(&self) -> &'static str {
        "Press Refresh to list the sessions."
    }

    fn caret(&self, line: u64, column: u64, statement: u64, total: u64) -> String {
        format!("Ln {line}, Col {column} · statement {statement} of {total}")
    }

    fn fetched(&self, rows: u64) -> String {
        format!("{} fetched", self.rows(rows))
    }

    fn fetched_more(&self, rows: u64) -> String {
        format!("{} fetched, more available", self.rows(rows))
    }

    fn total_rows(&self, rows: u64) -> String {
        format!("Total: {}", self.number(rows))
    }

    fn result_title(&self, index: u64) -> String {
        format!("Result {index}")
    }

    fn uncommitted(&self, writes: u64) -> String {
        format!("{} not committed", self.counted(writes, "write", "writes"))
    }

    fn uncommitted_lost(&self, writes: u64) -> String {
        format!(
            "The open transaction has {} not committed. They will be rolled back.",
            self.counted(writes, "write", "writes")
        )
    }

    fn transaction_lost(&self, writes: u64) -> String {
        format!(
            "The transaction with {} is no longer open. Check the data, then roll back.",
            self.counted(writes, "pending write", "pending writes")
        )
    }

    fn save_guarded_title(&self, environment: &str) -> String {
        format!("Save changes to {environment}?")
    }

    fn save_guarded_message(&self, rows: u64, table: &str) -> String {
        format!(
            "{} in {table} will be written.",
            self.counted(rows, "row change", "row changes")
        )
    }

    fn stop(&self) -> &'static str {
        "Stop"
    }

    fn safe_run(&self) -> &'static str {
        "Safe run"
    }

    fn safe_run_title(&self, environment: &str) -> String {
        format!("Safe run on {environment}: nothing is committed yet")
    }

    fn rows_changed(&self, table: &str, effect: RowEffect, rows: u64) -> String {
        let verb = match effect {
            RowEffect::Inserted => "inserted",
            RowEffect::Updated => "updated",
            RowEffect::Deleted => "deleted",
            RowEffect::Touched => "affected",
        };
        let table = if table.is_empty() {
            "Unknown table"
        } else {
            table
        };
        format!("{table}: {} {verb}", self.rows(rows))
    }

    fn no_rows_changed(&self) -> &'static str {
        "No rows were changed"
    }

    fn counts_not_reported(&self) -> &'static str {
        "The server reported no row counts per table"
    }

    fn uncounted(&self, uncounted: &Uncounted) -> String {
        match uncounted {
            Uncounted::ForeignKey {
                table,
                parent,
                rule,
            } => format!("Not counted: {table} also changes through {rule} from {parent}"),
            Uncounted::Trigger { name, table } => {
                format!("Not counted: trigger {name} on {table} may write more rows")
            }
            Uncounted::NotARowCount => {
                "Rows are not counted for a statement that answers with a result of its own, such \
                 as RETURNING, EXPLAIN ANALYZE, TRACE or a write inside a query"
                    .into()
            }
            Uncounted::StatisticsOff => {
                "track_counts is off on the server, rows per table cannot be counted".into()
            }
        }
    }

    fn sessions_waiting(&self, sessions: u64) -> String {
        format!(
            "{} waiting on you",
            self.counted(sessions, "session is", "sessions are")
        )
    }

    fn waiting_unknown(&self, engine: &str) -> String {
        format!(
            "{engine} cannot list the sessions waiting on you. Others may be blocked until you \
             decide"
        )
    }

    fn rolls_back_in(&self, seconds: u64) -> String {
        format!("Rolls back by itself in {seconds} s")
    }

    fn undo_button(&self) -> &'static str {
        "Undo"
    }

    fn undo_ready(&self, days: u64) -> String {
        format!(
            "After commit, History can undo this for {}. Rows changed again by then are left alone.",
            self.counted(days, "day", "days")
        )
    }

    fn undo_refused(&self, reason: &NoUndo) -> String {
        format!("Cannot be undone after commit: {}", self.no_undo(reason))
    }

    fn undo_not_saved(&self, error: &Error) -> String {
        format!(
            "Cannot be undone after commit, the old rows could not be saved: {}",
            self.error(error)
        )
    }

    fn undo_restores(&self, rows: u64) -> String {
        format!("Undoes the change to {}", self.rows(rows))
    }

    fn undo_skipped(&self, rows: u64) -> String {
        format!("Left as they are: {}", self.rows(rows))
    }

    fn skipped_row(&self, key: &str, why: Skip) -> String {
        let why = match why {
            Skip::Changed => "changed since the statement ran",
            Skip::Gone => "deleted since the statement ran",
            Skip::Present => "a row with this key exists again",
        };
        format!("{key}: {why}")
    }

    fn more_rows(&self, rows: u64) -> String {
        format!("… and {}", self.counted(rows, "more row", "more rows"))
    }

    fn undo_preparing(&self) -> &'static str {
        "Preparing the undo…"
    }

    fn undo_gone(&self) -> &'static str {
        "The old rows are no longer kept"
    }

    fn undo_nothing(&self) -> &'static str {
        "Nothing was restored"
    }

    fn undo_failed(&self) -> &'static str {
        "The undo did not run"
    }

    fn safe_committed(&self) -> &'static str {
        "Committed"
    }

    fn safe_rolled_back(&self) -> &'static str {
        "Rolled back, nothing was changed"
    }

    fn safe_expired(&self) -> &'static str {
        "No decision in time, rolled back. Nothing was changed"
    }

    fn safe_partly(&self) -> &'static str {
        "Rolled back, but a table without transactions kept its changes. Check the data"
    }

    fn irreversible_title(&self) -> &'static str {
        "This cannot be rolled back"
    }

    fn irreversible_message(&self) -> &'static str {
        "The server applies it at once. There is no preview and no undo."
    }

    fn run_irreversible(&self) -> &'static str {
        "Run, cannot undo"
    }

    fn pending_rows(&self, rows: u64, held: &str) -> String {
        format!("{} pending, held {held}", self.rows(rows))
    }

    fn rolls_back_when_idle(&self, left: &str) -> String {
        format!("rolls back in {left} if nothing runs")
    }

    fn idle_warning(&self, connection: &str) -> String {
        format!(
            "{connection}: the open transaction rolls back in 1 minute unless you run something or commit"
        )
    }

    fn idle_rolled_back(&self, connection: &str, rows: u64) -> String {
        format!(
            "{connection}: idle for 5 minutes, {} rolled back",
            self.rows(rows)
        )
    }

    fn save_to(&self, environment: &str) -> String {
        format!("Save to {environment}")
    }

    fn undo(&self) -> &'static str {
        "Undo"
    }

    fn redo(&self) -> &'static str {
        "Redo"
    }

    fn minimize(&self) -> &'static str {
        "Minimize"
    }

    fn maximize(&self) -> &'static str {
        "Maximize"
    }

    fn restore(&self) -> &'static str {
        "Restore"
    }

    fn pin(&self) -> &'static str {
        "Pin"
    }

    fn unpin(&self) -> &'static str {
        "Unpin"
    }

    fn open_tabs(&self) -> &'static str {
        "Open tabs"
    }

    fn show_password(&self) -> &'static str {
        "Show password"
    }

    fn hide_password(&self) -> &'static str {
        "Hide password"
    }

    fn clear(&self) -> &'static str {
        "Clear"
    }

    fn paste_url(&self) -> &'static str {
        "Paste URL"
    }

    fn url_applied(&self) -> &'static str {
        "Filled in from the URL"
    }

    fn url_not_applied(&self, parameters: &str) -> String {
        format!("not applied: {parameters}")
    }

    fn url_fault(&self, fault: &UrlFault) -> String {
        match fault {
            UrlFault::Unreadable => {
                "This URL cannot be read. Percent-encode # ? / in the user name and password".into()
            }
            UrlFault::Scheme(scheme) => {
                format!("{scheme}:// is not supported. Use postgres, mysql, mariadb or sqlite")
            }
            UrlFault::Ssl(value) => format!("{value} is not supported, so nothing was filled in"),
            UrlFault::SeveralHosts => "A URL with several hosts is not supported".into(),
            UrlFault::MissingPath => "The sqlite URL has no file path".into(),
        }
    }

    fn duplicate(&self) -> &'static str {
        "Duplicate"
    }

    fn duplicate_of(&self, name: &str) -> String {
        format!("{name} copy")
    }

    fn csv_import(&self) -> &'static str {
        "Import CSV…"
    }

    fn csv_title(&self) -> &'static str {
        "Import a CSV file"
    }

    fn csv_into(&self, table: &str) -> String {
        format!("Into {table}")
    }

    fn csv_file(&self) -> &'static str {
        "File"
    }

    fn csv_delimiter(&self) -> &'static str {
        "Delimiter"
    }

    fn csv_tab(&self) -> &'static str {
        "Tab"
    }

    fn csv_header(&self) -> &'static str {
        "First line holds column names"
    }

    fn csv_null(&self) -> &'static str {
        "NULL is"
    }

    fn csv_empty_value(&self) -> &'static str {
        "an empty value"
    }

    fn csv_column(&self, number: u64) -> String {
        format!("Column {number}")
    }

    fn csv_file_column(&self) -> &'static str {
        "File column"
    }

    fn csv_first_value(&self) -> &'static str {
        "First value"
    }

    fn csv_table_column(&self) -> &'static str {
        "Table column"
    }

    fn csv_skip(&self) -> &'static str {
        "Skip"
    }

    fn csv_preview(&self, rows: u64) -> String {
        format!("First {}", self.rows(rows))
    }

    fn csv_empty(&self) -> &'static str {
        "The file has no rows"
    }

    fn csv_no_columns(&self) -> &'static str {
        "Choose at least one column to fill"
    }

    fn csv_guarded_title(&self, environment: &str) -> String {
        format!("Import into {environment}?")
    }

    fn csv_guarded_message(&self, file: &str, table: &str) -> String {
        format!("Every row of {file} will be inserted into {table} in one transaction.")
    }

    fn csv_import_to(&self, environment: &str) -> String {
        format!("Import into {environment}")
    }

    fn csv_importing(&self, rows: u64) -> String {
        format!("Importing, {} sent", self.rows(rows))
    }

    fn csv_imported(&self, rows: u64) -> String {
        format!("Imported {}", self.rows(rows))
    }

    fn csv_failed(&self, detail: &str) -> String {
        format!("Nothing was imported: {detail}")
    }

    fn csv_unknown(&self, detail: &str) -> String {
        format!("The import may or may not have finished, check the data: {detail}")
    }

    fn import_connections(&self) -> &'static str {
        "Import connections"
    }

    fn import_short(&self) -> &'static str {
        "Import"
    }

    fn import_count(&self, count: usize) -> String {
        format!("Import {count}")
    }

    fn import_reading(&self) -> &'static str {
        "Reading…"
    }

    fn import_no_dbeaver(&self) -> &'static str {
        "No DBeaver workspace found. Choose its data-sources.json"
    }

    fn import_no_pgpass(&self) -> &'static str {
        "No .pgpass file found. Choose one"
    }

    fn import_nothing(&self) -> &'static str {
        "No connections in this file"
    }

    fn import_unreadable(&self, file: &str, detail: &str) -> String {
        format!("Cannot read {file}: {detail}")
    }

    fn import_fault(&self, file: &str, fault: &ImportFault) -> String {
        match fault {
            ImportFault::Unreadable(detail) => format!("{file} is not valid JSON: {detail}"),
            ImportFault::NotDataSources => format!("{file} holds no DBeaver connections"),
        }
    }

    fn import_note(&self, note: &ImportNote) -> String {
        match note {
            ImportNote::ClientCertificate => "Client certificates are not supported".into(),
            ImportNote::StoredCertificate => {
                "The CA certificate is stored inside DBeaver. Choose a CA file".into()
            }
            ImportNote::Proxy => "The proxy is not imported".into(),
            ImportNote::SshPassword => {
                "SSH passwords are not supported. Use a key or ssh-agent".into()
            }
            ImportNote::JumpHosts => "Set the jump hosts as ProxyJump in ~/.ssh/config".into(),
            ImportNote::MissingNetworkProfile(name) => {
                format!("Network profile {name} is not in this file, so no tunnel or SSL from it")
            }
        }
    }

    fn import_skipped(&self, name: &str, reason: &SkipReason) -> String {
        let why = match reason {
            SkipReason::Database(kind) => format!("{kind} is not supported"),
            SkipReason::Url(fault) => self.url_fault(fault),
            SkipReason::Ssh(fault) => self.draft_error(DraftError::Ssh(*fault)).into(),
            SkipReason::AnyHost => "a line for any host names no server".into(),
        };
        format!("Not imported, {name}: {why}")
    }

    fn import_already_saved(&self) -> &'static str {
        "Already saved"
    }

    fn import_user(&self) -> &'static str {
        "User where missing"
    }

    fn import_passwords(&self) -> &'static str {
        "Also import the passwords"
    }

    fn import_dbeaver_passwords(&self) -> &'static str {
        "Passwords saved in DBeaver are not read. Add them after importing"
    }

    fn import_untyped(&self, count: usize) -> String {
        format!("Ticked connections still without a type: {count}")
    }

    fn import_local_message(&self, names: &str) -> String {
        format!(
            "Marked Local but not on this computer: {names}. Writes to them get no warning and no protection."
        )
    }

    fn draft_error(&self, error: DraftError) -> &'static str {
        match error {
            DraftError::MissingSqlitePath => "Enter the SQLite file path",
            DraftError::InvalidPort => "Port must be a number from 1 to 65535",
            DraftError::MissingRootCertificate => "verify-ca needs a CA certificate file",
            DraftError::MissingEnvironment => "Choose the connection type",
            DraftError::InvalidSshPort => "SSH port must be a number from 1 to 65535",
            DraftError::Ssh(SshFault::MissingHost) => "Enter the SSH host",
            DraftError::Ssh(SshFault::UnsafeHost) => {
                "The SSH host cannot start with - or contain spaces or shell characters"
            }
            DraftError::Ssh(SshFault::UnsafeUser) => {
                "The SSH user cannot start with - or contain spaces or shell characters"
            }
            DraftError::Ssh(SshFault::SocketTarget) => {
                "A socket path cannot be reached through an SSH tunnel"
            }
        }
    }

    fn transport(&self, transport: Transport) -> &'static str {
        match transport {
            Transport::Plain => "Not encrypted",
            Transport::Encrypted => "Encrypted, not verified",
            Transport::Verified => "Verified",
        }
    }

    fn ssl_outcome(&self, mode: SslMode) -> &'static str {
        match mode {
            SslMode::Disable => "Not encrypted",
            SslMode::Prefer => "Encrypted only if the server offers it, identity not verified",
            SslMode::Require => "Encrypted, server identity not verified",
            SslMode::VerifyCa => "Checks the certificate against the CA file, not the host name",
            SslMode::VerifyFull => "Checks the certificate chain and the host name",
        }
    }

    fn certificate_fault(&self, fault: &CertificateFault) -> String {
        fault.to_string()
    }

    fn identity_not_verified(&self) -> &'static str {
        "Server identity not verified"
    }

    fn connection_not_encrypted(&self) -> &'static str {
        "Connection not encrypted"
    }

    fn ca_file(&self) -> &'static str {
        "CA file"
    }

    fn ca_file_required(&self) -> &'static str {
        "PEM file, required"
    }

    fn ca_file_optional(&self) -> &'static str {
        "PEM file, empty uses the system certificates"
    }

    fn export_fetched(&self, rows: u64) -> String {
        format!("Fetched rows ({})", self.number(rows))
    }

    fn export_every(&self) -> &'static str {
        "All rows"
    }

    fn export_rerun(&self) -> &'static str {
        "Runs the query again on the server and writes rows to the file as they arrive. You can cancel."
    }

    fn export_prod_title(&self, environment: &str) -> String {
        format!("Run this query again on {environment}?")
    }

    fn export_prod_message(&self) -> &'static str {
        "Exporting all rows runs the query again and reads every row from the server."
    }

    fn export_run(&self) -> &'static str {
        "Run and export"
    }

    fn exporting_title(&self) -> &'static str {
        "Exporting all rows"
    }

    fn rows_written(&self, rows: u64) -> String {
        format!("{} written", self.rows(rows))
    }

    fn export_cancelled(&self) -> &'static str {
        "Export cancelled, no file was written"
    }

    fn repeated_column(&self, name: &str) -> String {
        format!("Sorting and filtering are off: two columns are named {name}, give each an alias")
    }

    fn repeated_column_short(&self, name: &str) -> String {
        format!("Sort off: two columns named {name}")
    }

    fn find(&self) -> &'static str {
        "Find"
    }

    fn replace_with(&self) -> &'static str {
        "Replace with"
    }

    fn replace(&self) -> &'static str {
        "Replace"
    }

    fn replace_all(&self) -> &'static str {
        "Replace All"
    }

    fn replaced(&self) -> &'static str {
        "Replaced"
    }

    fn match_case(&self) -> &'static str {
        "Match case"
    }

    fn whole_word(&self) -> &'static str {
        "Whole word"
    }

    fn previous_match(&self) -> &'static str {
        "Previous match"
    }

    fn next_match(&self) -> &'static str {
        "Next match"
    }

    fn no_results(&self) -> &'static str {
        "No results"
    }

    fn format_json(&self) -> &'static str {
        "Format JSON"
    }

    fn save_to_file(&self) -> &'static str {
        "Save…"
    }

    fn save_value_title(&self) -> &'static str {
        "Save value"
    }

    fn saved_to(&self, path: &str) -> String {
        format!("Saved to {path}")
    }

    fn find_in_rows(&self) -> &'static str {
        "Find in loaded rows"
    }

    fn searching_rows(&self, rows: u64) -> String {
        format!("{rows} loaded rows")
    }

    fn no_match_in_rows(&self, rows: u64) -> String {
        format!("No match in {rows} loaded rows")
    }

    fn match_in_rows(&self, at: u64, count: u64, rows: u64) -> String {
        format!("{at}/{count} in {rows} loaded rows")
    }

    fn rename(&self) -> &'static str {
        "Rename"
    }

    fn rename_script(&self) -> &'static str {
        "Rename script"
    }

    fn delete_script(&self) -> &'static str {
        "Delete script"
    }

    fn delete_script_message(&self, name: &str) -> String {
        format!("Delete {name}? This cannot be undone.")
    }

    fn delete_script_keeps_file(&self, path: &str) -> String {
        format!("The file {path} stays on disk.")
    }

    fn open_sql_file(&self) -> &'static str {
        "Open SQL file"
    }

    fn open_file(&self) -> &'static str {
        "Open"
    }

    fn save_script_as(&self) -> &'static str {
        "Save script as file"
    }

    fn file_changed_title(&self) -> &'static str {
        "File changed on disk"
    }

    fn file_changed_message(&self, path: &str) -> String {
        format!(
            "{path} was changed outside Raica since it was last opened or saved. Overwrite it with the text in the editor?"
        )
    }

    fn file_too_large(&self, path: &str) -> String {
        format!("{path} is larger than 5 MB and was not opened")
    }

    fn file_not_text(&self, path: &str) -> String {
        format!("{path} is not UTF-8 text and was not opened")
    }

    fn file_unreadable(&self, path: &str, error: &str) -> String {
        format!("Could not read {path}: {error}")
    }

    fn file_unwritable(&self, path: &str, error: &str) -> String {
        format!("Could not save {path}: {error}")
    }

    fn theme(&self) -> &'static str {
        "Theme"
    }

    fn theme_system(&self) -> &'static str {
        "System"
    }

    fn theme_light(&self) -> &'static str {
        "Light"
    }

    fn theme_dark(&self) -> &'static str {
        "Dark"
    }

    fn help(&self) -> &'static str {
        "Help"
    }

    fn check_for_updates(&self) -> &'static str {
        "Check for updates on GitHub"
    }

    fn copy_diagnostics(&self) -> &'static str {
        "Copy diagnostics"
    }

    fn diagnostics_copied(&self) -> &'static str {
        "Diagnostics copied"
    }

    fn totals(&self, totals: &Totals) -> String {
        match &totals.numbers {
            Some(numbers) => format!(
                "Count {} · Sum {} · Avg {} · Min {} · Max {}",
                totals.count, numbers.sum, numbers.average, numbers.least, numbers.greatest
            ),
            None => format!("Count {}", totals.count),
        }
    }

    fn reopen_closed_tab(&self) -> &'static str {
        "Reopen closed tab"
    }

    fn explain_hint(&self) -> &'static str {
        "Explain the statement, without running it (Ctrl+Shift+E)"
    }

    fn nothing_to_explain(&self) -> &'static str {
        "This statement has no plan to show: put the cursor in a query, INSERT, UPDATE or DELETE"
    }

    fn plan_title(&self) -> &'static str {
        "Plan"
    }

    fn functions_folder(&self) -> &'static str {
        "Functions"
    }

    fn sequences_folder(&self) -> &'static str {
        "Sequences"
    }

    fn triggers_folder(&self) -> &'static str {
        "Triggers"
    }

    fn types_folder(&self) -> &'static str {
        "Types"
    }

    fn view_definition(&self) -> &'static str {
        "View definition"
    }

    fn no_definition(&self) -> &'static str {
        "The server returns no definition for this object"
    }

    fn deep_skip(&self, skip: u64) -> String {
        format!(
            "Deep skip: the server reads and throws away {skip} documents before the first row, filter on an indexed field instead"
        )
    }

    fn document(&self) -> &'static str {
        "Document"
    }
}
