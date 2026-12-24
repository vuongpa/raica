use gpui::{Entity, SharedString, Subscription};
use raica_domain::{ConnectionId, Execution, Result, ServerMessages, Sort, sql::hazards};
use raica_ui::InputState;

use crate::{connections::Catalog, grid::DataGrid, sql::suggest};

pub struct ResultTab {
    pub id: u64,
    pub title: Option<SharedString>,
    pub statement: String,
    pub origin: (ConnectionId, String),
    pub limit: usize,
    pub pinned: bool,
    pub plan: bool,
    pub execution: Result<Execution>,
    pub messages: ServerMessages,
    pub grid: Option<Entity<DataGrid>>,
    pub filter: Option<Entity<InputState>>,
    pub applied: String,
    pub sort: Vec<Sort>,
    pub repeated: Option<String>,
    pub _events: Vec<Subscription>,
}

pub fn title_of(statement: &str, catalog: Option<&Catalog>) -> Option<SharedString> {
    let custom = statement
        .lines()
        .take_while(|line| line.trim_start().starts_with("--"))
        .find_map(|line| {
            line.trim_start()
                .trim_start_matches('-')
                .trim()
                .strip_prefix("title:")
                .map(|title| SharedString::from(title.trim().to_string()))
        });
    if custom.is_some() {
        return custom;
    }
    let references = suggest::references(statement, catalog?);
    let first = references.first()?;
    let joined = if references.len() > 1 { "(+)" } else { "" };
    Some(format!("{}{joined}", first.table.name).into())
}

pub fn is_drop_or_alter(statement: &str, engine: raica_domain::Engine) -> bool {
    !hazards(statement, engine.dialect()).is_empty()
        || statement.split_whitespace().next().is_some_and(|first| {
            ["create", "drop", "alter", "rename"]
                .iter()
                .any(|keyword| first.eq_ignore_ascii_case(keyword))
        })
}

pub fn replaceable(
    mut tabs: impl Iterator<Item = (u64, bool)>,
    slot: Option<u64>,
) -> Option<usize> {
    let wanted = slot?;
    tabs.position(|(id, pinned)| id == wanted && !pinned)
}

#[cfg(test)]
mod tests {
    use super::replaceable;

    #[test]
    fn a_result_pinned_or_closed_while_the_statement_ran_is_left_alone() {
        let tabs = [(1, true), (2, false)];
        assert_eq!(replaceable(tabs.into_iter(), Some(2)), Some(1));
        assert_eq!(replaceable(tabs.into_iter(), Some(1)), None);
        assert_eq!(replaceable(tabs.into_iter(), Some(7)), None);
        assert_eq!(replaceable(tabs.into_iter(), None), None);
    }
}
