use gpui::{App, Entity, Task};
use raica_domain::sql::statement_at;
use raica_ui::{Completion, CompletionSource, Completions, IconName};

use crate::{
    connections::{ConnectionHub, SessionKey},
    i18n::tr,
    sql::{
        assist::{self, Place},
        suggest::{self, SuggestionKind},
    },
};

pub struct SqlCompletion {
    pub hub: Entity<ConnectionHub>,
    pub key: SessionKey,
}

impl CompletionSource for SqlCompletion {
    fn completions(
        &self,
        text: &str,
        cursor: usize,
        manual: bool,
        cx: &mut App,
    ) -> Task<Completions> {
        let empty = Completions {
            replace: cursor..cursor,
            items: Vec::new(),
        };
        let hub = self.hub.clone();
        let key = self.key.clone();
        let engine = hub.read(cx).engine(key.connection);
        let statement = statement_at(text, engine, cursor)
            .filter(|range| range.start <= cursor)
            .unwrap_or(cursor..cursor);
        let Some(before) = text.get(statement.start..cursor) else {
            return Task::ready(empty);
        };
        let (start, place) = assist::place(before);
        if !manual
            && matches!(
                place,
                Place::Name {
                    qualifier: None,
                    prefix: ""
                }
            )
        {
            return Task::ready(empty);
        }
        let replace = statement.start + start..cursor;
        let scope = match place {
            Place::Join { .. } | Place::Condition { .. } => &before[..start],
            Place::Name { .. } | Place::Star { .. } => {
                &text[statement.start..statement.end.max(cursor)]
            }
        };
        let references = hub
            .read(cx)
            .catalog(&key)
            .map(|catalog| suggest::references(scope, catalog))
            .unwrap_or_default();
        let asked = before.to_string();
        let opened = hub.read(cx).opened(&key).is_some();
        let loads: Vec<_> = references
            .iter()
            .filter(|_| opened)
            .map(|reference| {
                let table = reference.table.clone();
                hub.update(cx, |hub, cx| hub.structure(&key, table, cx))
            })
            .collect();
        cx.spawn(async move |cx| {
            for load in loads {
                load.await.ok();
            }
            cx.update(|cx| {
                let table_detail = tr(cx).completion_table();
                let items = hub
                    .read(cx)
                    .catalog(&key)
                    .map(|catalog| {
                        let names = |qualifier, prefix| {
                            suggest::suggest(qualifier, prefix, &references, catalog)
                        };
                        match assist::place(&asked).1 {
                            Place::Name { qualifier, prefix } => names(qualifier, prefix),
                            Place::Star { qualifier } => {
                                assist::expansion(engine, qualifier, &references, catalog)
                                    .into_iter()
                                    .collect()
                            }
                            Place::Join { prefix } => {
                                let mut found = assist::joins(engine, prefix, &references, catalog);
                                found.extend(names(None, prefix));
                                found
                            }
                            Place::Condition { prefix } => {
                                let mut found =
                                    assist::conditions(engine, prefix, &references, catalog);
                                found.extend(names(None, prefix));
                                found
                            }
                        }
                    })
                    .unwrap_or_default();
                Completions {
                    replace,
                    items: items
                        .into_iter()
                        .map(|item| {
                            let (icon, detail) = match item.kind {
                                SuggestionKind::Column => (Some(IconName::Columns), item.detail),
                                SuggestionKind::Table if item.detail.is_empty() => {
                                    (Some(IconName::Table), table_detail.to_string())
                                }
                                SuggestionKind::Table => (Some(IconName::Table), item.detail),
                                SuggestionKind::Schema => (Some(IconName::Folder), item.detail),
                                SuggestionKind::Keyword => (None, item.detail),
                                SuggestionKind::Join => (Some(IconName::Link), item.detail),
                            };
                            let mut completion = Completion::new(item.label);
                            if let Some(insert) = item.insert {
                                completion = completion.insert(insert);
                            }
                            if let Some(icon) = icon {
                                completion = completion.icon(icon);
                            }
                            if !detail.is_empty() {
                                completion = completion.detail(detail);
                            }
                            completion
                        })
                        .collect(),
                }
            })
        })
    }
}
