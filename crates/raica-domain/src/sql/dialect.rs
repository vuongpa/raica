use crate::{Cell, ColumnValues, PageRequest, RowChange, Sort, TableRef};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Postgres,
    Mysql,
    Sqlite,
    Oracle,
    Mongo,
    Redis,
}

pub struct Rules {
    pub backslash_escapes: bool,
    pub version_comments: bool,
    pub double_quoted_strings: bool,
    pub backtick_names: bool,
    pub bracket_names: bool,
    pub dollar_quotes: bool,
    pub escape_strings: bool,
    pub nested_comments: bool,
    pub unicode_names: bool,
    pub begin_bodies: bool,
    pub rule_action_lists: bool,
    pub reserves_standard_words: bool,
    pub lowercases_names: bool,
    pub ignores_name_case: bool,
    pub type_named_casts: bool,
    pub fixed_clock: bool,
    pub assigns_in_expressions: bool,
    pub writes_files: bool,
    pub next_value_writes: bool,
    pub implicit_commits: bool,
    pub reset_reaches_server: bool,
    pub counts_by_statement: bool,
    pub wrapper_statements: bool,
    pub estimates_plans: bool,
}

const POSTGRES: Rules = Rules {
    backslash_escapes: false,
    version_comments: false,
    double_quoted_strings: false,
    backtick_names: false,
    bracket_names: false,
    dollar_quotes: true,
    escape_strings: true,
    nested_comments: true,
    unicode_names: true,
    begin_bodies: false,
    rule_action_lists: true,
    reserves_standard_words: true,
    lowercases_names: true,
    ignores_name_case: false,
    type_named_casts: true,
    fixed_clock: true,
    assigns_in_expressions: false,
    writes_files: false,
    next_value_writes: false,
    implicit_commits: false,
    reset_reaches_server: false,
    counts_by_statement: false,
    wrapper_statements: false,
    estimates_plans: true,
};

const MYSQL: Rules = Rules {
    backslash_escapes: true,
    version_comments: true,
    double_quoted_strings: true,
    backtick_names: true,
    bracket_names: false,
    dollar_quotes: false,
    escape_strings: false,
    nested_comments: false,
    unicode_names: false,
    begin_bodies: true,
    rule_action_lists: false,
    reserves_standard_words: false,
    lowercases_names: false,
    ignores_name_case: true,
    type_named_casts: true,
    fixed_clock: false,
    assigns_in_expressions: true,
    writes_files: true,
    next_value_writes: true,
    implicit_commits: true,
    reset_reaches_server: true,
    counts_by_statement: true,
    wrapper_statements: true,
    estimates_plans: true,
};

const SQLITE: Rules = Rules {
    backslash_escapes: false,
    version_comments: false,
    double_quoted_strings: false,
    backtick_names: true,
    bracket_names: true,
    dollar_quotes: false,
    escape_strings: false,
    nested_comments: false,
    unicode_names: false,
    begin_bodies: true,
    rule_action_lists: false,
    reserves_standard_words: true,
    lowercases_names: false,
    ignores_name_case: true,
    type_named_casts: false,
    fixed_clock: false,
    assigns_in_expressions: false,
    writes_files: false,
    next_value_writes: false,
    implicit_commits: false,
    reset_reaches_server: false,
    counts_by_statement: false,
    wrapper_statements: false,
    estimates_plans: false,
};

const ORACLE: Rules = Rules {
    backslash_escapes: false,
    version_comments: false,
    double_quoted_strings: false,
    backtick_names: false,
    bracket_names: false,
    dollar_quotes: false,
    escape_strings: false,
    nested_comments: false,
    unicode_names: false,
    begin_bodies: true,
    rule_action_lists: false,
    reserves_standard_words: true,
    lowercases_names: false,
    ignores_name_case: true,
    type_named_casts: false,
    fixed_clock: false,
    assigns_in_expressions: true,
    writes_files: false,
    next_value_writes: true,
    implicit_commits: true,
    reset_reaches_server: false,
    counts_by_statement: true,
    wrapper_statements: false,
    estimates_plans: false,
};

