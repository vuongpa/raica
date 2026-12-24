use mysql_async::{
    Column as Sent, Conn, Error, QueryResult, Row, Statement, Value,
    consts::{ColumnFlags, ColumnType},
    prelude::{Protocol, Queryable},
};
use raica_domain::{
    Cell, Column, ColumnKind, Engine, Outcome, ResultSet, RowSink, sql::statements,
};

use super::selects;

const BINARY_CHARSET: u16 = 63;
const LEFT_TO_TEXT: [u16; 3] = [1064, 1149, 1295];

struct Shape {
    column: Column,
    bits: bool,
    year: bool,
    decimals: usize,
}

fn shape(sent: &Sent) -> Shape {
    use ColumnType::*;
    let binary = sent.character_set() == BINARY_CHARSET;
    let flags = sent.flags();
    let text = |textual: &'static str, raw: &'static str| {
        if binary {
            (raw, ColumnKind::Binary)
        } else {
            (textual, ColumnKind::Text)
        }
    };
    let (type_name, kind) = match sent.column_type() {
        MYSQL_TYPE_TINY => ("tinyint", ColumnKind::Number),
        MYSQL_TYPE_SHORT => ("smallint", ColumnKind::Number),
        MYSQL_TYPE_INT24 => ("mediumint", ColumnKind::Number),
        MYSQL_TYPE_LONG => ("int", ColumnKind::Number),
        MYSQL_TYPE_LONGLONG => ("bigint", ColumnKind::Number),
        MYSQL_TYPE_FLOAT => ("float", ColumnKind::Number),
        MYSQL_TYPE_DOUBLE => ("double", ColumnKind::Number),
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => ("decimal", ColumnKind::Number),
        MYSQL_TYPE_YEAR => ("year", ColumnKind::Number),
        MYSQL_TYPE_BIT => ("bit", ColumnKind::Number),
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => ("date", ColumnKind::Temporal),
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => ("time", ColumnKind::Temporal),
        MYSQL_TYPE_DATETIME | MYSQL_TYPE_DATETIME2 => ("datetime", ColumnKind::Temporal),
        MYSQL_TYPE_TIMESTAMP | MYSQL_TYPE_TIMESTAMP2 => ("timestamp", ColumnKind::Temporal),
        MYSQL_TYPE_JSON => ("json", ColumnKind::Json),
        MYSQL_TYPE_ENUM => ("enum", ColumnKind::Text),
        MYSQL_TYPE_SET => ("set", ColumnKind::Text),
        MYSQL_TYPE_STRING if flags.contains(ColumnFlags::ENUM_FLAG) => ("enum", ColumnKind::Text),
        MYSQL_TYPE_STRING if flags.contains(ColumnFlags::SET_FLAG) => ("set", ColumnKind::Text),
        MYSQL_TYPE_STRING => text("char", "binary"),
        MYSQL_TYPE_VARCHAR | MYSQL_TYPE_VAR_STRING => text("varchar", "varbinary"),
        MYSQL_TYPE_TINY_BLOB | MYSQL_TYPE_MEDIUM_BLOB | MYSQL_TYPE_LONG_BLOB | MYSQL_TYPE_BLOB => {
            text("text", "blob")
        }
        MYSQL_TYPE_GEOMETRY => ("geometry", ColumnKind::Binary),
        _ => ("", ColumnKind::Other),
    };
    Shape {
        column: Column {
            name: sent.name_str().into_owned(),
            type_name: type_name.to_string(),
            kind,
        },
        bits: sent.column_type() == MYSQL_TYPE_BIT,
        year: sent.column_type() == MYSQL_TYPE_YEAR,
        decimals: usize::from(sent.decimals()).min(6),
    }
}

fn cell(value: Option<&Value>, shape: &Shape) -> Cell {
    match value {
        None | Some(Value::NULL) => Cell::Null,
        Some(Value::Bytes(bytes)) if shape.bits => Cell::text(
            bytes
                .iter()
                .fold(0u64, |number, byte| number << 8 | u64::from(*byte))
                .to_string(),
        ),
        Some(Value::Bytes(bytes)) if shape.column.kind == ColumnKind::Binary => {
            Cell::Binary(bytes.len())
        }
        Some(Value::Bytes(bytes)) => Cell::text(String::from_utf8_lossy(bytes).into_owned()),
        Some(Value::Int(number)) if shape.year => Cell::text(format!("{number:04}")),
        Some(Value::Int(number)) => Cell::text(number.to_string()),
        Some(Value::UInt(number)) if shape.year => Cell::text(format!("{number:04}")),
        Some(Value::UInt(number)) => Cell::text(number.to_string()),
        Some(Value::Float(number)) => Cell::text(plain(format!("{number:?}"))),
        Some(Value::Double(number)) => Cell::text(plain(format!("{number:?}"))),
        Some(Value::Date(year, month, day, hour, minute, second, micros)) => {
            let date = format!("{year:04}-{month:02}-{day:02}");
            if shape.column.type_name == "date" {
                Cell::text(date)
            } else {
                let part = fraction(*micros, shape.decimals);
                Cell::text(format!("{date} {hour:02}:{minute:02}:{second:02}{part}"))
            }
        }
        Some(Value::Time(negative, days, hours, minutes, seconds, micros)) => {
            let sign = if *negative { "-" } else { "" };
            let hours = days * 24 + u32::from(*hours);
            let part = fraction(*micros, shape.decimals);
            Cell::text(format!("{sign}{hours:02}:{minutes:02}:{seconds:02}{part}"))
        }
    }
}

