use serde_json::{Map, Value};

use super::{
    lex::{Kind, tokens},
    risk::{Risk, risk_of},
};
use crate::{Cell, Column, ColumnKind, Dialect, Error, ErrorAt, ResultSet};

const PG_NAMED: [&str; 16] = [
    "Node Type",
    "Join Type",
    "Relation Name",
    "Alias",
    "Index Name",
    "CTE Name",
    "Subplan Name",
    "Parent Relationship",
    "Plans",
    "Plan Rows",
    "Plan Width",
    "Startup Cost",
    "Total Cost",
    "Parallel Aware",
    "Async Capable",
    "Disabled",
];

const MYSQL_NAMED: [&str; 6] = [
    "table_name",
    "access_type",
    "key",
    "rows_examined_per_scan",
    "rows",
    "cost",
];

fn prefix(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Postgres => "EXPLAIN (FORMAT JSON) ",
        Dialect::Mysql => "EXPLAIN FORMAT=JSON ",
        Dialect::Sqlite => "EXPLAIN QUERY PLAN ",
        Dialect::Oracle | Dialect::Mongo | Dialect::Redis => "",
    }
}

pub fn explain_of(statement: &str, dialect: Dialect) -> Option<String> {
    if matches!(dialect, Dialect::Oracle | Dialect::Mongo | Dialect::Redis) {
        return None;
    }
    let word = tokens(statement, dialect)
        .into_iter()
        .find(|token| token.kind == Kind::Word)
        .map(|token| statement[token.range].to_ascii_uppercase())?;
    let plannable = matches!(
        (dialect, word.as_str()),
        (_, "SELECT" | "WITH" | "INSERT" | "UPDATE" | "DELETE")
            | (Dialect::Postgres, "MERGE" | "VALUES" | "TABLE")
            | (Dialect::Mysql, "REPLACE" | "TABLE")
            | (Dialect::Sqlite, "REPLACE" | "VALUES")
    );
    let explained = format!("{}{statement}", prefix(dialect));
    (plannable && risk_of(&explained, dialect) == Risk::Read).then_some(explained)
}

pub fn error_in_explained(failure: Error, dialect: Dialect) -> Error {
    match failure {
        Error::QueryAt {
            message,
            at: ErrorAt::Offset(offset),
        } => Error::QueryAt {
            message,
            at: ErrorAt::Offset(offset.saturating_sub(prefix(dialect).len())),
        },
        other => other,
    }
}

struct Node {
    depth: usize,
    label: String,
    rows: Cell,
    cost: Cell,
    details: String,
}

pub fn plan_of(dialect: Dialect, raw: &ResultSet) -> Option<ResultSet> {
    let mut nodes = Vec::new();
    match dialect {
        Dialect::Sqlite => sqlite(raw, &mut nodes)?,
        Dialect::Postgres => {
            for plan in document(raw)?.as_array()? {
                postgres(plan.get("Plan")?.as_object()?, 0, &mut nodes);
            }
        }
        Dialect::Mysql => {
            for (name, value) in document(raw)?.as_object()? {
                mysql(name, value, 0, &mut nodes);
            }
        }
        Dialect::Oracle | Dialect::Mongo | Dialect::Redis => return None,
    }
    let estimated = dialect.rules().estimates_plans;
    let column = |name: &str, kind| Column {
        name: name.to_string(),
        type_name: String::new(),
        kind,
    };
    let mut columns = vec![column("node", ColumnKind::Text)];
    if estimated {
        columns.extend([
            column("rows", ColumnKind::Number),
            column("cost", ColumnKind::Number),
            column("details", ColumnKind::Text),
        ]);
    }
    let rows = nodes
        .into_iter()
        .map(|node| {
            let branch = match node.depth {
                0 => String::new(),
                depth => format!("{}└─ ", "      ".repeat(depth - 1)),
            };
            let mut row = vec![Cell::text(format!("{branch}{}", node.label))];
            if estimated {
                row.extend([node.rows, node.cost, Cell::text(node.details)]);
            }
            row
        })
        .collect();
    Some(ResultSet {
        columns,
        rows,
        truncated: false,
    })
}

fn document(raw: &ResultSet) -> Option<Value> {
    serde_json::from_str(raw.rows.first()?.first()?.as_text()?).ok()
}

fn plain(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Bool(flag) => Some(flag.to_string()),
        Value::Array(items) if items.iter().all(|item| !item.is_object()) => Some(
            items
                .iter()
                .filter_map(plain)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        _ => None,
    }
}

fn number(value: Option<&Value>) -> Cell {
    value.and_then(plain).map_or(Cell::Null, Cell::text)
}

fn details(object: &Map<String, Value>, named: &[&str]) -> String {
    object
        .iter()
        .filter(|(key, value)| !named.contains(&key.as_str()) && **value != Value::Bool(false))
        .filter_map(|(key, value)| Some(format!("{key}: {}", plain(value)?)))
        .collect::<Vec<_>>()
        .join("; ")
}