const MONGO: Rules = Rules {
    backslash_escapes: false,
    version_comments: false,
    double_quoted_strings: false,
    backtick_names: false,
    bracket_names: false,
    dollar_quotes: false,
    escape_strings: false,
    nested_comments: false,
    unicode_names: false,
    begin_bodies: false,
    rule_action_lists: false,
    reserves_standard_words: false,
    lowercases_names: false,
    ignores_name_case: false,
    type_named_casts: false,
    fixed_clock: false,
    assigns_in_expressions: false,
    writes_files: false,
    next_value_writes: false,
    implicit_commits: false,
    reset_reaches_server: false,
    counts_by_statement: false,
    wrapper_statements: false,
    estimates_plans: false,
};

const REDIS: Rules = Rules {
    backslash_escapes: true,
    version_comments: false,
    double_quoted_strings: true,
    backtick_names: false,
    bracket_names: false,
    dollar_quotes: false,
    escape_strings: false,
    nested_comments: false,
    unicode_names: false,
    begin_bodies: false,
    rule_action_lists: false,
    reserves_standard_words: false,
    lowercases_names: false,
    ignores_name_case: true,
    type_named_casts: false,
    fixed_clock: false,
    assigns_in_expressions: false,
    writes_files: false,
    next_value_writes: false,
    implicit_commits: false,
    reset_reaches_server: false,
    counts_by_statement: false,
    wrapper_statements: false,
    estimates_plans: false,
};

impl Dialect {
    pub const ALL: [Dialect; 6] = [
        Dialect::Postgres,
        Dialect::Mysql,
        Dialect::Sqlite,
        Dialect::Oracle,
        Dialect::Mongo,
        Dialect::Redis,
    ];

    pub const fn rules(self) -> &'static Rules {
        match self {
            Dialect::Postgres => &POSTGRES,
            Dialect::Mysql => &MYSQL,
            Dialect::Sqlite => &SQLITE,
            Dialect::Oracle => &ORACLE,
            Dialect::Mongo => &MONGO,
            Dialect::Redis => &REDIS,
        }
    }
}

pub fn quote_identifier(dialect: Dialect, identifier: &str) -> String {
    match dialect {
        Dialect::Mysql => format!("`{}`", identifier.replace('`', "``")),
        Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            format!("\"{}\"", identifier.replace('"', "\"\""))
        }
    }
}

pub fn qualified_name(dialect: Dialect, table: &TableRef) -> String {
    let name = quote_identifier(dialect, &table.name);
    if table.schema.is_empty() {
        name
    } else {
        format!("{}.{name}", quote_identifier(dialect, &table.schema))
    }
}

pub fn stable_order(requested: &[Sort], key: &[&str]) -> Vec<Sort> {
    let mut order = requested.to_vec();
    for column in key {
        if !order.iter().any(|sort| sort.column == *column) {
            order.push(Sort {
                column: column.to_string(),
                descending: false,
            });
        }
    }
    order
}

fn selection(dialect: Dialect, columns: &str, request: &PageRequest) -> String {
    let mut query = format!(
        "SELECT {columns} FROM {}",
        qualified_name(dialect, &request.table)
    );
    if let Some(filter) = request.filter.as_deref().and_then(condition) {
        query.push_str(&format!("\nWHERE ({filter}\n)"));
    }
    query
}

pub fn count_query(dialect: Dialect, request: &PageRequest) -> String {
    selection(dialect, "COUNT(*)", request)
}

pub(super) fn order_clause(dialect: Dialect, sort: &[Sort]) -> String {
    if sort.is_empty() {
        return String::new();
    }
    let order: Vec<String> = sort
        .iter()
        .map(|sort| {
            let direction = if sort.descending { "DESC" } else { "ASC" };
            format!("{} {direction}", quote_identifier(dialect, &sort.column))
        })
        .collect();
    format!("\nORDER BY {}", order.join(", "))
}

