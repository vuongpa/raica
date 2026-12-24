use crate::{Cell, ColumnValues, Engine, PageRequest, RowChange, Sort, TableRef};

pub fn quote_identifier(engine: Engine, identifier: &str) -> String {
    match engine {
        Engine::Mysql => format!("`{}`", identifier.replace('`', "``")),
        Engine::Postgres | Engine::Sqlite => format!("\"{}\"", identifier.replace('"', "\"\"")),
    }
}

pub fn qualified_name(engine: Engine, table: &TableRef) -> String {
    let name = quote_identifier(engine, &table.name);
    if table.schema.is_empty() {
        name
    } else {
        format!("{}.{name}", quote_identifier(engine, &table.schema))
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

fn selection(engine: Engine, columns: &str, request: &PageRequest) -> String {
    let mut query = format!(
        "SELECT {columns} FROM {}",
        qualified_name(engine, &request.table)
    );
    if let Some(filter) = request.filter.as_deref().and_then(condition) {
        query.push_str(&format!("\nWHERE ({filter}\n)"));
    }
    query
}

pub fn count_query(engine: Engine, request: &PageRequest) -> String {
    selection(engine, "COUNT(*)", request)
}

pub(super) fn order_clause(engine: Engine, sort: &[Sort]) -> String {
    if sort.is_empty() {
        return String::new();
    }
    let order: Vec<String> = sort
        .iter()
        .map(|sort| {
            let direction = if sort.descending { "DESC" } else { "ASC" };
            format!("{} {direction}", quote_identifier(engine, &sort.column))
        })
        .collect();
    format!("\nORDER BY {}", order.join(", "))
}

pub fn full_query(engine: Engine, request: &PageRequest) -> String {
    let mut query = selection(engine, "*", request);
    query.push_str(&order_clause(engine, &request.sort));
    query
}

pub fn page_query(engine: Engine, request: &PageRequest) -> String {
    let mut query = full_query(engine, request);
    query.push_str(&format!(
        "\nLIMIT {} OFFSET {}",
        request.limit, request.offset
    ));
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

pub fn change_statement(engine: Engine, table: &TableRef, change: &RowChange) -> String {
    let target = qualified_name(engine, table);
    match change {
        RowChange::Update { key, values } => format!(
            "UPDATE {target} SET {} WHERE {}",
            assignments(engine, values),
            key_condition(engine, key)
        ),
        RowChange::Insert { values } => insert(engine, &target, values),
        RowChange::Delete { key } => {
            format!("DELETE FROM {target} WHERE {}", key_condition(engine, key))
        }
    }
}

fn assignments(engine: Engine, values: &ColumnValues) -> String {
    values
        .iter()
        .map(|(column, cell)| {
            format!(
                "{} = {}",
                quote_identifier(engine, column),
                literal(engine, cell)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn key_condition(engine: Engine, key: &ColumnValues) -> String {
    if key.is_empty() {
        return "1 = 0".to_string();
    }
    key.iter()
        .map(|(column, cell)| {
            let column = quote_identifier(engine, column);
            match cell {
                Cell::Null => format!("{column} IS NULL"),
                cell => format!("{column} = {}", literal(engine, cell)),
            }
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn insert(engine: Engine, target: &str, values: &ColumnValues) -> String {
    if values.is_empty() {
        return match engine {
            Engine::Mysql => format!("INSERT INTO {target} () VALUES ()"),
            Engine::Postgres | Engine::Sqlite => format!("INSERT INTO {target} DEFAULT VALUES"),
        };
    }
    let (columns, cells): (Vec<_>, Vec<_>) = values
        .iter()
        .map(|(column, cell)| (quote_identifier(engine, column), literal(engine, cell)))
        .unzip();
    format!(
        "INSERT INTO {target} ({}) VALUES ({})",
        columns.join(", "),
        cells.join(", ")
    )
}

pub(super) fn literal(engine: Engine, cell: &Cell) -> String {
    match cell {
        Cell::Null => "NULL".to_string(),
        Cell::Binary(_) => "raica_binary_value_is_not_editable".to_string(),
        Cell::Text(value) => text_literal(engine, value),
    }
}

pub fn insert_head(engine: Engine, table: &TableRef, columns: &[&str]) -> String {
    let columns = columns
        .iter()
        .map(|column| quote_identifier(engine, column))
        .collect::<Vec<_>>()
        .join(", ");
    let verb = match engine {
        Engine::Sqlite => "INSERT OR ABORT",
        Engine::Postgres | Engine::Mysql => "INSERT",
    };
    format!("{verb} INTO {} ({columns})", qualified_name(engine, table))
}

pub fn insert_rows<'a>(
    engine: Engine,
    head: &str,
    rows: impl Iterator<Item = &'a [Cell]>,
) -> String {
    let rows = rows
        .map(|cells| {
            let values: Vec<String> = cells.iter().map(|cell| literal(engine, cell)).collect();
            format!("({})", values.join(", "))
        })
        .collect::<Vec<_>>()
        .join(",\n");
    format!("{head} VALUES\n{rows}")
}

pub fn text_literal(engine: Engine, value: &str) -> String {
    let quoted = value.replace('\'', "''");
    match engine {
        Engine::Postgres if value.contains('\\') => {
            format!("E'{}'", quoted.replace('\\', "\\\\"))
        }
        Engine::Mysql => {
            let escaped = value
                .replace('\\', "\\\\")
                .replace('\'', "''")
                .replace('\0', "\\0")
                .replace('\u{1a}', "\\Z");
            format!("'{escaped}'")
        }
        Engine::Sqlite if value.contains('\0') => {
            let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
            format!("CAST(x'{hex}' AS TEXT)")
        }
        Engine::Postgres | Engine::Sqlite => format!("'{quoted}'"),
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
        assert_eq!(quote_identifier(Engine::Postgres, "a\"b"), "\"a\"\"b\"");
        assert_eq!(quote_identifier(Engine::Mysql, "a`b"), "`a``b`");
        assert_eq!(
            qualified_name(Engine::Sqlite, &table()),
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
            page_query(Engine::Postgres, &request),
            "SELECT * FROM \"public\".\"user\"\nWHERE (id > 1 -- note\n)\nORDER BY \"id\" DESC, \"name\" ASC\nLIMIT 10 OFFSET 20"
        );
        assert_eq!(
            count_query(Engine::Postgres, &request),
            "SELECT COUNT(*) FROM \"public\".\"user\"\nWHERE (id > 1 -- note\n)"
        );
        let plain = PageRequest {
            filter: Some("  ".into()),
            sort: Vec::new(),
            ..request
        };
        assert_eq!(
            page_query(Engine::Mysql, &plain),
            "SELECT * FROM `public`.`user`\nLIMIT 10 OFFSET 20"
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
            literal(Engine::Postgres, &hostile),
            "E'a''; DROP TABLE t; --\\\\'"
        );
        assert_eq!(
            literal(Engine::Mysql, &hostile),
            "'a''; DROP TABLE t; --\\\\'"
        );
        assert_eq!(
            literal(Engine::Sqlite, &hostile),
            "'a''; DROP TABLE t; --\\'"
        );
        assert_eq!(
            literal(Engine::Sqlite, &Cell::text("a\0")),
            "CAST(x'6100' AS TEXT)"
        );
        assert_eq!(literal(Engine::Postgres, &Cell::Null), "NULL");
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
            change_statement(Engine::Postgres, &table(), &update),
            "UPDATE \"public\".\"user\" SET \"name\" = NULL WHERE \"id\" = '1' AND \"b\" IS NULL"
        );
        assert_eq!(
            change_statement(
                Engine::Mysql,
                &table(),
                &RowChange::Delete { key: Vec::new() }
            ),
            "DELETE FROM `public`.`user` WHERE 1 = 0"
        );
        let empty = RowChange::Insert { values: Vec::new() };
        assert_eq!(
            change_statement(Engine::Sqlite, &table(), &empty),
            "INSERT INTO \"public\".\"user\" DEFAULT VALUES"
        );
        let insert = RowChange::Insert { values: key };
        assert_eq!(
            change_statement(Engine::Mysql, &table(), &insert),
            "INSERT INTO `public`.`user` (`id`, `b`) VALUES ('1', NULL)"
        );
    }
}
