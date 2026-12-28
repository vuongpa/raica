use oracle::{ColumnInfo, Connection, Row, sql_type::OracleType};
use raica_domain::{Cell, Column, ColumnKind, Error, Outcome, Refusal, Result, ResultSet, RowSink};

fn kind(oracle_type: &OracleType) -> ColumnKind {
    match oracle_type {
        OracleType::Number(_, _)
        | OracleType::Float(_)
        | OracleType::BinaryFloat
        | OracleType::BinaryDouble
        | OracleType::Int64
        | OracleType::UInt64 => ColumnKind::Number,
        OracleType::Varchar2(_)
        | OracleType::NVarchar2(_)
        | OracleType::Char(_)
        | OracleType::NChar(_)
        | OracleType::CLOB
        | OracleType::NCLOB
        | OracleType::Long
        | OracleType::Rowid
        | OracleType::Xml => ColumnKind::Text,
        OracleType::Date
        | OracleType::Timestamp(_)
        | OracleType::TimestampTZ(_)
        | OracleType::TimestampLTZ(_)
        | OracleType::IntervalDS(_, _)
        | OracleType::IntervalYM(_) => ColumnKind::Temporal,
        OracleType::Raw(_) | OracleType::LongRaw | OracleType::BLOB => ColumnKind::Binary,
        OracleType::Boolean => ColumnKind::Bool,
        OracleType::Json => ColumnKind::Json,
        _ => ColumnKind::Other,
    }
}

fn described(info: &[ColumnInfo]) -> Vec<Column> {
    info.iter()
        .map(|column| Column {
            name: column.name().to_string(),
            type_name: column.oracle_type().to_string(),
            kind: kind(column.oracle_type()),
        })
        .collect()
}

fn cells(row: &Row, columns: &[Column]) -> oracle::Result<Vec<Cell>> {
    row.sql_values()
        .iter()
        .zip(columns)
        .map(|(value, column)| {
            if column.kind == ColumnKind::Binary {
                return Ok(match value.get::<Option<Vec<u8>>>()? {
                    Some(bytes) => Cell::Binary(bytes.len()),
                    None => Cell::Null,
                });
            }
            Ok(match value.get::<Option<String>>()? {
                Some(text) => Cell::text(text),
                None => Cell::Null,
            })
        })
        .collect()
}

pub(super) fn read(conn: &Connection, sql: &str, max_rows: usize) -> oracle::Result<Outcome> {
    let mut statement = conn.statement(sql).build()?;
    if !statement.is_query() {
        statement.execute(&[])?;
        return Ok(Outcome::Affected(statement.row_count()?));
    }
    let result = statement.query(&[])?;
    let columns = described(result.column_info());
    let mut set = ResultSet {
        columns: columns.clone(),
        ..Default::default()
    };
    for row in result {
        let row = row?;
        if set.rows.len() >= max_rows {
            set.truncated = true;
            break;
        }
        set.rows.push(cells(&row, &columns)?);
    }
    Ok(Outcome::Rows(set))
}

pub(super) fn pour(
    conn: &Connection,
    sql: &str,
    sink: &mut dyn RowSink,
) -> oracle::Result<Result<()>> {
    let mut statement = conn.statement(sql).build()?;
    if !statement.is_query() {
        statement.execute(&[])?;
        return Ok(Err(Error::Refused(Refusal::NotExportable)));
    }
    let result = statement.query(&[])?;
    let columns = described(result.column_info());
    for row in result {
        let row = row?;
        let cells = cells(&row, &columns)?;
        if let Err(error) = sink.row(&columns, cells) {
            return Ok(Err(error));
        }
    }
    if let Err(error) = sink.finish(&columns) {
        return Ok(Err(error));
    }
    Ok(Ok(()))
}
