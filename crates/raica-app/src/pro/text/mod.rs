mod english;
mod vietnamese;

use gpui::App;
use raica_domain::{Dialect, Engine, Language};

use crate::{
    i18n,
    pro::{
        data::{Refused, RowDifference, Skip},
        schema::{Change, Object, Reason},
        slow::Blocked,
    },
};

pub trait ProStrings {
    fn banner(&self) -> &'static str;
    fn free_and_pro(&self) -> &'static str;
    fn free_and_pro_lines(&self) -> [&'static str; 4];
    fn tools(&self) -> &'static str;
    fn tools_label(&self) -> &'static str;
    fn menu_item(&self, name: &str) -> String {
        format!("{name} (Pro)")
    }
    fn compare_schemas(&self) -> &'static str;
    fn compare_data(&self) -> &'static str;
    fn slow_queries(&self) -> &'static str;
    fn source(&self) -> &'static str;
    fn target(&self) -> &'static str;
    fn connection(&self) -> &'static str;
    fn schema(&self) -> &'static str;
    fn table(&self) -> &'static str;
    fn compare(&self) -> &'static str;
    fn comparing(&self) -> &'static str;
    fn stop(&self) -> &'static str;
    fn stopped(&self) -> &'static str;
    fn different_engines(&self) -> &'static str;
    fn choose_both(&self) -> &'static str;
    fn open_script(&self) -> &'static str;
    fn nothing_ticked(&self) -> &'static str;

    fn no_differences(&self) -> &'static str;
    fn schema_summary(&self, differences: usize, ticked: usize) -> String;
    fn change(&self, change: Change) -> &'static str;
    fn object(&self, object: Object) -> &'static str;
    fn destructive(&self) -> &'static str;
    fn reason(&self, reason: &Reason) -> String;
    fn in_source(&self) -> &'static str;
    fn in_target(&self) -> &'static str;
    fn statements(&self) -> &'static str;
    fn pick_difference(&self) -> &'static str;

    fn rows_read(&self, rows: u64) -> String;
    fn refused(&self, refused: &Refused) -> String;
    fn null_key(&self) -> &'static str;
    fn unsorted(&self) -> &'static str;
    fn incomplete(&self) -> &'static str;
    fn row_totals(&self, source: u64, target: u64) -> String;
    fn missing_rows(&self, count: u64) -> String;
    fn extra_rows(&self, count: u64) -> String;
    fn changed_rows(&self, count: u64) -> String;
    fn insert_rows(&self, count: u64) -> String;
    fn update_rows(&self, count: u64) -> String;
    fn delete_rows(&self, count: u64) -> String;
    fn same_data(&self) -> &'static str;
    fn too_many(&self, limit: u64) -> String;
    fn skipped(&self, column: &str, skip: &Skip) -> String;
    fn referenced_warning(&self) -> &'static str;
    fn sequences_note(&self) -> &'static str;
    fn unfilled_note(&self) -> &'static str;
    fn difference_column(&self) -> &'static str;
    fn row_change(&self, difference: &RowDifference) -> &'static str;
    fn column(&self) -> &'static str;

    fn reload(&self) -> &'static str;
    fn statement(&self) -> &'static str;
    fn calls(&self) -> &'static str;
    fn total_time(&self) -> &'static str;
    fn mean_time(&self) -> &'static str;
    fn rows(&self) -> &'static str;
    fn open_in_editor(&self) -> &'static str;
    fn no_statements(&self) -> &'static str;
    fn blocked(&self, blocked: &Blocked) -> String;
    fn copy_command(&self) -> &'static str;
    fn own_only(&self, user: &str) -> String;
    fn copied(&self) -> &'static str;
}

pub fn strings(language: Language) -> &'static dyn ProStrings {
    match language {
        Language::English => &english::English,
        Language::Vietnamese => &vietnamese::Vietnamese,
    }
}

pub fn tr(cx: &App) -> &'static dyn ProStrings {
    strings(i18n::language(cx))
}

pub fn command(blocked: &Blocked, engine: Engine) -> Option<&'static str> {
    match (blocked, engine.dialect()) {
        (Blocked::ExtensionMissing, _) => Some("CREATE EXTENSION pg_stat_statements;"),
        (Blocked::NotPreloaded, _) => Some("shared_preload_libraries = 'pg_stat_statements'"),
        (Blocked::SchemaOff, _) => Some("performance_schema = ON"),
        (Blocked::ConsumerOff, _) => Some(
            "UPDATE performance_schema.setup_consumers SET ENABLED = 'YES' \
             WHERE NAME = 'statements_digest';",
        ),
        (Blocked::NoAccess(_), Dialect::Mysql) => {
            Some("GRANT SELECT ON performance_schema.* TO 'user'@'host';")
        }
        (Blocked::NoAccess(_), Dialect::Postgres) => Some("GRANT pg_read_all_stats TO \"user\";"),
        (Blocked::NoAccess(_) | Blocked::NoStatistics | Blocked::Unsupported(_), _) => None,
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::strings;

    #[test]
    fn one_of_something_is_written_in_the_singular() {
        let english = strings(Language::English);
        assert_eq!(english.schema_summary(1, 0), "1 difference, 0 ticked");
        assert_eq!(english.schema_summary(4, 2), "4 differences, 2 ticked");
        assert_eq!(english.row_totals(1, 3), "1 row in source, 3 in target");
        assert_eq!(english.row_totals(0, 1), "0 rows in source, 1 in target");
        assert_eq!(english.rows_read(1), "1 row read");
        assert_eq!(english.rows_read(2), "2 rows read");
    }
}