pub fn full_query(dialect: Dialect, request: &PageRequest) -> String {
    let mut query = selection(dialect, "*", request);
    query.push_str(&order_clause(dialect, &request.sort));
    query
}

pub fn page_query(dialect: Dialect, request: &PageRequest) -> String {
    let mut query = full_query(dialect, request);
    match dialect {
        Dialect::Oracle => query.push_str(&format!(
            "\nOFFSET {} ROWS FETCH NEXT {} ROWS ONLY",
            request.offset, request.limit
        )),
        Dialect::Postgres | Dialect::Mysql | Dialect::Sqlite | Dialect::Mongo | Dialect::Redis => {
            query.push_str(&format!(
                "\nLIMIT {} OFFSET {}",
                request.limit, request.offset
            ))
        }
    }
    query
}

pub(super) fn condition(filter: &str) -> Option<&str> {
    let filter = filter.trim().trim_end_matches(';').trim_end();
    let filter = match filter.split_at_checked(5) {
        Some((keyword, rest))
            if keyword.eq_ignore_ascii_case("where")
                && rest.starts_with(|c: char| c.is_whitespace() || c == '(') =>
        {
            rest.trim_start()
        }
        _ => filter,
    };
    (!filter.is_empty()).then_some(filter)
}

pub fn change_statement(dialect: Dialect, table: &TableRef, change: &RowChange) -> String {
    let target = qualified_name(dialect, table);
    match change {
        RowChange::Update { key, values } => format!(
            "UPDATE {target} SET {} WHERE {}",
            assignments(dialect, values),
            key_condition(dialect, key)
        ),
        RowChange::Insert { values } => insert(dialect, &target, values),
        RowChange::Delete { key } => {
            format!("DELETE FROM {target} WHERE {}", key_condition(dialect, key))
        }
    }
}

