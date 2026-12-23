use serde::de::IgnoredAny;

use crate::{
    Cell, ColumnKind, Engine, Error, Refusal, Result, ResultSet, TableRef,
    sql::{qualified_name, quote_identifier, text_literal},
};

pub fn to_markdown(result: &ResultSet) -> String {
    let line = |fields: Vec<String>| format!("| {} |\n", fields.join(" | "));
    let mut output = line(
        result
            .columns
            .iter()
            .map(|column| markdown_field(&column.name))
            .collect(),
    );
    output.push_str(&line(vec!["---".to_string(); result.columns.len()]));
    for row in &result.rows {
        output.push_str(&line(
            row.iter()
                .map(|cell| match cell {
                    Cell::Null => "NULL".to_string(),
                    Cell::Text(value) => markdown_field(value),
                    Cell::Binary(length) => markdown_field(&binary_label(*length)),
                })
                .collect(),
        ));
    }
    output
}

fn markdown_field(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('<', "&lt;")
        .replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
}

pub fn to_sql_insert(engine: Engine, table: &TableRef, result: &ResultSet) -> Result<String> {
    let target = qualified_name(engine, table);
    let names: Vec<String> = result
        .columns
        .iter()
        .map(|column| quote_identifier(engine, &column.name))
        .collect();
    let names = names.join(", ");
    let mut output = String::new();
    for row in &result.rows {
        let values = result
            .columns
            .iter()
            .zip(row)
            .map(|(column, cell)| match cell {
                Cell::Null => Ok("NULL".to_string()),
                Cell::Binary(_) => Err(Error::Refused(Refusal::BinaryExport(column.name.clone()))),
                Cell::Text(value) => Ok(sql_value(engine, column.kind, value)),
            })
            .collect::<Result<Vec<_>>>()?;
        output.push_str(&format!(
            "INSERT INTO {target} ({names}) VALUES ({});\n",
            values.join(", ")
        ));
    }
    Ok(output)
}

fn sql_value(engine: Engine, kind: ColumnKind, value: &str) -> String {
    match kind {
        ColumnKind::Number | ColumnKind::Bool => {
            typed_json(kind, value).map(|typed| typed.to_ascii_uppercase())
        }
        _ => None,
    }
    .unwrap_or_else(|| text_literal(engine, value))
}

pub fn to_csv(result: &ResultSet) -> String {
    delimited(result, ',')
}

pub fn to_tsv(result: &ResultSet) -> String {
    delimited(result, '\t')
}

pub fn to_json(result: &ResultSet) -> String {
    let keys = unique_keys(result);
    let rows: Vec<String> = result
        .rows
        .iter()
        .map(|row| {
            let fields: Vec<String> = keys
                .iter()
                .zip(&result.columns)
                .zip(row)
                .map(|((key, column), cell)| format!("{key}: {}", json_value(column.kind, cell)))
                .collect();
            format!("  {{{}}}", fields.join(", "))
        })
        .collect();
    if rows.is_empty() {
        "[]\n".to_string()
    } else {
        format!("[\n{}\n]\n", rows.join(",\n"))
    }
}

fn delimited(result: &ResultSet, delimiter: char) -> String {
    let separator = delimiter.to_string();
    let header: Vec<String> = result
        .columns
        .iter()
        .map(|column| field(&column.name, delimiter))
        .collect();
    let mut output = header.join(&separator);
    output.push('\n');
    for row in &result.rows {
        let fields: Vec<String> = row
            .iter()
            .map(|cell| match cell {
                Cell::Null => String::new(),
                Cell::Text(value) => field(value, delimiter),
                Cell::Binary(length) => binary_label(*length),
            })
            .collect();
        output.push_str(&fields.join(&separator));
        output.push('\n');
    }
    output
}