fn postgres(plan: &Map<String, Value>, depth: usize, nodes: &mut Vec<Node>) {
    let text = |key: &str| plan.get(key).and_then(Value::as_str);
    let mut label = text("Node Type").unwrap_or_default().to_string();
    if let Some(join) = text("Join Type").filter(|join| *join != "Inner") {
        label = format!("{label} ({join})");
    }
    if let Some(index) = text("Index Name") {
        label = format!("{label} using {index}");
    }
    if let Some(source) = text("Relation Name").or(text("CTE Name")) {
        label = format!("{label} on {source}");
        if let Some(alias) = text("Alias").filter(|alias| *alias != source) {
            label = format!("{label} {alias}");
        }
    }
    if let Some(subplan) = text("Subplan Name") {
        label = format!("{subplan}: {label}");
    }
    nodes.push(Node {
        depth,
        label,
        rows: number(plan.get("Plan Rows")),
        cost: number(plan.get("Total Cost")),
        details: details(plan, &PG_NAMED),
    });
    for child in plan
        .get("Plans")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(child) = child.as_object() {
            postgres(child, depth + 1, nodes);
        }
    }
}

fn mysql(name: &str, value: &Value, depth: usize, nodes: &mut Vec<Node>) {
    let title = name.replace('_', " ");
    match value {
        Value::Object(object) => {
            let text = |key: &str| object.get(key).and_then(Value::as_str);
            let label = match text("table_name") {
                Some(table) => {
                    let mut label = format!("{title} {table}");
                    if let Some(access) = text("access_type") {
                        label = format!("{label} ({access})");
                    }
                    match text("key") {
                        Some(key) => format!("{label} using {key}"),
                        None => label,
                    }
                }
                None => title,
            };
            let cost = object
                .get("cost_info")
                .and_then(|costs| costs.get("query_cost").or_else(|| costs.get("prefix_cost")))
                .or_else(|| object.get("cost"));
            nodes.push(Node {
                depth,
                label,
                rows: number(
                    object
                        .get("rows_examined_per_scan")
                        .or_else(|| object.get("rows")),
                ),
                cost: number(cost),
                details: details(object, &MYSQL_NAMED),
            });
            for (name, value) in object.iter().filter(|(name, _)| *name != "cost_info") {
                mysql(name, value, depth + 1, nodes);
            }
        }
        Value::Array(items) if items.iter().any(Value::is_object) => {
            nodes.push(Node {
                depth,
                label: title,
                rows: Cell::Null,
                cost: Cell::Null,
                details: String::new(),
            });
            for item in items.iter().filter_map(Value::as_object) {
                for (name, value) in item {
                    mysql(name, value, depth + 1, nodes);
                }
            }
        }
        _ => {}
    }
}

