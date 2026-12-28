use gpui::{App, Entity, Task};
use raica_domain::sql::{AGGREGATE_KEYS, FILTER_OPERATORS, FIND_KEYS, READ_STAGES};
use raica_ui::{CompletionSource, Completions};

use super::completion::completion;
use super::suggest::{Suggestion, SuggestionKind};
use crate::connections::{Catalog, ConnectionHub, SessionKey};

const LIMIT: usize = 60;

const COLLECTION: &str = "collection";
const FILTER: &str = "filter";
const PIPELINE: &str = "pipeline";
const MATCH: &str = "$match";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Root,
    Collection,
    Fields,
    Filter,
    Pipeline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Context {
    pub scope: Scope,
    pub collection: Option<String>,
}

pub fn prefix_at(before: &str) -> &str {
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| character.is_alphanumeric() || matches!(character, '_' | '$'))
        .last()
        .map_or(before.len(), |(index, _)| index);
    &before[start..]
}

pub fn context_at(before: &str) -> Context {
    let mut stack = vec![Scope::Root];
    let mut key = String::new();
    let mut collection = None;
    let mut index = 0;
    while index < before.len() {
        match before.as_bytes()[index] {
            b'"' => {
                let (value, next) = string_at(before, index);
                if before[next..].trim_start().starts_with(':') {
                    key = value;
                } else if stack.last() == Some(&Scope::Root) && key == COLLECTION {
                    if next < before.len() {
                        collection = Some(value);
                    } else {
                        stack.push(Scope::Collection);
                    }
                }
                index = next;
            }
            b'{' => {
                let top = stack.last().copied().unwrap_or(Scope::Root);
                stack.push(opened(top, &key));
                key.clear();
                index += 1;
            }
            b'[' => {
                let top = stack.last().copied().unwrap_or(Scope::Root);
                stack.push(if key == PIPELINE {
                    Scope::Pipeline
                } else {
                    top
                });
                key.clear();
                index += 1;
            }
            b'}' | b']' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                key.clear();
                index += 1;
            }
            b',' => {
                key.clear();
                index += 1;
            }
            _ => index += 1,
        }
    }
    Context {
        scope: stack.last().copied().unwrap_or(Scope::Root),
        collection,
    }
}

fn opened(top: Scope, key: &str) -> Scope {
    match (top, key) {
        (Scope::Pipeline, "") => Scope::Pipeline,
        (Scope::Pipeline, MATCH) => Scope::Filter,
        (Scope::Pipeline, _) => Scope::Fields,
        (Scope::Root, FILTER) => Scope::Filter,
        (Scope::Root, "sort") | (Scope::Root, "projection") => Scope::Fields,
        (_, _) => top,
    }
}

fn string_at(text: &str, start: usize) -> (String, usize) {
    let mut value = String::new();
    let mut escaped = false;
    for (offset, character) in text[start + 1..].char_indices() {
        if escaped {
            value.push(character);
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '"' => return (value, start + 1 + offset + character.len_utf8()),
            _ => value.push(character),
        }
    }
    (value, text.len())
}

pub fn candidates(context: &Context, prefix: &str, catalog: &Catalog) -> Vec<Suggestion> {
    let needle = prefix.to_lowercase();
    let mut found: Vec<Suggestion> = Vec::new();
    let mut push = |label: &str, detail: &str, kind: SuggestionKind| {
        let lower = label.to_lowercase();
        if found.len() < LIMIT
            && lower.starts_with(&needle)
            && lower != needle
            && !found.iter().any(|item| item.label == lower)
        {
            found.push(Suggestion {
                label: label.to_string(),
                detail: detail.to_string(),
                kind,
                insert: None,
            });
        }
    };
    match context.scope {
        Scope::Root => {
            for key in FIND_KEYS.iter().chain(AGGREGATE_KEYS.iter()) {
                push(key, "", SuggestionKind::Keyword);
            }
        }
        Scope::Collection => {
            for summary in catalog.all_tables() {
                push(
                    &summary.table.name,
                    &summary.table.schema,
                    SuggestionKind::Table,
                );
            }
        }
        Scope::Pipeline => {
            for stage in READ_STAGES {
                push(stage, "", SuggestionKind::Keyword);
            }
        }
        Scope::Filter | Scope::Fields => {
            if let Some(name) = context.collection.as_deref()
                && let Some(structure) = catalog
                    .resolve(None, name)
                    .and_then(|table| catalog.structures.get(table))
            {
                for column in &structure.columns {
                    push(&column.name, &column.type_name, SuggestionKind::Column);
                }
            }
            if context.scope == Scope::Filter {
                for operator in FILTER_OPERATORS {
                    push(operator, "", SuggestionKind::Keyword);
                }
            }
        }
    }
    found
}