fn field(value: &str, delimiter: char) -> String {
    let needs_quotes = value.is_empty()
        || value.contains([delimiter, '"', '\n', '\r'])
        || value.starts_with(' ')
        || value.ends_with(' ');
    if needs_quotes {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn binary_label(length: usize) -> String {
    format!("<{length} bytes>")
}

fn unique_keys(result: &ResultSet) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(result.columns.len());
    for column in &result.columns {
        let mut name = column.name.clone();
        let mut suffix = 1;
        while names.contains(&name) {
            suffix += 1;
            name = format!("{}_{suffix}", column.name);
        }
        names.push(name);
    }
    names.iter().map(|name| json_string(name)).collect()
}

fn json_string(value: &str) -> String {
    serde_json::Value::from(value).to_string()
}

fn json_value(kind: ColumnKind, cell: &Cell) -> String {
    match cell {
        Cell::Null => "null".to_string(),
        Cell::Binary(length) => json_string(&binary_label(*length)),
        Cell::Text(value) => typed_json(kind, value).unwrap_or_else(|| json_string(value)),
    }
}

fn typed_json(kind: ColumnKind, value: &str) -> Option<String> {
    let valid = || serde_json::from_str::<IgnoredAny>(value).is_ok();
    match kind {
        ColumnKind::Number => {
            let numeric = value.starts_with(|c: char| c == '-' || c.is_ascii_digit());
            (numeric && valid()).then(|| value.to_string())
        }
        ColumnKind::Json => valid().then(|| value.to_string()),
        ColumnKind::Bool => match value {
            "t" | "true" | "1" => Some("true".to_string()),
            "f" | "false" | "0" => Some("false".to_string()),
            _ => None,
        },
        ColumnKind::Text | ColumnKind::Temporal | ColumnKind::Binary | ColumnKind::Other => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Column;

    fn result() -> ResultSet {
        let column = |name: &str, kind| Column {
            name: name.into(),
            type_name: String::new(),
            kind,
        };
        ResultSet {
            columns: vec![
                column("id", ColumnKind::Number),
                column("id", ColumnKind::Text),
                column("ok", ColumnKind::Bool),
                column("doc", ColumnKind::Json),
                column("blob", ColumnKind::Binary),
            ],
            rows: vec![
                vec![
                    Cell::text("12345678901234567890.5"),
                    Cell::text("a,\"b\"\nc\td"),
                    Cell::text("t"),
                    Cell::text("{\"a\":[1]}"),
                    Cell::Binary(3),
                ],
                vec![
                    Cell::text("NaN"),
                    Cell::text(""),
                    Cell::Null,
                    Cell::Null,
                    Cell::Null,
                ],
            ],
            truncated: false,
        }
    }

    #[test]
    fn writes_csv_with_quoting() {
        assert_eq!(
            to_csv(&result()),
            "id,id,ok,doc,blob\n12345678901234567890.5,\"a,\"\"b\"\"\nc\td\",t,\"{\"\"a\"\":[1]}\",<3 bytes>\nNaN,\"\",,,\n"
        );
    }

    #[test]
    fn writes_tsv() {
        assert!(
            to_tsv(&result()).starts_with("id\tid\tok\tdoc\tblob\n12345678901234567890.5\t\"a,")
        );
    }

    #[test]
    fn writes_markdown_that_keeps_the_table_shape() {
        let markdown = to_markdown(&result());
        let lines: Vec<&str> = markdown.lines().collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "| id | id | ok | doc | blob |");
        assert_eq!(lines[1], "| --- | --- | --- | --- | --- |");
        assert!(lines[2].contains("| a,\"b\"<br>c\td |"));
        assert!(lines[2].ends_with("| &lt;3 bytes> |"));
        assert_eq!(lines[3], "| NaN |  | NULL | NULL | NULL |");
    }

    #[test]
    fn writes_one_insert_per_row_and_refuses_bytes_it_does_not_hold() {
        let table = TableRef {
            schema: "s".into(),
            name: "t".into(),
        };
        let mut result = result();
        assert_eq!(
            to_sql_insert(Engine::Postgres, &table, &result),
            Err(Error::Refused(Refusal::BinaryExport("blob".into())))
        );
        result.rows[0][4] = Cell::Null;
        result.rows[0][1] = Cell::text("O'Brien");
        assert_eq!(
            to_sql_insert(Engine::Postgres, &table, &result).unwrap(),
            "INSERT INTO \"s\".\"t\" (\"id\", \"id\", \"ok\", \"doc\", \"blob\") VALUES (12345678901234567890.5, 'O''Brien', TRUE, '{\"a\":[1]}', NULL);\nINSERT INTO \"s\".\"t\" (\"id\", \"id\", \"ok\", \"doc\", \"blob\") VALUES ('NaN', '', NULL, NULL, NULL);\n"
        );
    }

    #[test]
    fn writes_typed_json() {
        let json = to_json(&result());
        assert!(json.contains("\"id\": 12345678901234567890.5"));
        assert!(json.contains("\"id_2\": \"a,\\\"b\\\"\\nc\\td\""));
        assert!(json.contains("\"ok\": true, \"doc\": {\"a\":[1]}, \"blob\": \"<3 bytes>\""));
        assert!(json.contains("{\"id\": \"NaN\", \"id_2\": \"\", \"ok\": null"));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.as_array().map(Vec::len), Some(2));
        assert_eq!(to_json(&ResultSet::default()), "[]\n");
    }
}
