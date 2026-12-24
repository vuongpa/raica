use std::ops::Range;

use raica_domain::{Engine, TableSummary, sql::script_statements};

use super::suggest::references;
use crate::connections::Catalog;

#[derive(Debug, PartialEq, Eq)]
pub struct Named<'a> {
    pub range: Range<usize>,
    pub table: &'a TableSummary,
}

pub fn object_at<'a>(
    script: &str,
    engine: Engine,
    offset: usize,
    catalog: &'a Catalog,
    current_schema: Option<&str>,
) -> Option<Named<'a>> {
    let range = word_at(script, offset)?;
    let name = &script[range.clone()];
    let qualifier = qualifier_of(&script[..range.start]);
    let statement = script_statements(script, engine.dialect())
        .into_iter()
        .find(|statement| statement.start <= range.start && range.end <= statement.end)
        .map_or("", |statement| &script[statement]);
    let referenced = references(statement, catalog);
    let find = |schema: Option<&str>, name: &str| {
        let mut matching = catalog.all_tables().filter(|summary| {
            summary.table.name.eq_ignore_ascii_case(name)
                && schema.is_none_or(|schema| summary.table.schema.eq_ignore_ascii_case(schema))
        });
        let first = matching.next()?;
        let preferred = current_schema.and_then(|current| {
            std::iter::once(first)
                .chain(matching)
                .find(|summary| summary.table.schema.eq_ignore_ascii_case(current))
        });
        Some(preferred.unwrap_or(first))
    };
    let table = match qualifier {
        Some(schema) => find(Some(schema), name),
        None => referenced
            .iter()
            .find(|reference| {
                reference
                    .alias
                    .as_deref()
                    .is_some_and(|alias| alias.eq_ignore_ascii_case(name))
            })
            .or_else(|| {
                referenced
                    .iter()
                    .find(|reference| reference.table.name.eq_ignore_ascii_case(name))
            })
            .and_then(|reference| find(reference.schema.as_deref(), &reference.table.name))
            .or_else(|| find(None, name))
            .or_else(|| {
                let member = member_of(&script[range.end..])?;
                find(Some(name), member)
            }),
    }?;
    Some(Named { range, table })
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn quote(character: char) -> bool {
    matches!(character, '"' | '`')
}

fn word_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let before = text.get(..offset)?;
    let start = before
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(*character))
        .last()
        .map_or(offset, |(index, _)| index);
    let end = text[offset..]
        .find(|character| !is_word(character))
        .map_or(text.len(), |found| offset + found);
    (start < end).then_some(start..end)
}

fn qualifier_of(before: &str) -> Option<&str> {
    let head = before
        .trim_end_matches(quote)
        .strip_suffix('.')?
        .trim_end_matches(quote);
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(*character))
        .last()?
        .0;
    Some(&head[start..])
}

fn member_of(after: &str) -> Option<&str> {
    let tail = after
        .trim_start_matches(quote)
        .strip_prefix('.')?
        .trim_start_matches(quote);
    let end = tail
        .find(|character| !is_word(character))
        .unwrap_or(tail.len());
    Some(&tail[..end])
}

#[cfg(test)]
mod tests {
    use raica_domain::{Engine, TableKind, TableRef, TableSummary};

    use super::object_at;
    use crate::connections::Catalog;

    fn catalog() -> Catalog {
        let summary = |schema: &str, name: &str| TableSummary {
            table: TableRef {
                schema: schema.into(),
                name: name.into(),
            },
            kind: TableKind::Table,
            estimated_rows: None,
        };
        let mut catalog = Catalog::default();
        catalog.tables.insert(
            "audit".into(),
            vec![summary("audit", "orders"), summary("audit", "log")],
        );
        catalog.tables.insert(
            "public".into(),
            vec![summary("public", "orders"), summary("public", "customer")],
        );
        catalog
    }

    fn opened(script: &str, at: &str) -> Option<String> {
        let offset = script.find(at).unwrap();
        let catalog = catalog();
        object_at(script, Engine::Postgres, offset, &catalog, Some("public"))
            .map(|named| format!("{}.{}", named.table.table.schema, named.table.table.name))
    }

    #[test]
    fn a_table_name_or_its_alias_opens_the_table() {
        let script = "select o.id from orders o join customer as c on c.id = o.customer_id";
        assert_eq!(opened(script, "orders").as_deref(), Some("public.orders"));
        assert_eq!(opened(script, "o.id").as_deref(), Some("public.orders"));
        assert_eq!(opened(script, "c.id").as_deref(), Some("public.customer"));
        assert_eq!(
            opened(script, "customer as").as_deref(),
            Some("public.customer")
        );
        assert_eq!(opened(script, "customer_id"), None);
        assert_eq!(opened(script, "select"), None);
        assert_eq!(opened(script, "id from"), None);
    }

    #[test]
    fn a_schema_written_out_wins_over_the_current_one() {
        let script = "select * from audit.\"orders\"";
        assert_eq!(opened(script, "orders").as_deref(), Some("audit.orders"));
        assert_eq!(opened(script, "audit").as_deref(), Some("audit.orders"));
    }

    #[test]
    fn an_alias_belongs_to_its_own_statement() {
        let script = "select * from orders x;\nselect x.id from customer x";
        assert_eq!(opened(script, "x.id").as_deref(), Some("public.customer"));
        assert_eq!(opened(script, "x;").as_deref(), Some("public.orders"));
    }
}
