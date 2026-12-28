use std::io::{self, Write};

use serde::de::IgnoredAny;

use crate::{
    Cell, Column, ColumnKind, Dialect, Error, Refusal, Result, ResultSet, TableRef,
    sql::{qualified_name, quote_identifier, text_literal},
};

pub fn to_markdown(result: &ResultSet) -> String {
    rendered(result, TextFormat::Markdown)
}

fn markdown_row(fields: impl Iterator<Item = String>) -> String {
    format!("| {} |", fields.collect::<Vec<_>>().join(" | "))
}

fn markdown_cell(cell: &Cell) -> String {
    match cell {
        Cell::Null => "NULL".to_string(),
        Cell::Text(value) => markdown_field(value),
        Cell::Binary(length) => markdown_field(&binary_label(*length)),
    }
}

fn markdown_field(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace('<', "&lt;")
        .replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
}

pub fn to_sql_insert(dialect: Dialect, table: &TableRef, result: &ResultSet) -> Result<String> {
    let target = qualified_name(dialect, table);
    let names: Vec<String> = result
        .columns
        .iter()
        .map(|column| quote_identifier(dialect, &column.name))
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
                Cell::Text(value) => Ok(sql_value(dialect, column.kind, value)),
            })
            .collect::<Result<Vec<_>>>()?;
        output.push_str(&format!(
            "INSERT INTO {target} ({names}) VALUES ({});\n",
            values.join(", ")
        ));
    }
    Ok(output)
}

fn sql_value(dialect: Dialect, kind: ColumnKind, value: &str) -> String {
    match kind {
        ColumnKind::Number | ColumnKind::Bool => {
            typed_json(kind, value).map(|typed| typed.to_ascii_uppercase())
        }
        _ => None,
    }
    .unwrap_or_else(|| text_literal(dialect, value))
}

pub fn to_csv(result: &ResultSet) -> String {
    rendered(result, TextFormat::Csv)
}

pub fn to_tsv(result: &ResultSet) -> String {
    rendered(result, TextFormat::Tsv)
}

