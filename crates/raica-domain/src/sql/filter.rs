use crate::{Cell, Column, ColumnKind, Dialect, Error, Refusal, Result, Sort};

use super::{
    Risk, condition, first_word, order_clause, quote_identifier, risk_of, statements, text_literal,
};

pub fn repeated_column(dialect: Dialect, columns: &[Column]) -> Option<&str> {
    let same = |a: &str, b: &str| match dialect {
        Dialect::Postgres | Dialect::Mongo | Dialect::Redis => a == b,
        Dialect::Mysql | Dialect::Sqlite | Dialect::Oracle => a.eq_ignore_ascii_case(b),
    };
    columns.iter().enumerate().find_map(|(index, column)| {
        columns[..index]
            .iter()
            .any(|earlier| same(&earlier.name, &column.name))
            .then_some(column.name.as_str())
    })
}

pub fn can_filter(dialect: Dialect, statement: &str) -> bool {
    risk_of(statement, dialect) == Risk::Read
        && first_word(statement, dialect).is_some_and(|word| word == "SELECT" || word == "WITH")
}

pub fn can_rerun(dialect: Dialect, statement: &str) -> bool {
    statements(statement, dialect).len() == 1
        && risk_of(statement, dialect) == Risk::Read
        && first_word(statement, dialect).is_some_and(|word| {
            matches!(
                word.trim_start_matches('('),
                "" | "SELECT"
                    | "WITH"
                    | "VALUES"
                    | "TABLE"
                    | "SHOW"
                    | "EXPLAIN"
                    | "DESCRIBE"
                    | "DESC"
                    | "PRAGMA"
            )
        })
}

