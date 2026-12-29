use raica_domain::{Cell, Error, Outcome, Result, Session};

const MOST_ROWS: usize = 500_000;

pub type Grid = Vec<Vec<Option<String>>>;

pub async fn grid(session: &dyn Session, statement: &str) -> Result<Grid> {
    let execution = session.execute(None, statement, MOST_ROWS).await?;
    let Outcome::Rows(set) = execution.outcome else {
        return Ok(Vec::new());
    };
    if set.truncated {
        return Err(Error::Query(format!(
            "The catalog returned more than {MOST_ROWS} rows"
        )));
    }
    set.rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| match cell {
                    Cell::Null => Ok(None),
                    Cell::Text(value) => Ok(Some(value.to_string())),
                    Cell::Binary(_) => Err(Error::Query(
                        "The catalog returned a binary value".to_string(),
                    )),
                })
                .collect()
        })
        .collect()
}

pub fn value(row: &[Option<String>], index: usize) -> String {
    row.get(index).cloned().flatten().unwrap_or_default()
}
