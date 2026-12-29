use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
};

use raica_domain::{Cell, Column, Dialect, Error, Refusal, Result, RowSink, Session};
use tokio::task::block_in_place;

use super::{Comparison, Plan, Problem, Values, merge::merge};

const BUFFERED_ROWS: usize = 1000;

#[derive(Clone, Default)]
pub struct Run {
    pub stop: Arc<AtomicBool>,
    pub read: Arc<AtomicU64>,
}

enum Message {
    Row(Values),
    Done,
    Failed(Error),
}

struct Feed {
    sender: SyncSender<Message>,
    run: Run,
    dialect: Dialect,
    columns: Vec<String>,
}

impl RowSink for Feed {
    fn row(&mut self, _columns: &[Column], cells: Vec<Cell>) -> Result<()> {
        if self.run.stop.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let values = cells
            .into_iter()
            .zip(&self.columns)
            .map(|(cell, column)| match cell {
                Cell::Null => Ok(None),
                Cell::Text(value)
                    if replaces_bad_text(self.dialect)
                        && value.contains(char::REPLACEMENT_CHARACTER) =>
                {
                    Err(Error::Refused(Refusal::UndecodedText(column.clone())))
                }
                Cell::Text(value) => Ok(Some(value.to_string())),
                Cell::Binary(_) => Err(Error::Query(
                    "A column came back as binary and cannot be compared".to_string(),
                )),
            })
            .collect::<Result<Values>>()?;
        self.run.read.fetch_add(1, Ordering::Relaxed);
        block_in_place(|| self.sender.send(Message::Row(values))).map_err(|_| Error::Cancelled)
    }

    fn finish(&mut self, _columns: &[Column]) -> Result<()> {
        Ok(())
    }
}

struct Rows {
    receiver: Receiver<Message>,
    over: bool,
}

impl Iterator for Rows {
    type Item = std::result::Result<Values, Problem>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.over {
            return None;
        }
        let item = match self.receiver.recv() {
            Ok(Message::Row(values)) => return Some(Ok(values)),
            Ok(Message::Done) => None,
            Ok(Message::Failed(error)) => Some(Err(Problem::Server(error))),
            Err(_) => Some(Err(Problem::Incomplete)),
        };
        self.over = true;
        item
    }
}

fn replaces_bad_text(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Sqlite => true,
        Dialect::Postgres | Dialect::Mysql | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            false
        }
    }
}

fn feed(session: &dyn Session, plan: &Plan, query: &str, sender: SyncSender<Message>, run: Run) {
    let sink = Feed {
        sender: sender.clone(),
        run,
        dialect: plan.dialect,
        columns: plan
            .columns
            .iter()
            .map(|column| column.name.clone())
            .collect(),
    };
    let last = match futures::executor::block_on(session.stream(None, query, Box::new(sink))) {
        Ok(()) => Message::Done,
        Err(error) => Message::Failed(error),
    };
    sender.send(last).ok();
}

pub fn compare(
    source: &Arc<dyn Session>,
    target: &Arc<dyn Session>,
    plan: &Plan,
    run: &Run,
) -> std::result::Result<Comparison, Problem> {
    let (source_sender, source_receiver) = sync_channel(BUFFERED_ROWS);
    let (target_sender, target_receiver) = sync_channel(BUFFERED_ROWS);
    thread::scope(|scope| {
        let side = run.clone();
        scope.spawn(move || {
            feed(
                source.as_ref(),
                plan,
                &plan.source_query,
                source_sender,
                side,
            )
        });
        let side = run.clone();
        scope.spawn(move || {
            feed(
                target.as_ref(),
                plan,
                &plan.target_query,
                target_sender,
                side,
            )
        });
        let rows = |receiver| Rows {
            receiver,
            over: false,
        };
        let outcome = merge(rows(source_receiver), rows(target_receiver), &plan.key);
        if run.stop.load(Ordering::Relaxed) {
            return Err(Problem::Server(Error::Cancelled));
        }
        outcome
    })
}