pub fn result_query(
    dialect: Dialect,
    statement: &str,
    filter: &str,
    sort: &[Sort],
) -> Result<String> {
    let filter = condition(filter);
    if filter.is_none() && sort.is_empty() {
        return Ok(statement.to_string());
    }
    if matches!(dialect, Dialect::Mongo | Dialect::Redis) {
        return Err(Error::Refused(Refusal::UnsafeFilter));
    }
    let alias = match dialect {
        Dialect::Oracle => "raica_filter",
        Dialect::Postgres | Dialect::Mysql | Dialect::Sqlite | Dialect::Mongo | Dialect::Redis => {
            "AS raica_filter"
        }
    };
    let mut query = format!("SELECT * FROM (\n{statement}\n) {alias}");
    if let Some(filter) = filter {
        query.push_str(&format!("\nWHERE ({filter}\n)"));
    }
    query.push_str(&order_clause(dialect, sort));
    if statements(&query, dialect).len() != 1 || risk_of(&query, dialect) != Risk::Read {
        return Err(Error::Refused(Refusal::UnsafeFilter));
    }
    Ok(query)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOperator {
    Equals,
    NotEquals,
    Greater,
    Less,
    IsNull,
    IsNotNull,
}

impl FilterOperator {
    pub const ALL: [FilterOperator; 6] = [
        FilterOperator::Equals,
        FilterOperator::NotEquals,
        FilterOperator::Greater,
        FilterOperator::Less,
        FilterOperator::IsNull,
        FilterOperator::IsNotNull,
    ];
}

pub fn value_filter(
    dialect: Dialect,
    column: &Column,
    cell: &Cell,
    operator: FilterOperator,
) -> Option<String> {
    use FilterOperator::*;
    let name = quote_identifier(dialect, &column.name);
    let is_null = || Some(format!("{name} IS NULL"));
    let is_not_null = || Some(format!("{name} IS NOT NULL"));
    if dialect == Dialect::Oracle && matches!(cell, Cell::Text(text) if text.is_empty()) {
        return match operator {
            Equals => is_null(),
            NotEquals => is_not_null(),
            _ => None,
        };
    }
    let value = match (operator, cell) {
        (IsNull, _) | (Equals, Cell::Null) => return is_null(),
        (IsNotNull, _) | (NotEquals, Cell::Null) => return is_not_null(),
        (_, Cell::Text(value)) if compares_unquoted(dialect, column.kind, value) => {
            value.to_string()
        }
        (_, Cell::Text(value)) => single_line_literal(dialect, value),
        (_, Cell::Null | Cell::Binary(_)) => return None,
    };
    let subject = match (dialect, column.kind) {
        (Dialect::Postgres, ColumnKind::Json) => format!("{name}::text"),
        (Dialect::Mysql, ColumnKind::Json) => format!("CAST({name} AS CHAR)"),
        (
            Dialect::Postgres
            | Dialect::Mysql
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis,
            _,
        ) => name.clone(),
    };
    Some(match operator {
        Equals => format!("{subject} = {value}"),
        NotEquals => format!("({subject} <> {value} OR {name} IS NULL)"),
        Greater => format!("{subject} > {value}"),
        Less => format!("{subject} < {value}"),
        IsNull | IsNotNull => return None,
    })
}

pub fn key_filter(dialect: Dialect, key: &[(String, Cell)]) -> Option<String> {
    let parts = key
        .iter()
        .map(|(column, cell)| {
            let name = quote_identifier(dialect, column);
            match cell {
                Cell::Null => Some(format!("{name} IS NULL")),
                Cell::Text(value) => {
                    Some(format!("{name} = {}", single_line_literal(dialect, value)))
                }
                Cell::Binary(_) => None,
            }
        })
        .collect::<Option<Vec<_>>>()?;
    (!parts.is_empty()).then(|| parts.join(" AND "))
}

pub fn narrow_filter(existing: &str, clause: &str) -> String {
    match condition(existing) {
        Some(existing) if existing != clause => format!("({existing}) AND {clause}"),
        _ => clause.to_string(),
    }
}

fn compares_unquoted(dialect: Dialect, kind: ColumnKind, value: &str) -> bool {
    dialect.rules().ignores_name_case
        && kind == ColumnKind::Number
        && value.starts_with(|first: char| first.is_ascii_digit() || first == '-')
        && value
            .chars()
            .all(|next| next.is_ascii_digit() || "+-.eE".contains(next))
        && value.parse::<f64>().is_ok()
}

fn single_line_literal(dialect: Dialect, value: &str) -> String {
    if !value.chars().any(char::is_control) {
        return text_literal(dialect, value);
    }
    let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
    match dialect {
        Dialect::Postgres => format!("convert_from(decode('{hex}', 'hex'), 'UTF8')"),
        Dialect::Mysql => format!("CONVERT(X'{hex}' USING utf8mb4)"),
        Dialect::Sqlite => format!("CAST(x'{hex}' AS TEXT)"),
        Dialect::Oracle => oracle_control_literal(value),
        Dialect::Mongo | Dialect::Redis => text_literal(dialect, value),
    }
}

fn oracle_control_literal(value: &str) -> String {
    let mut parts = Vec::new();
    let mut plain = String::new();
    for c in value.chars() {
        if c.is_control() {
            if !plain.is_empty() {
                parts.push(text_literal(Dialect::Oracle, &plain));
                plain.clear();
            }
            parts.push(format!("CHR({})", c as u32));
        } else {
            plain.push(c);
        }
    }
    if !plain.is_empty() {
        parts.push(text_literal(Dialect::Oracle, &plain));
    }
    parts.join(" || ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, kind: ColumnKind) -> Column {
        Column {
            name: name.into(),
            type_name: String::new(),
            kind,
        }
    }

    #[test]
    fn a_hostile_value_stays_inside_its_literal() {
        let cell = Cell::text("x' OR '1'='1");
        assert_eq!(
            value_filter(
                Dialect::Postgres,
                &column("na\"me", ColumnKind::Text),
                &cell,
                FilterOperator::Equals
            )
            .unwrap(),
            "\"na\"\"me\" = 'x'' OR ''1''=''1'"
        );
        assert_eq!(
            value_filter(
                Dialect::Mysql,
                &column("note", ColumnKind::Text),
                &Cell::text("a\\' --"),
                FilterOperator::Equals
            )
            .unwrap(),
            "`note` = 'a\\\\'' --'"
        );
    }

    #[test]
    fn excluding_keeps_null_rows_and_null_has_its_own_operator() {
        let note = column("note", ColumnKind::Text);
        assert_eq!(
            value_filter(
                Dialect::Sqlite,
                &note,
                &Cell::text("a"),
                FilterOperator::NotEquals
            )
            .unwrap(),
            "(\"note\" <> 'a' OR \"note\" IS NULL)"
        );
        assert_eq!(
            value_filter(
                Dialect::Sqlite,
                &note,
                &Cell::Null,
                FilterOperator::NotEquals
            )
            .unwrap(),
            "\"note\" IS NOT NULL"
        );
        assert_eq!(
            value_filter(
                Dialect::Sqlite,
                &note,
                &Cell::Binary(3),
                FilterOperator::Equals
            ),
            None
        );
    }

    #[test]
    fn comparison_and_null_operators_cover_the_menu() {
        let id = column("id", ColumnKind::Number);
        let filter = |cell: &Cell, operator| value_filter(Dialect::Postgres, &id, cell, operator);
        let five = Cell::text("5");
        assert_eq!(
            filter(&five, FilterOperator::Greater).unwrap(),
            "\"id\" > '5'"
        );
        assert_eq!(filter(&five, FilterOperator::Less).unwrap(), "\"id\" < '5'");
        assert_eq!(
            filter(&five, FilterOperator::IsNull).unwrap(),
            "\"id\" IS NULL"
        );
        assert_eq!(
            filter(&Cell::Binary(1), FilterOperator::IsNotNull).unwrap(),
            "\"id\" IS NOT NULL"
        );
        assert_eq!(filter(&Cell::Null, FilterOperator::Greater), None);
    }

    #[test]
    fn numbers_are_bare_where_a_quoted_one_would_not_match_a_computed_column() {
        let total = column("total", ColumnKind::Number);
        let filter = |dialect, text: &str| {
            value_filter(dialect, &total, &Cell::text(text), FilterOperator::Equals).unwrap()
        };
        for dialect in [Dialect::Sqlite, Dialect::Mysql] {
            let quoted = quote_identifier(dialect, "total");
            for number in ["12", "-3.5", "1e+20", "9007199254740993"] {
                assert_eq!(filter(dialect, number), format!("{quoted} = {number}"));
            }
            for other in ["inf", "NaN", "--1", "1-2", "0x10", ""] {
                assert_eq!(filter(dialect, other), format!("{quoted} = '{other}'"));
            }
        }
        assert_eq!(filter(Dialect::Postgres, "12"), "\"total\" = '12'");
    }

    #[test]
    fn a_foreign_key_jump_filters_every_key_column() {
        let key = |second: Cell| {
            vec![
                ("a".to_string(), Cell::text("1")),
                ("b".to_string(), second),
            ]
        };
        assert_eq!(
            key_filter(Dialect::Mysql, &key(Cell::Null)).unwrap(),
            "`a` = '1' AND `b` IS NULL"
        );
        assert_eq!(key_filter(Dialect::Mysql, &key(Cell::Binary(2))), None);
        assert_eq!(key_filter(Dialect::Mysql, &[]), None);
    }

    #[test]
    fn control_characters_never_reach_the_single_line_filter_box() {
        for dialect in [Dialect::Postgres, Dialect::Mysql, Dialect::Sqlite] {
            let clause = value_filter(
                dialect,
                &column("note", ColumnKind::Text),
                &Cell::text("a\nb'"),
                FilterOperator::Equals,
            )
            .unwrap();
            assert!(!clause.contains('\n'));
            assert!(clause.contains("610a6227"));
        }
    }

    #[test]
    fn narrowing_keeps_the_existing_condition_grouped() {
        assert_eq!(narrow_filter("", "a = 1"), "a = 1");
        assert_eq!(
            narrow_filter("WHERE b = 2 OR c = 3;", "a = 1"),
            "(b = 2 OR c = 3) AND a = 1"
        );
        assert_eq!(narrow_filter("a = 1", "a = 1"), "a = 1");
    }

    #[test]
    fn sorting_a_result_wraps_it_and_keeps_the_filter() {
        let sort = [Sort {
            column: "na\"me".into(),
            descending: true,
        }];
        assert_eq!(
            result_query(
                Dialect::Postgres,
                "select * from t order by id",
                "id > 1",
                &sort
            )
            .unwrap(),
            "SELECT * FROM (\nselect * from t order by id\n) AS raica_filter\nWHERE (id > 1\n)\nORDER BY \"na\"\"me\" DESC"
        );
        assert_eq!(
            result_query(Dialect::Mysql, "select 1 as a", "", &sort).unwrap(),
            "SELECT * FROM (\nselect 1 as a\n) AS raica_filter\nORDER BY `na\"me` DESC"
        );
    }

    #[test]
    fn finds_the_column_name_that_repeats() {
        let columns = [
            column("id", ColumnKind::Number),
            column("Name", ColumnKind::Text),
            column("name", ColumnKind::Text),
        ];
        assert_eq!(repeated_column(Dialect::Postgres, &columns), None);
        assert_eq!(repeated_column(Dialect::Mysql, &columns), Some("name"));
        assert_eq!(repeated_column(Dialect::Sqlite, &columns[..2]), None);
    }

    #[test]
    fn only_a_single_read_that_returns_rows_can_be_run_again() {
        for statement in [
            "select * from t",
            "  -- note\nwith x as (select 1) select * from x",
            "(select 1) union (select 2)",
            "show tables",
        ] {
            assert!(can_rerun(Dialect::Mysql, statement), "{statement}");
        }
        for statement in [
            "delete from t where id = 1 returning *",
            "with gone as (delete from t returning *) select * from gone",
            "select nextval('s')",
            "select * into copy from t",
            "explain analyze delete from t",
            "select 1; select 2",
            "begin",
            "set search_path to a",
            "call refresh()",
        ] {
            assert!(!can_rerun(Dialect::Postgres, statement), "{statement}");
        }
    }

    #[test]
    fn a_result_is_filtered_by_wrapping_a_read() {
        let statement = "select id from t order by id -- newest";
        assert!(can_filter(Dialect::Postgres, statement));
        assert!(!can_filter(Dialect::Postgres, "delete from t"));
        assert!(!can_filter(Dialect::Postgres, "show tables"));
        assert_eq!(
            result_query(Dialect::Postgres, statement, "where id > 1", &[]).unwrap(),
            "SELECT * FROM (\nselect id from t order by id -- newest\n) AS raica_filter\nWHERE (id > 1\n)"
        );
        assert_eq!(
            result_query(Dialect::Postgres, statement, "  ", &[]).unwrap(),
            statement
        );
        assert!(
            result_query(
                Dialect::Postgres,
                statement,
                "true); delete from t; --",
                &[]
            )
            .is_err()
        );
    }

    #[test]
    fn oracle_filters_use_oracle_literals_and_table_aliases() {
        let note = column("na\"me", ColumnKind::Text);
        assert_eq!(
            value_filter(
                Dialect::Oracle,
                &note,
                &Cell::text("x' OR '1'='1"),
                FilterOperator::Equals
            )
            .unwrap(),
            "\"na\"\"me\" = 'x'' OR ''1''=''1'"
        );
        assert_eq!(
            value_filter(
                Dialect::Oracle,
                &note,
                &Cell::text(""),
                FilterOperator::Equals
            )
            .unwrap(),
            "\"na\"\"me\" IS NULL"
        );
        assert_eq!(
            value_filter(
                Dialect::Oracle,
                &note,
                &Cell::text(""),
                FilterOperator::NotEquals
            )
            .unwrap(),
            "\"na\"\"me\" IS NOT NULL"
        );
        let clause = value_filter(
            Dialect::Oracle,
            &column("note", ColumnKind::Text),
            &Cell::text("a\nb'"),
            FilterOperator::Equals,
        )
        .unwrap();
        assert_eq!(clause, "\"note\" = 'a' || CHR(10) || 'b'''");
        assert_eq!(
            result_query(
                Dialect::Oracle,
                "select id from t order by id",
                "where id > 1",
                &[]
            )
            .unwrap(),
            "SELECT * FROM (\nselect id from t order by id\n) raica_filter\nWHERE (id > 1\n)"
        );
        let columns = [
            column("id", ColumnKind::Number),
            column("Name", ColumnKind::Text),
            column("name", ColumnKind::Text),
        ];
        assert_eq!(repeated_column(Dialect::Oracle, &columns), Some("name"));
        let total = column("total", ColumnKind::Number);
        assert_eq!(
            value_filter(
                Dialect::Oracle,
                &total,
                &Cell::text("-3.5"),
                FilterOperator::Equals
            )
            .unwrap(),
            "\"total\" = -3.5"
        );
    }

    #[test]
    fn mongo_and_redis_filters_never_wrap_their_statements() {
        let sort = [Sort {
            column: "id".into(),
            descending: false,
        }];
        for (dialect, statement) in [
            (Dialect::Mongo, r#"{"collection":"users","filter":{"a":1}}"#),
            (Dialect::Redis, "GET key"),
        ] {
            assert!(!can_filter(dialect, statement), "{dialect:?}");
            assert!(!can_rerun(dialect, statement), "{dialect:?}");
            assert_eq!(
                result_query(dialect, statement, "  ", &[]).unwrap(),
                statement
            );
            assert_eq!(
                result_query(dialect, statement, "id > 1", &[]),
                Err(Error::Refused(Refusal::UnsafeFilter))
            );
            assert_eq!(
                result_query(dialect, statement, "", &sort),
                Err(Error::Refused(Refusal::UnsafeFilter))
            );
        }
        let columns = [
            column("id", ColumnKind::Number),
            column("Name", ColumnKind::Text),
            column("name", ColumnKind::Text),
        ];
        for dialect in [Dialect::Mongo, Dialect::Redis] {
            assert_eq!(repeated_column(dialect, &columns), None);
            let same = [
                column("name", ColumnKind::Text),
                column("name", ColumnKind::Text),
            ];
            assert_eq!(repeated_column(dialect, &same), Some("name"));
        }
    }
}