fn sqlite(raw: &ResultSet, nodes: &mut Vec<Node>) -> Option<()> {
    let mut depths = Vec::<(&str, usize)>::new();
    for row in &raw.rows {
        let text = |index: usize| row.get(index).and_then(Cell::as_text);
        let parent = text(1)?;
        let depth = depths
            .iter()
            .rev()
            .find(|(id, _)| *id == parent)
            .map_or(0, |(_, depth)| depth + 1);
        depths.push((text(0)?, depth));
        nodes.push(Node {
            depth,
            label: text(3)?.to_string(),
            rows: Cell::Null,
            cost: Cell::Null,
            details: String::new(),
        });
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(rows: &[&[&str]]) -> ResultSet {
        ResultSet {
            columns: Vec::new(),
            rows: rows
                .iter()
                .map(|row| row.iter().map(|value| Cell::text(*value)).collect())
                .collect(),
            truncated: false,
        }
    }

    fn column(plan: &ResultSet, index: usize) -> Vec<&str> {
        plan.rows
            .iter()
            .map(|row| row[index].as_text().unwrap_or("-"))
            .collect()
    }

    #[test]
    fn explains_only_what_a_planner_takes_and_never_runs_it() {
        for dialect in [Dialect::Postgres, Dialect::Mysql, Dialect::Sqlite] {
            let explained = explain_of("-- why\ndelete from t", dialect).unwrap();
            assert!(explained.starts_with("EXPLAIN"));
            assert_eq!(risk_of(&explained, dialect), Risk::Read);
            for other in [
                "drop table t",
                "commit",
                "analyze t",
                "explain analyze delete from t",
                "",
            ] {
                assert_eq!(explain_of(other, dialect), None, "{other}");
            }
        }
        assert!(explain_of("(select 1) union (select 2)", Dialect::Postgres).is_some());
        for statement in [
            "select 1 from dual",
            "delete from t",
            "explain plan for select 1 from dual",
        ] {
            assert_eq!(explain_of(statement, Dialect::Oracle), None, "{statement}");
        }
        assert_eq!(plan_of(Dialect::Oracle, &raw(&[&["x"]])), None);
    }

    #[test]
    fn moves_an_error_position_back_into_the_statement() {
        let failure = |offset| Error::QueryAt {
            message: "no".into(),
            at: ErrorAt::Offset(offset),
        };
        let shift = prefix(Dialect::Postgres).len();
        assert_eq!(
            error_in_explained(failure(shift + 7), Dialect::Postgres),
            failure(7)
        );
    }

    #[test]
    fn reads_a_postgres_plan_as_a_tree() {
        let json = r#"[{"Plan":{"Node Type":"Hash Join","Join Type":"Left","Total Cost":35.5,
            "Plan Rows":10,"Hash Cond":"(o.customer_id = c.id)","Parallel Aware":false,
            "Plans":[{"Node Type":"Seq Scan","Relation Name":"orders","Alias":"o",
            "Total Cost":20.0,"Plan Rows":10},{"Node Type":"Index Scan","Index Name":"c_pkey",
            "Relation Name":"c","Alias":"c","Output":["c.id","c.name"]}]}}]"#;
        let plan = plan_of(Dialect::Postgres, &raw(&[&[json]])).unwrap();
        assert_eq!(
            column(&plan, 0),
            [
                "Hash Join (Left)",
                "└─ Seq Scan on orders o",
                "└─ Index Scan using c_pkey on c"
            ]
        );
        assert_eq!(column(&plan, 1), ["10", "10", "-"]);
        assert_eq!(column(&plan, 2), ["35.5", "20.0", "-"]);
        assert_eq!(
            column(&plan, 3),
            [
                "Hash Cond: (o.customer_id = c.id)",
                "",
                "Output: c.id, c.name"
            ]
        );
    }

    #[test]
    fn reads_a_mysql_plan_as_a_tree() {
        let json = r#"{"query_block":{"select_id":1,"cost_info":{"query_cost":"4.50"},
            "nested_loop":[{"table":{"table_name":"o","access_type":"ALL",
            "rows_examined_per_scan":10,"cost_info":{"prefix_cost":"1.25"}}},
            {"table":{"table_name":"c","access_type":"eq_ref","key":"PRIMARY"}}]}}"#;
        let plan = plan_of(Dialect::Mysql, &raw(&[&[json]])).unwrap();
        assert_eq!(
            column(&plan, 0),
            [
                "query block",
                "└─ nested loop",
                "      └─ table o (ALL)",
                "      └─ table c (eq_ref) using PRIMARY"
            ]
        );
        assert_eq!(column(&plan, 2), ["4.50", "-", "1.25", "-"]);
    }

    #[test]
    fn reads_a_mariadb_plan_with_rows_and_cost() {
        let json = r#"{"query_block":{"select_id":1,"nested_loop":[
            {"table":{"table_name":"o","access_type":"ALL","rows":10,"filtered":100,
            "attached_condition":"o.customer_id = 5","cost":4.55}},
            {"table":{"table_name":"c","access_type":"eq_ref","key":"PRIMARY",
            "rows":1,"filtered":100,"cost":1.25}}]}}"#;
        let plan = plan_of(Dialect::Mysql, &raw(&[&[json]])).unwrap();
        assert_eq!(
            column(&plan, 0),
            [
                "query block",
                "└─ nested loop",
                "      └─ table o (ALL)",
                "      └─ table c (eq_ref) using PRIMARY"
            ]
        );
        assert_eq!(column(&plan, 1), ["-", "-", "10", "1"]);
        assert_eq!(column(&plan, 2), ["-", "-", "4.55", "1.25"]);
        let details = column(&plan, 3);
        assert!(details[2].contains("attached_condition"));
        assert!(!details[2].contains("rows:"));
        assert!(!details[2].contains("cost:"));
    }

    #[test]
    fn reads_a_sqlite_plan_by_parent() {
        let rows: &[&[&str]] = &[
            &["2", "0", "0", "SCAN book"],
            &["5", "0", "0", "CORRELATED SUBQUERY 1"],
            &["9", "5", "0", "SEARCH author"],
        ];
        let plan = plan_of(Dialect::Sqlite, &raw(rows)).unwrap();
        assert_eq!(
            column(&plan, 0),
            ["SCAN book", "CORRELATED SUBQUERY 1", "└─ SEARCH author"]
        );
        assert_eq!(plan_of(Dialect::Postgres, &raw(&[&["not json"]])), None);
    }

    #[test]
    fn mongo_and_redis_have_no_explain_or_plan() {
        for (dialect, statement) in [
            (Dialect::Mongo, r#"{"collection":"users"}"#),
            (Dialect::Redis, "GET key"),
            (Dialect::Redis, "SET key value"),
            (Dialect::Mongo, r#"{"collection":"users","delete":{}}"#),
        ] {
            assert_eq!(explain_of(statement, dialect), None, "{statement}");
            assert_eq!(plan_of(dialect, &raw(&[&["x"]])), None, "{dialect:?}");
        }
        let failure = Error::QueryAt {
            message: "no".into(),
            at: ErrorAt::Offset(3),
        };
        for dialect in [Dialect::Mongo, Dialect::Redis] {
            assert_eq!(error_in_explained(failure.clone(), dialect), failure);
        }
    }
}
