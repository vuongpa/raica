use super::{qualified_name, quote_identifier};
use crate::{ColumnDetail, Engine, TableRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateKind {
    Select,
    Insert,
    Update,
    Delete,
}

impl TemplateKind {
    pub const ALL: [TemplateKind; 4] = [
        TemplateKind::Select,
        TemplateKind::Insert,
        TemplateKind::Update,
        TemplateKind::Delete,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableChange {
    Rename,
    Truncate,
    Drop,
}

pub fn table_change_template(engine: Engine, table: &TableRef, change: TableChange) -> String {
    let target = qualified_name(engine, table);
    match change {
        TableChange::Rename => {
            let renamed = match engine {
                Engine::Mysql => target.clone(),
                Engine::Postgres | Engine::Sqlite => quote_identifier(engine, &table.name),
            };
            format!("ALTER TABLE {target} RENAME TO {renamed};")
        }
        TableChange::Truncate => match engine {
            Engine::Sqlite => format!("DELETE FROM {target};"),
            Engine::Postgres | Engine::Mysql => format!("TRUNCATE TABLE {target};"),
        },
        TableChange::Drop => format!("DROP TABLE {target};"),
    }
}

pub fn statement_template(
    engine: Engine,
    table: &TableRef,
    columns: &[ColumnDetail],
    kind: TemplateKind,
) -> String {
    let template = Template { engine, columns };
    let target = qualified_name(engine, table);
    match kind {
        TemplateKind::Select => template.select(&target),
        TemplateKind::Insert => template.insert(&target),
        TemplateKind::Update => template.update(&target),
        TemplateKind::Delete => format!("DELETE FROM {target}\nWHERE {};", template.condition()),
    }
}

struct Template<'a> {
    engine: Engine,
    columns: &'a [ColumnDetail],
}

impl<'a> Template<'a> {
    fn name(&self, column: &ColumnDetail) -> String {
        quote_identifier(self.engine, &column.name)
    }

    fn writable(&self) -> impl Iterator<Item = &'a ColumnDetail> {
        self.columns.iter().filter(|column| !is_generated(column))
    }

    fn select(&self, target: &str) -> String {
        let names: Vec<String> = self.columns.iter().map(|c| self.name(c)).collect();
        let names = if names.is_empty() {
            "*".to_string()
        } else {
            names.join(", ")
        };
        format!("SELECT {names}\nFROM {target};")
    }

    fn insert(&self, target: &str) -> String {
        let (names, values): (Vec<_>, Vec<_>) = self
            .writable()
            .map(|column| (self.name(column), placeholder(column)))
            .unzip();
        format!(
            "INSERT INTO {target} ({})\nVALUES ({});",
            names.join(", "),
            values.join(", ")
        )
    }

    fn update(&self, target: &str) -> String {
        let assign =
            |column: &ColumnDetail| format!("{} = {}", self.name(column), placeholder(column));
        let mut assignments: Vec<String> = self
            .writable()
            .filter(|column| !column.primary_key)
            .map(assign)
            .collect();
        if assignments.is_empty() {
            assignments = self.writable().map(assign).collect();
        }
        format!(
            "UPDATE {target}\nSET {}\nWHERE {};",
            assignments.join(", "),
            self.condition()
        )
    }

    fn condition(&self) -> String {
        let keyed = self.columns.iter().any(|column| column.primary_key);
        let parts: Vec<String> = self
            .columns
            .iter()
            .filter(|column| column.primary_key || !keyed)
            .map(|column| format!("{} = {}", self.name(column), placeholder(column)))
            .collect();
        if parts.is_empty() {
            "1 = 0".to_string()
        } else {
            parts.join(" AND ")
        }
    }
}

fn is_generated(column: &ColumnDetail) -> bool {
    column.default.as_deref().is_some_and(|default| {
        default.starts_with("GENERATED ALWAYS")
            || default == "VIRTUAL GENERATED"
            || default == "STORED GENERATED"
    })
}

fn placeholder(column: &ColumnDetail) -> &'static str {
    let declared = column.type_name.to_ascii_lowercase();
    if declared.ends_with("[]") {
        return "''";
    }
    match declared.split(['(', ' ']).next().unwrap_or_default() {
        "int" | "int2" | "int4" | "int8" | "integer" | "bigint" | "smallint" | "tinyint"
        | "mediumint" | "serial" | "bigserial" | "numeric" | "decimal" | "real" | "double"
        | "float" | "money" => "0",
        "bool" | "boolean" => "false",
        _ => "''",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, type_name: &str, primary_key: bool) -> ColumnDetail {
        ColumnDetail {
            name: name.into(),
            type_name: type_name.into(),
            nullable: true,
            default: None,
            primary_key,
        }
    }

    #[test]
    fn writes_the_four_statements_of_a_keyed_table() {
        let table = TableRef {
            schema: "s".into(),
            name: "t".into(),
        };
        let generated = ColumnDetail {
            default: Some("GENERATED ALWAYS AS IDENTITY".into()),
            ..column("seq", "bigint", false)
        };
        let columns = [
            column("id", "integer", true),
            column("name", "character varying(20)", false),
            column("on", "boolean", false),
            column("at", "interval", false),
            generated,
        ];
        let write = |kind| statement_template(Engine::Postgres, &table, &columns, kind);
        assert_eq!(
            write(TemplateKind::Select),
            "SELECT \"id\", \"name\", \"on\", \"at\", \"seq\"\nFROM \"s\".\"t\";"
        );
        assert_eq!(
            write(TemplateKind::Insert),
            "INSERT INTO \"s\".\"t\" (\"id\", \"name\", \"on\", \"at\")\nVALUES (0, '', false, '');"
        );
        assert_eq!(
            write(TemplateKind::Update),
            "UPDATE \"s\".\"t\"\nSET \"name\" = '', \"on\" = false, \"at\" = ''\nWHERE \"id\" = 0;"
        );
        assert_eq!(
            write(TemplateKind::Delete),
            "DELETE FROM \"s\".\"t\"\nWHERE \"id\" = 0;"
        );
    }

    #[test]
    fn a_table_change_names_its_schema_and_cascades_nothing() {
        let table = TableRef {
            schema: "s".into(),
            name: "t".into(),
        };
        let write = |engine, change| table_change_template(engine, &table, change);
        assert_eq!(
            write(Engine::Postgres, TableChange::Rename),
            "ALTER TABLE \"s\".\"t\" RENAME TO \"t\";"
        );
        assert_eq!(
            write(Engine::Mysql, TableChange::Rename),
            "ALTER TABLE `s`.`t` RENAME TO `s`.`t`;"
        );
        assert_eq!(
            write(Engine::Postgres, TableChange::Truncate),
            "TRUNCATE TABLE \"s\".\"t\";"
        );
        assert_eq!(
            write(Engine::Sqlite, TableChange::Truncate),
            "DELETE FROM \"s\".\"t\";"
        );
        assert_eq!(
            write(Engine::Mysql, TableChange::Drop),
            "DROP TABLE `s`.`t`;"
        );
        for engine in [Engine::Postgres, Engine::Mysql, Engine::Sqlite] {
            for change in [TableChange::Truncate, TableChange::Drop] {
                assert_eq!(
                    crate::sql::risk_of(&write(engine, change), engine),
                    crate::sql::Risk::Destructive
                );
            }
            assert_eq!(
                crate::sql::risk_of(&write(engine, TableChange::Rename), engine),
                crate::sql::Risk::Write
            );
        }
    }

    #[test]
    fn a_keyless_table_matches_on_every_column_and_never_on_nothing() {
        let table = TableRef {
            schema: String::new(),
            name: "t".into(),
        };
        let columns = [column("a", "int", false), column("b", "text", false)];
        assert_eq!(
            statement_template(Engine::Mysql, &table, &columns, TemplateKind::Delete),
            "DELETE FROM `t`\nWHERE `a` = 0 AND `b` = '';"
        );
        assert_eq!(
            statement_template(Engine::Mysql, &table, &[], TemplateKind::Delete),
            "DELETE FROM `t`\nWHERE 1 = 0;"
        );
    }
}
