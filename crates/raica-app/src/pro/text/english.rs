use super::ProStrings;
use crate::pro::{
    data::{Refused, RowDifference, Skip},
    schema::{Change, Object, PartKind, Reason},
    slow::Blocked,
};

pub struct English;

impl ProStrings for English {
    fn banner(&self) -> &'static str {
        "Pro feature. Free during the beta. Later versions will need a paid account."
    }

    fn free_and_pro(&self) -> &'static str {
        "Free and Pro"
    }

    fn free_and_pro_lines(&self) -> [&'static str; 4] {
        [
            "Raica is in beta. Everything is free now.",
            "Three features will need a paid account in later versions: schema compare, \
             data compare and slow queries from the server.",
            "Everything else stays free, including Safe run, undo, read-only mode and the \
             confirmation before destructive statements.",
            "The price and the date are not decided. They will be written in the release notes \
             before anything changes.",
        ]
    }

    fn tools(&self) -> &'static str {
        "Compare and analyze"
    }

    fn tools_label(&self) -> &'static str {
        "Analyze"
    }

    fn compare_schemas(&self) -> &'static str {
        "Compare schemas"
    }

    fn compare_data(&self) -> &'static str {
        "Compare data"
    }

    fn slow_queries(&self) -> &'static str {
        "Slow queries"
    }

    fn source(&self) -> &'static str {
        "Source"
    }

    fn target(&self) -> &'static str {
        "Target"
    }

    fn connection(&self) -> &'static str {
        "Choose a connection"
    }

    fn schema(&self) -> &'static str {
        "Choose a schema"
    }

    fn table(&self) -> &'static str {
        "Choose a table"
    }

    fn compare(&self) -> &'static str {
        "Compare"
    }

    fn comparing(&self) -> &'static str {
        "Comparing…"
    }

    fn stop(&self) -> &'static str {
        "Stop"
    }

    fn stopped(&self) -> &'static str {
        "The comparison was stopped. Nothing was compared."
    }

    fn different_engines(&self) -> &'static str {
        "Source and target must use the same database engine."
    }

    fn choose_both(&self) -> &'static str {
        "Choose a source and a target, then press Compare. Both are only read. \
         The script makes the target like the source."
    }

    fn open_script(&self) -> &'static str {
        "Open script in SQL editor"
    }

    fn nothing_ticked(&self) -> &'static str {
        "Tick at least one change."
    }

    fn no_differences(&self) -> &'static str {
        "No differences in tables, columns, keys, indexes, foreign keys or views."
    }

    fn schema_summary(&self, differences: usize, ticked: usize) -> String {
        let noun = if differences == 1 {
            "difference"
        } else {
            "differences"
        };
        format!("{differences} {noun}, {ticked} ticked")
    }

    fn change(&self, change: Change) -> &'static str {
        match change {
            Change::Missing => "Add",
            Change::Extra => "Drop",
            Change::Changed => "Change",
        }
    }

    fn object(&self, object: Object) -> &'static str {
        match object {
            Object::Table => "table",
            Object::Column => "column",
            Object::Part(PartKind::PrimaryKey) => "primary key",
            Object::Part(PartKind::Unique) => "unique constraint",
            Object::Part(PartKind::Check) => "check constraint",
            Object::Part(PartKind::Exclusion) => "exclusion constraint",
            Object::Part(PartKind::Index) => "index",
            Object::Part(PartKind::ForeignKey) => "foreign key",
            Object::View => "view",
        }
    }

    fn destructive(&self) -> &'static str {
        "Destructive"
    }

    fn reason(&self, reason: &Reason) -> String {
        match reason {
            Reason::UnsupportedTable => {
                "No statement: partitioned, inherited, foreign and virtual tables are not scripted"
                    .into()
            }
            Reason::Rebuild => "No statement: SQLite needs the table to be rebuilt".into(),
            Reason::ColumnInUse => {
                "No statement: SQLite cannot drop a column used by a key or constraint".into()
            }
            Reason::CannotAdd => "No statement: SQLite cannot add this column to a table".into(),
            Reason::Referenced => {
                "No statement: other tables reference it, dropping it could delete their rows"
                    .into()
            }
            Reason::NeedsConversion => {
                "No statement: the type change needs a conversion you have to write".into()
            }
            Reason::UsedByView(view) => format!("No statement: view {view} uses this column"),
            Reason::Generated => "No statement: the generated expression differs".into(),
            Reason::Sequence => "No statement: it needs a sequence to be set up".into(),
            Reason::AutoIncrement => {
                "No statement: an AUTO_INCREMENT column must be added together with its key".into()
            }
            Reason::Missing(name) => {
                format!("No statement: {name} does not exist in the target schema")
            }
        }
    }

    fn in_source(&self) -> &'static str {
        "Source"
    }

    fn in_target(&self) -> &'static str {
        "Target"
    }

    fn statements(&self) -> &'static str {
        "Statements"
    }

    fn pick_difference(&self) -> &'static str {
        "Select a difference to see both sides and its statements."
    }

    fn rows_read(&self, rows: u64) -> String {
        let noun = if rows == 1 { "row" } else { "rows" };
        format!("{rows} {noun} read")
    }

    fn refused(&self, refused: &Refused) -> String {
        match refused {
            Refused::NoPrimaryKey => {
                "Both tables need a primary key to be compared row by row.".into()
            }
            Refused::KeysDiffer => "The two tables have different primary keys.".into(),
            Refused::KeyNotComparable(column) => format!(
                "Primary key column {column} cannot be compared exactly, so the tables cannot \
                 be compared."
            ),
        }
    }

    fn null_key(&self) -> &'static str {
        "A row has NULL in its primary key, so the tables cannot be compared."
    }

    fn unsorted(&self) -> &'static str {
        "The server did not return rows in a stable key order. No result is shown."
    }

    fn incomplete(&self) -> &'static str {
        "A table was not read to the end. No result is shown."
    }

    fn row_totals(&self, source: u64, target: u64) -> String {
        let noun = if source == 1 { "row" } else { "rows" };
        format!("{source} {noun} in source, {target} in target")
    }

    fn missing_rows(&self, count: u64) -> String {
        format!("{count} missing in target")
    }

    fn extra_rows(&self, count: u64) -> String {
        format!("{count} extra in target")
    }

    fn changed_rows(&self, count: u64) -> String {
        format!("{count} different")
    }

    fn insert_rows(&self, count: u64) -> String {
        format!("Insert {count}")
    }

    fn update_rows(&self, count: u64) -> String {
        format!("Update {count}")
    }

    fn delete_rows(&self, count: u64) -> String {
        format!("Delete {count}")
    }

    fn same_data(&self) -> &'static str {
        "The compared columns hold the same data."
    }

    fn too_many(&self, limit: u64) -> String {
        format!(
            "More than {limit} rows differ, so no script is generated. Use a tool made for \
             copying whole tables."
        )
    }

    fn skipped(&self, column: &str, skip: &Skip) -> String {
        match skip {
            Skip::OnlyInSource => format!("{column}: only in source, not compared"),
            Skip::OnlyInTarget => format!("{column}: only in target, not compared"),
            Skip::TypesDiffer(source, target) => {
                format!("{column}: {source} in source, {target} in target, not compared")
            }
            Skip::Generated => format!("{column}: generated by the server, not compared"),
            Skip::Identity => format!("{column}: identity column cannot be written, not compared"),
            Skip::Unsupported(kind) => {
                format!("{column}: {kind} cannot be copied exactly, not compared")
            }
        }
    }

    fn referenced_warning(&self) -> &'static str {
        "Other tables reference the target table. Deleting rows can fail or delete their rows too."
    }

    fn sequences_note(&self) -> &'static str {
        "Inserted keys do not move sequences forward."
    }

    fn unfilled_note(&self) -> &'static str {
        "Inserted rows leave out the columns not compared. The server uses their default or rejects the row."
    }

    fn difference_column(&self) -> &'static str {
        "Difference"
    }

    fn row_change(&self, difference: &RowDifference) -> &'static str {
        match difference {
            RowDifference::Missing(_) => "Missing",
            RowDifference::Extra(_) => "Extra",
            RowDifference::Changed { .. } => "Different",
        }
    }

    fn column(&self) -> &'static str {
        "Column"
    }

    fn reload(&self) -> &'static str {
        "Reload"
    }

    fn statement(&self) -> &'static str {
        "Statement"
    }

    fn calls(&self) -> &'static str {
        "Calls"
    }

    fn total_time(&self) -> &'static str {
        "Total ms"
    }

    fn mean_time(&self) -> &'static str {
        "Average ms"
    }

    fn rows(&self) -> &'static str {
        "Rows"
    }

    fn open_in_editor(&self) -> &'static str {
        "Open in SQL editor"
    }

    fn no_statements(&self) -> &'static str {
        "The server has not recorded any statement for this database yet."
    }

    fn blocked(&self, blocked: &Blocked) -> String {
        match blocked {
            Blocked::NoStatistics => "SQLite keeps no query statistics.".into(),
            Blocked::Unsupported(engine) => {
                format!("Slow queries are not available for {} yet.", engine.label())
            }
            Blocked::ExtensionMissing => {
                "The pg_stat_statements extension is not enabled in this database. An \
                 administrator can enable it with the command below. The server also needs \
                 pg_stat_statements in shared_preload_libraries, which takes a restart. Raica \
                 does not change anything by itself."
                    .into()
            }
            Blocked::NotPreloaded => "pg_stat_statements is installed but not loaded. Add it to \
                 shared_preload_libraries in postgresql.conf and restart the server."
                .into(),
            Blocked::SchemaOff => {
                "performance_schema is off. Turn it on in the server configuration and restart \
                 the server."
                    .into()
            }
            Blocked::ConsumerOff => {
                "The server is not collecting statement summaries. An administrator can turn \
                 them on with the command below."
                    .into()
            }
            Blocked::NoAccess(message) => format!(
                "This user cannot read the statistics. Ask an administrator for the grant below.\n\
                 {message}"
            ),
        }
    }

    fn copy_command(&self) -> &'static str {
        "Copy command"
    }

    fn own_only(&self, user: &str) -> String {
        format!(
            "Only statements run by {user} are readable. To see all of them, an administrator \
             can run GRANT pg_read_all_stats TO {user}."
        )
    }

    fn copied(&self) -> &'static str {
        "Copied"
    }
}