fn plain(number: String) -> String {
    match number.strip_suffix(".0") {
        Some(whole) => whole.to_string(),
        None => number,
    }
}

fn fraction(micros: u32, decimals: usize) -> String {
    if decimals == 0 {
        return String::new();
    }
    let digits = format!("{micros:06}");
    format!(".{}", &digits[..decimals])
}

async fn exact(connection: &mut Conn, statement: &str) -> Result<Option<Statement>, Error> {
    let ranges = statements(statement, Engine::Mysql);
    let [range] = ranges.as_slice() else {
        return Ok(None);
    };
    if !selects(statement) {
        return Ok(None);
    }
    let prepared = match connection.prep(&statement[range.clone()]).await {
        Ok(prepared) => prepared,
        Err(Error::Server(server)) if LEFT_TO_TEXT.contains(&server.code) => return Ok(None),
        Err(error) => return Err(error),
    };
    let rounded = prepared
        .columns()
        .iter()
        .any(|column| column.column_type() == ColumnType::MYSQL_TYPE_FLOAT);
    if rounded {
        return Ok(Some(prepared));
    }
    connection.close(prepared).await?;
    Ok(None)
}

fn cells(row: &Row, shapes: &[Shape]) -> Vec<Cell> {
    shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| cell(row.as_ref(index), shape))
        .collect()
}

pub(super) async fn read(
    connection: &mut Conn,
    statement: &str,
    max_rows: usize,
) -> Result<Outcome, Error> {
    read_sent_as(connection, statement, statement, max_rows).await
}

pub(super) async fn read_sent_as(
    connection: &mut Conn,
    statement: &str,
    sent: &str,
    max_rows: usize,
) -> Result<Outcome, Error> {
    let Some(prepared) = exact(connection, statement).await? else {
        let response = connection.query_iter(sent).await?;
        return collect(response, max_rows).await;
    };
    let outcome = match connection.exec_iter(&prepared, ()).await {
        Ok(response) => collect(response, max_rows).await,
        Err(error) => Err(error),
    };
    let closed = connection.close(prepared).await;
    outcome.and_then(|outcome| closed.map(|()| outcome))
}

async fn collect<P: Protocol>(
    mut response: QueryResult<'_, '_, P>,
    max_rows: usize,
) -> Result<Outcome, Error> {
    let mut result = None;
    let mut affected = 0;
    while let Some(sent) = response.columns() {
        if sent.is_empty() {
            affected = response.affected_rows();
            response.next().await?;
            continue;
        }
        let shapes: Vec<Shape> = sent.iter().map(shape).collect();
        let mut set = ResultSet {
            columns: shapes.iter().map(|shape| shape.column.clone()).collect(),
            ..Default::default()
        };
        while let Some(row) = response.next().await? {
            if set.rows.len() < max_rows {
                set.rows.push(cells(&row, &shapes));
            } else {
                set.truncated = true;
            }
        }
        result = Some(set);
    }
    Ok(match result {
        Some(result) => Outcome::Rows(result),
        None => Outcome::Affected(affected),
    })
}

pub(super) async fn pour(
    connection: &mut Conn,
    statement: &str,
    sink: &mut dyn RowSink,
) -> Result<raica_domain::Result<()>, Error> {
    let Some(prepared) = exact(connection, statement).await? else {
        let response = connection.query_iter(statement).await?;
        return drain(response, sink).await;
    };
    let drained = match connection.exec_iter(&prepared, ()).await {
        Ok(response) => drain(response, sink).await,
        Err(error) => Err(error),
    };
    let closed = connection.close(prepared).await;
    drained.and_then(|drained| closed.map(|()| drained))
}

async fn drain<P: Protocol>(
    mut response: QueryResult<'_, '_, P>,
    sink: &mut dyn RowSink,
) -> Result<raica_domain::Result<()>, Error> {
    let shapes: Vec<Shape> = response
        .columns()
        .map(|sent| sent.iter().map(shape).collect())
        .unwrap_or_default();
    let columns: Vec<Column> = shapes.iter().map(|shape| shape.column.clone()).collect();
    while let Some(row) = response.next().await? {
        if let Err(error) = sink.row(&columns, cells(&row, &shapes)) {
            return Ok(Err(error));
        }
    }
    Ok(sink.finish(&columns))
}
