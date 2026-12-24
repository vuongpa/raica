use raica_domain::{Dialect, Impact, RowEffect, sql::quote_identifier};
use rusqlite::{Connection, Result, params};

const EVENTS: [(&str, RowEffect); 3] = [
    ("INSERT", RowEffect::Inserted),
    ("UPDATE", RowEffect::Updated),
    ("DELETE", RowEffect::Deleted),
];

fn tables(connection: &Connection) -> Result<Vec<(String, String)>> {
    let mut statement = connection.prepare(
        "SELECT schema, name FROM pragma_table_list \
         WHERE type = 'table' AND schema <> 'temp' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' \
         ORDER BY schema, name",
    )?;
    let found = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    found.collect()
}

pub(super) fn start(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "CREATE TEMP TABLE raica_tally (id INTEGER PRIMARY KEY, name TEXT, effect INTEGER, \
         rows INTEGER NOT NULL DEFAULT 0)",
    )?;
    let quote = |name: &str| quote_identifier(Dialect::Sqlite, name);
    let mut id = 0i64;
    for (schema, table) in tables(connection)? {
        let label = match schema.as_str() {
            "main" => table.clone(),
            schema => format!("{schema}.{table}"),
        };
        for (effect, (event, _)) in (0i64..).zip(EVENTS) {
            id += 1;
            connection.execute(
                "INSERT INTO temp.raica_tally (id, name, effect) VALUES (?1, ?2, ?3)",
                params![id, label, effect],
            )?;
            connection.execute_batch(&format!(
                "CREATE TEMP TRIGGER raica_tally_{id} AFTER {event} ON {}.{} BEGIN \
                 UPDATE raica_tally SET rows = rows + 1 WHERE id = {id}; END",
                quote(&schema),
                quote(&table),
            ))?;
        }
    }
    Ok(())
}

pub(super) fn finish(connection: &Connection) -> Result<Vec<Impact>> {
    let impacts = connection
        .prepare("SELECT name, effect, rows FROM temp.raica_tally WHERE rows > 0 ORDER BY id")?
        .query_map([], |row| {
            let effect: i64 = row.get(1)?;
            let rows: i64 = row.get(2)?;
            Ok(Impact {
                table: row.get(0)?,
                effect: EVENTS
                    .get(usize::try_from(effect).unwrap_or(usize::MAX))
                    .map_or(RowEffect::Touched, |(_, effect)| *effect),
                rows: rows.unsigned_abs(),
            })
        })?
        .collect::<Result<Vec<_>>>()?;
    let triggers = connection
        .prepare(
            "SELECT name FROM temp.sqlite_schema \
             WHERE type = 'trigger' AND name LIKE 'raica\\_tally\\_%' ESCAPE '\\'",
        )?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>>>()?;
    for trigger in triggers {
        connection.execute_batch(&format!("DROP TRIGGER temp.{trigger}"))?;
    }
    connection.execute_batch("DROP TABLE temp.raica_tally")?;
    Ok(impacts)
}