pub struct MongoCompletion {
    pub hub: Entity<ConnectionHub>,
    pub key: SessionKey,
}

impl CompletionSource for MongoCompletion {
    fn completions(
        &self,
        text: &str,
        cursor: usize,
        manual: bool,
        cx: &mut App,
    ) -> Task<Completions> {
        let cursor = cursor.min(text.len());
        let before = &text[..cursor];
        let prefix = prefix_at(before).to_string();
        if !manual && prefix.is_empty() {
            return Task::ready(Completions {
                replace: cursor..cursor,
                items: Vec::new(),
            });
        }
        let context = context_at(before);
        let replace = before.len() - prefix.len()..cursor;
        let hub = self.hub.clone();
        let key = self.key.clone();
        let asked = match (context.collection.clone(), hub.read(cx).opened(&key)) {
            (Some(name), Some(_)) => hub
                .read(cx)
                .catalog(&key)
                .and_then(|catalog| catalog.resolve(None, &name).cloned()),
            (_, _) => None,
        };
        let loads: Vec<_> = asked
            .into_iter()
            .map(|table| hub.update(cx, |hub, cx| hub.structure(&key, table, cx)))
            .collect();
        cx.spawn(async move |cx| {
            for load in loads {
                load.await.ok();
            }
            cx.update(|cx| {
                let items = hub
                    .read(cx)
                    .catalog(&key)
                    .map(|catalog| candidates(&context, &prefix, catalog))
                    .unwrap_or_default();
                Completions {
                    replace,
                    items: items.iter().map(|item| completion(item, "")).collect(),
                }
            })
        })
    }