fn assignments(dialect: Dialect, values: &ColumnValues) -> String {
    values
        .iter()
        .map(|(column, cell)| {
            format!(
                "{} = {}",
                quote_identifier(dialect, column),
                literal(dialect, cell)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn key_condition(dialect: Dialect, key: &ColumnValues) -> String {
    if key.is_empty() {
        return "1 = 0".to_string();
    }
    key.iter()
        .map(|(column, cell)| {
            let column = quote_identifier(dialect, column);
            match cell {
                Cell::Null => format!("{column} IS NULL"),
                cell => format!("{column} = {}", literal(dialect, cell)),
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn insert(dialect: Dialect, target: &str, values: &ColumnValues) -> String {
    if values.is_empty() {
        return match dialect {
            Dialect::Mysql => format!("INSERT INTO {target} () VALUES ()"),
            Dialect::Postgres | Dialect::Sqlite => {
                format!("INSERT INTO {target} DEFAULT VALUES")
            }
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
                format!("INSERT INTO {target} () VALUES ()")
            }
        };
    }
    let (columns, cells): (Vec<_>, Vec<_>) = values
        .iter()
        .map(|(column, cell)| (quote_identifier(dialect, column), literal(dialect, cell)))
        .unzip();
    format!(
        "INSERT INTO {target} ({}) VALUES ({})",
        columns.join(", "),
        cells.join(", ")
    )
}

pub(super) fn literal(dialect: Dialect, cell: &Cell) -> String {
    match cell {
        Cell::Null => "NULL".to_string(),
        Cell::Binary(_) => "raica_binary_value_is_not_editable".to_string(),
        Cell::Text(value) => text_literal(dialect, value),
    }
}

pub fn insert_head(dialect: Dialect, table: &TableRef, columns: &[&str]) -> String {
    let columns = columns
        .iter()
        .map(|column| quote_identifier(dialect, column))
        .collect::<Vec<_>>()
        .join(", ");
    let verb = match dialect {
        Dialect::Sqlite => "INSERT OR ABORT",
        Dialect::Postgres | Dialect::Mysql | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            "INSERT"
        }
    };
    format!("{verb} INTO {} ({columns})", qualified_name(dialect, table))
}

pub fn insert_rows<'a>(
    dialect: Dialect,
    head: &str,
    rows: impl Iterator<Item = &'a [Cell]>,
) -> String {
    if dialect == Dialect::Oracle {
        let target = head.strip_prefix("INSERT INTO ").unwrap_or(head);
        let mut statement = String::from("INSERT ALL\n");
        for cells in rows {
            let values: Vec<String> = cells.iter().map(|cell| literal(dialect, cell)).collect();
            statement.push_str(&format!("  INTO {target} VALUES ({})\n", values.join(", ")));
        }
        statement.push_str("SELECT 1 FROM DUAL");
        return statement;
    }
    let rows = rows
        .map(|cells| {
            let values: Vec<String> = cells.iter().map(|cell| literal(dialect, cell)).collect();
            format!("({})", values.join(", "))
        })
        .collect::<Vec<_>>()
        .join(",\n");
    format!("{head} VALUES\n{rows}")
}

pub fn text_literal(dialect: Dialect, value: &str) -> String {
    let quoted = value.replace('\'', "''");
    match dialect {
        Dialect::Oracle if value.is_empty() => "NULL".to_string(),
        Dialect::Oracle => format!("'{quoted}'"),
        Dialect::Postgres if value.contains('\\') => {
            format!("E'{}'", quoted.replace('\\', "\\\\"))
        }
        Dialect::Mysql => {
            let escaped = value
                .replace('\\', "\\\\")
                .replace('\'', "''")
                .replace('\0', "\\0")
                .replace('\u{1a}', "\\Z");
            format!("'{escaped}'")
        }
        Dialect::Sqlite if value.contains('\0') => {
            let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
            format!("CAST(x'{hex}' AS TEXT)")
        }
        Dialect::Postgres | Dialect::Sqlite | Dialect::Mongo | Dialect::Redis => {
            format!("'{quoted}'")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> TableRef {
        TableRef {
            schema: "public".into(),
            name: "user".into(),
        }
    }

    #[test]
    fn quotes_identifiers() {
        assert_eq!(quote_identifier(Dialect::Postgres, "a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_identifier(Dialect::Mysql, "a`b"), "`a``b`");
        assert_eq!(
            qualified_name(Dialect::Sqlite, &table()),
            "\"public\".\"user\""
        );
    }

    #[test]
    fn page_query_applies_filter_sort_offset_and_limit() {
        let request = PageRequest {
            table: table(),
            filter: Some(" WHERE id > 1 -- note ;".into()),
            sort: vec![
                Sort {
                    column: "id".into(),
                    descending: true,
                },
                Sort {
                    column: "name".into(),
                    descending: false,
                },
            ],
            offset: 20,
            limit: 10,
        };
        assert_eq!(
            page_query(Dialect::Postgres, &request),
            "SELECT * FROM \"public\".\"user\"\nWHERE (id > 1 -- note\n)\nORDER BY \"id\" DESC, \"name\" ASC\nLIMIT 10 OFFSET 20"
        );
        assert_eq!(
            count_query(Dialect::Postgres, &request),
            "SELECT COUNT(*) FROM \"public\".\"user\"\nWHERE (id > 1 -- note\n)"
        );
        assert_eq!(
            page_query(Dialect::Oracle, &request),
            "SELECT * FROM \"public\".\"user\"\nWHERE (id > 1 -- note\n)\nORDER BY \"id\" DESC, \"name\" ASC\nOFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY"
        );
        let plain = PageRequest {
            filter: Some("  ".into()),
            sort: Vec::new(),
            ..request
        };
        assert_eq!(
            page_query(Dialect::Mysql, &plain),
            "SELECT * FROM `public`.`user`\nLIMIT 10 OFFSET 20"
        );
        assert_eq!(
            page_query(Dialect::Oracle, &plain),
            "SELECT * FROM \"public\".\"user\"\nOFFSET 20 ROWS FETCH NEXT 10 ROWS ONLY"
        );
    }

    #[test]
    fn stable_order_breaks_ties_with_the_primary_key() {
        let by = |column: &str, descending| Sort {
            column: column.into(),
            descending,
        };
        assert_eq!(stable_order(&[], &["id"]), vec![by("id", false)]);
        assert_eq!(
            stable_order(&[by("city", true)], &["id", "part"]),
            vec![by("city", true), by("id", false), by("part", false)]
        );
        assert_eq!(
            stable_order(&[by("id", true)], &["id"]),
            vec![by("id", true)]
        );
        assert!(stable_order(&[], &[]).is_empty());
    }

    #[test]
    fn escapes_literals() {
        let hostile = Cell::text("a'; DROP TABLE t; --\\");
        assert_eq!(
            literal(Dialect::Postgres, &hostile),
            "E'a''; DROP TABLE t; --\\\\'"
        );
        assert_eq!(
            literal(Dialect::Mysql, &hostile),
            "'a''; DROP TABLE t; --\\\\'"
        );
        assert_eq!(
            literal(Dialect::Sqlite, &hostile),
            "'a''; DROP TABLE t; --\\'"
        );
        assert_eq!(
            literal(Dialect::Sqlite, &Cell::text("a\0")),
            "CAST(x'6100' AS TEXT)"
        );
        assert_eq!(literal(Dialect::Postgres, &Cell::Null), "NULL");
    }

    #[test]
    fn builds_change_statements() {
        let key = vec![
            ("id".to_string(), Cell::text("1")),
            ("b".to_string(), Cell::Null),
        ];
        let update = RowChange::Update {
            key: key.clone(),
            values: vec![("name".to_string(), Cell::Null)],
        };
        assert_eq!(
            change_statement(Dialect::Postgres, &table(), &update),
            "UPDATE \"public\".\"user\" SET \"name\" = NULL WHERE \"id\" = '1' AND \"b\" IS NULL"
        );
        assert_eq!(
            change_statement(
                Dialect::Mysql,
                &table(),
                &RowChange::Delete { key: Vec::new() }
            ),
            "DELETE FROM `public`.`user` WHERE 1 = 0"
        );
        let empty = RowChange::Insert { values: Vec::new() };
        assert_eq!(
            change_statement(Dialect::Sqlite, &table(), &empty),
            "INSERT INTO \"public\".\"user\" DEFAULT VALUES"
        );
        let insert = RowChange::Insert { values: key };
        assert_eq!(
            change_statement(Dialect::Mysql, &table(), &insert),
            "INSERT INTO `public`.`user` (`id`, `b`) VALUES ('1', NULL)"
        );
        assert_eq!(
            change_statement(Dialect::Oracle, &table(), &insert),
            "INSERT INTO \"public\".\"user\" (\"id\", \"b\") VALUES ('1', NULL)"
        );
        assert_eq!(
            change_statement(Dialect::Oracle, &table(), &empty),
            "INSERT INTO \"public\".\"user\" () VALUES ()"
        );
        assert_eq!(
            change_statement(Dialect::Oracle, &table(), &update),
            "UPDATE \"public\".\"user\" SET \"name\" = NULL WHERE \"id\" = '1' AND \"b\" IS NULL"
        );
        assert_eq!(key_condition(Dialect::Oracle, &Vec::new()), "1 = 0");
        assert_eq!(
            insert_head(Dialect::Oracle, &table(), &["id", "name"]),
            "INSERT INTO \"public\".\"user\" (\"id\", \"name\")"
        );
        let rows = [
            [Cell::text("1"), Cell::text("O'Brien")],
            [Cell::Null, Cell::text("")],
        ];
        assert_eq!(
            insert_rows(
                Dialect::Oracle,
                &insert_head(Dialect::Oracle, &table(), &["id", "name"]),
                rows.iter().map(|row| row.as_slice())
            ),
            "INSERT ALL\n  INTO \"public\".\"user\" (\"id\", \"name\") VALUES ('1', 'O''Brien')\n  INTO \"public\".\"user\" (\"id\", \"name\") VALUES (NULL, NULL)\nSELECT 1 FROM DUAL"
        );
    }
}