pub fn to_json(result: &ResultSet) -> String {
    rendered(result, TextFormat::Json)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFormat {
    Csv,
    Tsv,
    Json,
    Markdown,
}

impl TextFormat {
    fn delimiter(self) -> Option<char> {
        match self {
            TextFormat::Csv => Some(','),
            TextFormat::Tsv => Some('\t'),
            TextFormat::Json | TextFormat::Markdown => None,
        }
    }
}

pub struct TextWriter<W> {
    out: W,
    format: TextFormat,
    keys: Option<Vec<String>>,
    rows: u64,
}

impl<W: Write> TextWriter<W> {
    pub fn new(out: W, format: TextFormat) -> Self {
        Self {
            out,
            format,
            keys: None,
            rows: 0,
        }
    }

    pub fn row(&mut self, columns: &[Column], cells: &[Cell]) -> io::Result<()> {
        self.start(columns)?;
        match self.format {
            TextFormat::Markdown => {
                writeln!(
                    self.out,
                    "{}",
                    markdown_row(cells.iter().map(markdown_cell))
                )?;
            }
            TextFormat::Csv | TextFormat::Tsv => {
                let delimiter = self.format.delimiter().unwrap_or(',');
                let fields: Vec<String> = cells
                    .iter()
                    .map(|cell| match cell {
                        Cell::Null => String::new(),
                        Cell::Text(value) => field(value, delimiter),
                        Cell::Binary(length) => binary_label(*length),
                    })
                    .collect();
                writeln!(self.out, "{}", fields.join(&delimiter.to_string()))?;
            }
            TextFormat::Json => {
                let fields: Vec<String> = self
                    .keys
                    .iter()
                    .flatten()
                    .zip(columns)
                    .zip(cells)
                    .map(|((key, column), cell)| {
                        format!("{key}: {}", json_value(column.kind, cell))
                    })
                    .collect();
                let separator = if self.rows == 0 { "[\n" } else { ",\n" };
                write!(self.out, "{separator}  {{{}}}", fields.join(", "))?;
            }
        }
        self.rows += 1;
        Ok(())
    }

    pub fn finish(mut self, columns: &[Column]) -> io::Result<W> {
        self.start(columns)?;
        if self.format == TextFormat::Json {
            let end = if self.rows == 0 { "[]\n" } else { "\n]\n" };
            self.out.write_all(end.as_bytes())?;
        }
        self.out.flush()?;
        Ok(self.out)
    }

    fn start(&mut self, columns: &[Column]) -> io::Result<()> {
        if self.keys.is_some() {
            return Ok(());
        }
        match self.format {
            TextFormat::Csv | TextFormat::Tsv => {
                let delimiter = self.format.delimiter().unwrap_or(',');
                let header: Vec<String> = columns
                    .iter()
                    .map(|column| field(&column.name, delimiter))
                    .collect();
                writeln!(self.out, "{}", header.join(&delimiter.to_string()))?;
            }
            TextFormat::Markdown => {
                let header =
                    markdown_row(columns.iter().map(|column| markdown_field(&column.name)));
                let separator = markdown_row((0..columns.len()).map(|_| "---".to_string()));
                writeln!(self.out, "{header}\n{separator}")?;
            }
            TextFormat::Json => {}
        }
        self.keys = Some(unique_keys(columns));
        Ok(())
    }
}

fn rendered(result: &ResultSet, format: TextFormat) -> String {
    let mut writer = TextWriter::new(Vec::new(), format);
    let written = result
        .rows
        .iter()
        .try_for_each(|row| writer.row(&result.columns, row))
        .and_then(|()| writer.finish(&result.columns));
    String::from_utf8_lossy(&written.unwrap_or_default()).into_owned()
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

fn unique_keys(columns: &[Column]) -> Vec<String> {
    let mut names: Vec<String> = Vec::with_capacity(columns.len());
    for column in columns {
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
    fn markdown_escapes_what_would_break_the_table() {
        let result = ResultSet {
            columns: vec![Column {
                name: "a|b".into(),
                type_name: String::new(),
                kind: ColumnKind::Text,
            }],
            rows: vec![vec![Cell::text("x|y\nz")]],
            truncated: false,
        };
        assert_eq!(to_markdown(&result), "| a\\|b |\n| --- |\n| x\\|y<br>z |\n");
    }

    #[test]
    fn writes_one_insert_per_row_and_refuses_bytes_it_does_not_hold() {
        let table = TableRef {
            schema: "s".into(),
            name: "t".into(),
        };
        let mut result = result();
        assert_eq!(
            to_sql_insert(Dialect::Postgres, &table, &result),
            Err(Error::Refused(Refusal::BinaryExport("blob".into())))
        );
        result.rows[0][4] = Cell::Null;
        result.rows[0][1] = Cell::text("O'Brien");
        assert_eq!(
            to_sql_insert(Dialect::Postgres, &table, &result).unwrap(),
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

    #[test]
    fn rows_written_one_at_a_time_read_back_like_a_whole_result() {
        let result = result();
        for (format, whole) in [
            (TextFormat::Csv, to_csv(&result)),
            (TextFormat::Json, to_json(&result)),
            (TextFormat::Markdown, to_markdown(&result)),
        ] {
            let mut writer = TextWriter::new(Vec::new(), format);
            for row in &result.rows {
                writer.row(&result.columns, row).unwrap();
            }
            let written = writer.finish(&result.columns).unwrap();
            assert_eq!(String::from_utf8(written).unwrap(), whole);
        }
        let empty = TextWriter::new(Vec::new(), TextFormat::Csv)
            .finish(&result.columns)
            .unwrap();
        assert_eq!(empty, b"id,id,ok,doc,blob\n");
    }
}
