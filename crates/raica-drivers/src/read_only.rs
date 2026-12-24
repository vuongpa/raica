use std::time::Duration;

use raica_domain::{Cell, Column, Error, ReadLimits, Refusal, Result, ResultSet};
use tokio::time::timeout;

use crate::{link::Connector, runtime::on_runtime, tunnel::Forward};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const CUT: &str = "…[cut]";

pub(crate) struct Answer {
    pub(crate) limits: ReadLimits,
    result: ResultSet,
    bytes: usize,
}

impl Answer {
    fn new(limits: ReadLimits) -> Self {
        Self {
            limits,
            result: ResultSet::default(),
            bytes: 0,
        }
    }

    pub fn describe(&mut self, columns: Vec<Column>) {
        self.result.columns = columns;
    }

    pub fn take(&mut self, row: Vec<Cell>) -> bool {
        let row: Vec<Cell> = row.into_iter().map(|cell| self.shortened(cell)).collect();
        let size: usize = row
            .iter()
            .map(|cell| cell.as_text().map_or(0, str::len) + 4)
            .sum();
        let full = self.result.rows.len() >= self.limits.rows
            || self.bytes.saturating_add(size) > self.limits.bytes;
        if full {
            self.result.truncated = true;
        } else {
            self.bytes += size;
            self.result.rows.push(row);
        }
        !full
    }

    pub fn take_all(&mut self, set: ResultSet) {
        let cut = set.truncated;
        self.describe(set.columns);
        for row in set.rows {
            if !self.take(row) {
                break;
            }
        }
        self.result.truncated |= cut;
    }

    fn shortened(&mut self, cell: Cell) -> Cell {
        match cell.as_text() {
            Some(text) if text.len() > self.limits.cell_bytes => {
                self.result.truncated = true;
                let end = text.floor_char_boundary(self.limits.cell_bytes);
                Cell::text(format!("{}{CUT}", &text[..end]))
            }
            _ => cell,
        }
    }
}

fn too_slow(limit: Duration) -> Error {
    Error::Refused(Refusal::ReadTooSlow(limit.as_secs()))
}

pub(crate) async fn query(
    connector: impl Connector + 'static,
    forward: Option<Forward>,
    statement: &str,
    limits: ReadLimits,
) -> Result<ResultSet> {
    let statement = statement.to_string();
    on_runtime(async move {
        let answered = answer(&connector, forward.as_ref(), &statement, limits).await;
        if let Some(forward) = &forward {
            forward.close();
        }
        answered
    })
    .await
}

async fn answer(
    connector: &dyn Connector,
    forward: Option<&Forward>,
    statement: &str,
    limits: ReadLimits,
) -> Result<ResultSet> {
    let port = match forward {
        Some(forward) => Some(forward.port().await?),
        None => None,
    };
    let opened = timeout(CONNECT_TIMEOUT, connector.open(port))
        .await
        .map_err(|_| Error::Refused(Refusal::ConnectTimeout(CONNECT_TIMEOUT.as_secs())))?;
    let mut opened = match (opened, forward) {
        (Err(error), Some(forward)) => return Err(forward.explain(error).await),
        (opened, _) => opened?,
    };
    let mut answer = Answer::new(limits);
    let started = tokio::time::Instant::now();
    let asked = timeout(limits.time, async {
        opened.link.set_read_only(true).await?;
        opened.link.read_only_query(statement, &mut answer).await
    })
    .await;
    match asked {
        Ok(Ok(())) => Ok(answer.result),
        Ok(Err(_)) if started.elapsed() >= limits.time => Err(too_slow(limits.time)),
        Ok(Err(error)) => Err(error),
        Err(_) => {
            let _ = timeout(CONNECT_TIMEOUT, opened.interrupter.interrupt()).await;
            Err(too_slow(limits.time))
        }
    }
}
