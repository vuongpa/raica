use gpui::{App, Entity, Task};
use raica_ui::{Completion, CompletionSource, Completions, IconName};

use crate::{
    connections::{ConnectionHub, SessionKey},
    i18n::tr,
    sql::suggest::{self, SuggestionKind},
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
        let Some(before) = text.get(..cursor) else {
            return Task::ready(empty);
        };
        let (qualifier, prefix) = suggest::qualifier_and_prefix(before);
        if !manual && qualifier.is_none() && prefix.is_empty() {
            return Task::ready(empty);
        }
        let qualifier = qualifier.map(str::to_string);
        let prefix = prefix.to_string();
        let replace = cursor - prefix.len()..cursor;
        let hub = self.hub.clone();
        let key = self.key.clone();
        let references = hub
            .read(cx)
            .catalog(&key)
            .map(|catalog| suggest::references(text, catalog))
            .unwrap_or_default();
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
                        suggest::suggest(qualifier.as_deref(), &prefix, &references, catalog)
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
                            };
                            let mut completion = Completion::new(item.label);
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
