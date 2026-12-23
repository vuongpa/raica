use crate::{Cell, Column, ColumnKind, Engine, Error, Refusal, Result};

use super::{Risk, condition, first_word, quote_identifier, risk_of, statements, text_literal};

pub fn can_filter(engine: Engine, statement: &str) -> bool {
    risk_of(statement, engine) == Risk::Read
        && first_word(statement, engine).is_some_and(|word| word == "SELECT" || word == "WITH")
}

pub fn can_rerun(engine: Engine, statement: &str) -> bool {
    statements(statement, engine).len() == 1
        && risk_of(statement, engine) == Risk::Read
        && first_word(statement, engine).is_some_and(|word| {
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

pub fn filtered_query(engine: Engine, statement: &str, filter: &str) -> Result<String> {
    let Some(filter) = condition(filter) else {
        return Ok(statement.to_string());
    };
    let query = format!("SELECT * FROM (\n{statement}\n) AS raica_filter\nWHERE ({filter}\n)");
    if statements(&query, engine).len() != 1 || risk_of(&query, engine) != Risk::Read {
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
    engine: Engine,
    column: &Column,
    cell: &Cell,
    operator: FilterOperator,
) -> Option<String> {
    use FilterOperator::*;
    let name = quote_identifier(engine, &column.name);
    let is_null = || Some(format!("{name} IS NULL"));
    let is_not_null = || Some(format!("{name} IS NOT NULL"));
    let value = match (operator, cell) {
        (IsNull, _) | (Equals, Cell::Null) => return is_null(),
        (IsNotNull, _) | (NotEquals, Cell::Null) => return is_not_null(),
        (_, Cell::Text(value)) => single_line_literal(engine, value),
        (_, Cell::Null | Cell::Binary(_)) => return None,
    };
    let subject = match (engine, column.kind) {
        (Engine::Postgres, ColumnKind::Json) => format!("{name}::text"),
        (Engine::Mysql, ColumnKind::Json) => format!("CAST({name} AS CHAR)"),
        _ => name.clone(),
    };
    Some(match operator {
        Equals => format!("{subject} = {value}"),
        NotEquals => format!("({subject} <> {value} OR {name} IS NULL)"),
        Greater => format!("{subject} > {value}"),
        Less => format!("{subject} < {value}"),
        IsNull | IsNotNull => return None,
    })
}

pub fn key_filter(engine: Engine, key: &[(String, Cell)]) -> Option<String> {
    let parts = key
        .iter()
        .map(|(column, cell)| {
            let name = quote_identifier(engine, column);
            match cell {
                Cell::Null => Some(format!("{name} IS NULL")),
                Cell::Text(value) => {
                    Some(format!("{name} = {}", single_line_literal(engine, value)))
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

fn single_line_literal(engine: Engine, value: &str) -> String {
    if !value.chars().any(char::is_control) {
        return text_literal(engine, value);
    }
    let hex: String = value.bytes().map(|byte| format!("{byte:02x}")).collect();
    match engine {
        Engine::Postgres => format!("convert_from(decode('{hex}', 'hex'), 'UTF8')"),
        Engine::Mysql => format!("CONVERT(X'{hex}' USING utf8mb4)"),
        Engine::Sqlite => format!("CAST(x'{hex}' AS TEXT)"),
    }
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
                Engine::Postgres,
                &column("na\"me", ColumnKind::Text),
                &cell,
                FilterOperator::Equals
            )
            .unwrap(),
            "\"na\"\"me\" = 'x'' OR ''1''=''1'"
        );
        assert_eq!(
            value_filter(
                Engine::Mysql,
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
                Engine::Sqlite,
                &note,
                &Cell::text("a"),
                FilterOperator::NotEquals
            )
            .unwrap(),
            "(\"note\" <> 'a' OR \"note\" IS NULL)"
        );
        assert_eq!(
            value_filter(
                Engine::Sqlite,
                &note,
                &Cell::Null,
                FilterOperator::NotEquals
            )
            .unwrap(),
            "\"note\" IS NOT NULL"
        );
        assert_eq!(
            value_filter(
                Engine::Sqlite,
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
        let filter = |cell: &Cell, operator| value_filter(Engine::Postgres, &id, cell, operator);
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
    fn a_foreign_key_jump_filters_every_key_column() {
        let key = |second: Cell| {
            vec![
                ("a".to_string(), Cell::text("1")),
                ("b".to_string(), second),
            ]
        };
        assert_eq!(
            key_filter(Engine::Mysql, &key(Cell::Null)).unwrap(),
            "`a` = '1' AND `b` IS NULL"
        );
        assert_eq!(key_filter(Engine::Mysql, &key(Cell::Binary(2))), None);
        assert_eq!(key_filter(Engine::Mysql, &[]), None);
    }

    #[test]
    fn control_characters_never_reach_the_single_line_filter_box() {
        for engine in [Engine::Postgres, Engine::Mysql, Engine::Sqlite] {
            let clause = value_filter(
                engine,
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
    fn only_a_single_read_that_returns_rows_can_be_run_again() {
        for statement in [
            "select * from t",
            "  -- note\nwith x as (select 1) select * from x",
            "(select 1) union (select 2)",
            "show tables",
        ] {
            assert!(can_rerun(Engine::Mysql, statement), "{statement}");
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
            assert!(!can_rerun(Engine::Postgres, statement), "{statement}");
        }
    }

    #[test]
    fn a_result_is_filtered_by_wrapping_a_read() {
        let statement = "select id from t order by id -- newest";
        assert!(can_filter(Engine::Postgres, statement));
        assert!(!can_filter(Engine::Postgres, "delete from t"));
        assert!(!can_filter(Engine::Postgres, "show tables"));
        assert_eq!(
            filtered_query(Engine::Postgres, statement, "where id > 1").unwrap(),
            "SELECT * FROM (\nselect id from t order by id -- newest\n) AS raica_filter\nWHERE (id > 1\n)"
        );
        assert_eq!(
            filtered_query(Engine::Postgres, statement, "  ").unwrap(),
            statement
        );
        assert!(filtered_query(Engine::Postgres, statement, "true); delete from t; --").is_err());
    }
}