    fn is_trigger(&self, typed: char) -> bool {
        typed.is_alphanumeric() || matches!(typed, '_' | '$')
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::{ColumnDetail, TableKind, TableRef, TableStructure, TableSummary};

    use super::*;

    fn catalog() -> Catalog {
        let table = TableRef {
            schema: "shop".into(),
            name: "orders".into(),
        };
        let mut catalog = Catalog::default();
        catalog.tables.insert(
            "shop".into(),
            vec![TableSummary {
                table: table.clone(),
                kind: TableKind::Table,
                estimated_rows: None,
            }],
        );
        catalog.structures.insert(
            table,
            TableStructure {
                columns: vec![
                    ColumnDetail {
                        name: "status".into(),
                        type_name: "text".into(),
                        nullable: false,
                        default: None,
                        primary_key: false,
                    },
                    ColumnDetail {
                        name: "total".into(),
                        type_name: "numeric".into(),
                        nullable: false,
                        default: None,
                        primary_key: false,
                    },
                ],
                ..Default::default()
            },
        );
        catalog
    }

    fn labels(found: &[Suggestion]) -> Vec<&str> {
        found.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn the_top_level_offers_the_keys_the_reader_accepts() {
        let root = context_at("{\"");
        assert_eq!(root.scope, Scope::Root);
        assert_eq!(
            labels(&candidates(&root, "s", &catalog())),
            ["sort", "skip"]
        );
        let after = context_at(r#"{"collection": "orders", "pi"#);
        assert_eq!(after.scope, Scope::Root);
        assert_eq!(labels(&candidates(&after, "pi", &catalog())), ["pipeline"]);
    }

    #[test]
    fn a_collection_name_completes_from_the_catalog() {
        let context = context_at(r#"{"collection": "o"#);
        assert_eq!(context.scope, Scope::Collection);
        let found = candidates(&context, "o", &catalog());
        assert_eq!(labels(&found), ["orders"]);
        assert_eq!(found[0].detail, "shop");
    }

    #[test]
    fn a_filter_offers_the_fields_of_the_named_collection_and_the_operators() {
        let context = context_at(r#"{"collection": "orders", "filter": {"t"#);
        assert_eq!(context.collection.as_deref(), Some("orders"));
        assert_eq!(context.scope, Scope::Filter);
        assert_eq!(labels(&candidates(&context, "t", &catalog())), ["total"]);
        let opened = context_at(r#"{"collection": "orders", "filter": {"#);
        let every = candidates(&opened, "", &catalog());
        assert_eq!(&labels(&every)[..2], ["status", "total"]);
        assert_eq!(labels(&every).len(), 2 + FILTER_OPERATORS.len());
        let operators = candidates(
            &context_at(r#"{"collection": "orders", "filter": {"$g"#),
            "$g",
            &catalog(),
        );
        assert_eq!(labels(&operators), ["$gt", "$gte"]);
    }

    #[test]
    fn a_pipeline_offers_the_stages_the_reader_allows() {
        let stage = context_at(r#"{"collection": "orders", "pipeline": [{"$mat"#);
        assert_eq!(stage.scope, Scope::Pipeline);
        assert_eq!(labels(&candidates(&stage, "$mat", &catalog())), ["$match"]);
        let open = context_at(r#"{"collection": "orders", "pipeline": ["#);
        assert_eq!(open.scope, Scope::Pipeline);
        let stages = candidates(&open, "", &catalog());
        assert_eq!(stages.len(), READ_STAGES.len());
        assert!(
            stages
                .iter()
                .all(|item| item.kind == SuggestionKind::Keyword)
        );
    }

    #[test]
    fn a_match_body_offers_fields_and_operators() {
        let context = context_at(r#"{"collection": "orders", "pipeline": [{"$match": {"t"#);
        assert_eq!(context.scope, Scope::Filter);
        assert_eq!(labels(&candidates(&context, "t", &catalog())), ["total"]);
        let operators = candidates(
            &context_at(r#"{"collection": "orders", "pipeline": [{"$match": {"$g"#),
            "$g",
            &catalog(),
        );
        assert_eq!(labels(&operators), ["$gt", "$gte"]);
    }

    #[test]
    fn a_sort_and_a_projection_offer_fields_and_not_operators() {
        for text in [
            r#"{"collection": "orders", "sort": {"t"#,
            r#"{"collection": "orders", "projection": {"t"#,
        ] {
            let context = context_at(text);
            assert_eq!(context.scope, Scope::Fields, "{text}");
            assert_eq!(labels(&candidates(&context, "t", &catalog())), ["total"]);
        }
    }

    #[test]
    fn a_nested_logical_operator_stays_a_filter() {
        let context = context_at(r#"{"collection": "orders", "filter": {"$or": [{"t"#);
        assert_eq!(context.scope, Scope::Filter);
        assert_eq!(labels(&candidates(&context, "t", &catalog())), ["total"]);
        let operators = candidates(
            &context_at(r#"{"collection": "orders", "filter": {"$and": [{"$g"#),
            "$g",
            &catalog(),
        );
        assert_eq!(labels(&operators), ["$gt", "$gte"]);
    }

    #[test]
    fn a_prefix_is_the_word_being_typed() {
        assert_eq!(prefix_at(r#"{"collection": "orders", "filt"#), "filt");
        assert_eq!(prefix_at(r#"{"collection": "#), "");
        assert_eq!(prefix_at(r#"{"collection": "or"#), "or");
        assert_eq!(prefix_at(r#"{"pipeline": [{"$gr"#), "$gr");
    }
}
