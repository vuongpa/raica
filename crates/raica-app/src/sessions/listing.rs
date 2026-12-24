use std::cmp::Reverse;

use gpui::SharedString;
use raica_domain::ServerSession;
use raica_ui::{Cell, Column, TableSource};

use crate::i18n::Strings;

const PREVIEW: usize = 200;

pub struct Row {
    pub session: ServerSession,
    pub blocks: Vec<u64>,
}

pub fn arrange(sessions: Vec<ServerSession>) -> Vec<Row> {
    let mut rows: Vec<Row> = sessions
        .iter()
        .map(|session| Row {
            blocks: sessions
                .iter()
                .filter(|other| other.blocked_by.contains(&session.id))
                .map(|other| other.id)
                .collect(),
            session: session.clone(),
        })
        .collect();
    rows.sort_by_key(|row| {
        let session = &row.session;
        let rank = if session.own {
            0
        } else if !session.blocked_by.is_empty() {
            2
        } else if !row.blocks.is_empty() {
            1
        } else if session.busy {
            3
        } else {
            4
        };
        (rank, Reverse(session.seconds), session.id)
    });
    rows
}

fn clock(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[derive(Default)]
pub struct Listing {
    titles: Vec<SharedString>,
    this_list: SharedString,
    nobody: SharedString,
    pub rows: Vec<Row>,
}

impl Listing {
    pub fn new(rows: Vec<Row>, strings: &dyn Strings) -> Self {
        Listing {
            titles: strings.session_columns().map(SharedString::from).into(),
            this_list: strings.sessions_this_list().into(),
            nobody: strings.lock_holder_without_session().into(),
            rows,
        }
    }

    fn ids(&self, ids: &[u64]) -> String {
        ids.iter()
            .map(|id| match id {
                0 => self.nobody.to_string(),
                id => id.to_string(),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl TableSource for Listing {
    fn column_count(&self) -> usize {
        self.titles.len()
    }

    fn column(&self, column: usize) -> Column {
        Column::new(self.titles[column].clone()).numeric(matches!(column, 0 | 5))
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn cell(&self, row: usize, column: usize) -> Cell {
        let Row { session, blocks } = &self.rows[row];
        let text = match column {
            0 => session.id.to_string(),
            1 => session.user.clone(),
            2 => session.database.clone(),
            3 => session.client.clone(),
            4 => session.state.clone(),
            5 => session.seconds.map(clock).unwrap_or_default(),
            6 => self.ids(&session.blocked_by),
            7 => self.ids(blocks),
            _ if session.own => self.this_list.to_string(),
            _ => session
                .statement
                .as_deref()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(PREVIEW)
                .collect(),
        };
        Cell::text(text)
    }

    fn null_text(&self) -> Option<SharedString> {
        Some(SharedString::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: u64, busy: bool, blocked_by: &[u64]) -> ServerSession {
        ServerSession {
            id,
            busy,
            blocked_by: blocked_by.to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn the_row_picked_by_default_is_raica_and_holders_come_next() {
        let own = ServerSession {
            own: true,
            ..session(1, true, &[])
        };
        let rows = arrange(vec![
            session(2, false, &[]),
            session(3, true, &[5]),
            session(4, true, &[]),
            session(5, false, &[]),
            session(6, true, &[3, 5]),
            own,
        ]);
        let order: Vec<(u64, Vec<u64>)> = rows
            .iter()
            .map(|row| (row.session.id, row.blocks.clone()))
            .collect();
        assert_eq!(
            order,
            [
                (1, vec![]),
                (5, vec![3, 6]),
                (3, vec![6]),
                (6, vec![]),
                (4, vec![]),
                (2, vec![]),
            ]
        );
    }

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(5), "0:05");
        assert_eq!(clock(754), "12:34");
        assert_eq!(clock(90_000), "25:00:00");
    }
}
