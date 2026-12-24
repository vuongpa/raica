use raica_domain::{Engine, TableRef, TableStructure, sql::quote_identifier};

use super::suggest::{Reference, Suggestion, SuggestionKind, qualifier_and_prefix};
use crate::connections::Catalog;

const RESERVED: &[&str] = &[
    "all",
    "analyze",
    "and",
    "any",
    "array",
    "as",
    "asc",
    "between",
    "both",
    "by",
    "case",
    "cast",
    "check",
    "collate",
    "column",
    "condition",
    "constraint",
    "create",
    "cross",
    "default",
    "delete",
    "desc",
    "distinct",
    "do",
    "drop",
    "else",
    "end",
    "except",
    "exists",
    "false",
    "for",
    "foreign",
    "from",
    "full",
    "grant",
    "group",
    "having",
    "in",
    "index",
    "inner",
    "insert",
    "intersect",
    "interval",
    "into",
    "is",
    "join",
    "key",
    "leading",
    "left",
    "like",
    "limit",
    "natural",
    "not",
    "null",
    "offset",
    "on",
    "only",
    "or",
    "order",
    "outer",
    "primary",
    "range",
    "rank",
    "read",
    "references",
    "release",
    "returning",
    "right",
    "rows",
    "select",
    "set",
    "table",
    "then",
    "to",
    "trailing",
    "true",
    "union",
    "unique",
    "update",
    "user",
    "using",
    "values",
    "when",
    "where",
    "window",
    "with",
    "write",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place<'a> {
    Name {
        qualifier: Option<&'a str>,
        prefix: &'a str,
    },
    Star {
        qualifier: Option<&'a str>,
    },
    Join {
        prefix: &'a str,
    },
    Condition {
        prefix: &'a str,
    },
}

fn last_word(text: &str) -> &str {
    text.rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default()
}

fn opens_a_column(before: &str) -> bool {
    let before = before.trim_end();
    before.ends_with(',')
        || ["select", "distinct"]
            .iter()
            .any(|word| last_word(before).eq_ignore_ascii_case(word))
}

pub fn place(before: &str) -> (usize, Place<'_>) {
    if let Some(head) = before.strip_suffix('*') {
        let (qualifier, _) = qualifier_and_prefix(head);
        let start = match qualifier {
            Some(qualifier) => head[..head.rfind(qualifier).unwrap_or(head.len())]
                .trim_end_matches(['"', '`'])
                .len(),
            None => head.len(),
        };
        if opens_a_column(&head[..start]) {
            return (start, Place::Star { qualifier });
        }
    }
    let (qualifier, prefix) = qualifier_and_prefix(before);
    let start = before.len() - prefix.len();
    let head = &before[..start];
    if qualifier.is_none() && head.ends_with(char::is_whitespace) {
        let word = last_word(head.trim_end());
        if word.eq_ignore_ascii_case("join") {
            return (start, Place::Join { prefix });
        }
        if word.eq_ignore_ascii_case("on") {
            return (start, Place::Condition { prefix });
        }
    }
    (start, Place::Name { qualifier, prefix })
}

fn written(engine: Engine, name: &str) -> String {
    let plain = name.chars().enumerate().all(|(index, c)| {
        c == '_'
            || c.is_ascii_lowercase()
            || (!engine.dialect().rules().lowercases_names && c.is_ascii_uppercase())
            || (index > 0 && c.is_ascii_digit())
    });
    if plain && !RESERVED.iter().any(|word| word.eq_ignore_ascii_case(name)) {
        name.to_string()
    } else {
        quote_identifier(engine.dialect(), name)
    }
}

fn named(engine: Engine, reference: &Reference) -> String {
    match &reference.alias {
        Some(alias) => alias.clone(),
        None => written(engine, &reference.table.name),
    }
}

fn equals(
    engine: Engine,
    left: &str,
    left_columns: &[String],
    right: &str,
    right_columns: &[String],
) -> String {
    left_columns
        .iter()
        .zip(right_columns)
        .map(|(from, to)| {
            format!(
                "{left}.{} = {right}.{}",
                written(engine, from),
                written(engine, to)
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn suggestion(label: String, detail: String, kind: SuggestionKind) -> Suggestion {
    Suggestion {
        label,
        detail,
        kind,
        insert: None,
    }
}

fn structure<'a>(catalog: &'a Catalog, table: &TableRef) -> Option<&'a TableStructure> {
    catalog.structures.get(table)
}

fn alias_for(engine: Engine, table: &TableRef, references: &[Reference]) -> Option<String> {
    let taken = |name: &str| {
        references
            .iter()
            .any(|reference| named(engine, reference).eq_ignore_ascii_case(&written(engine, name)))
    };
    if !taken(&table.name) {
        return None;
    }
    (2..)
        .map(|number| format!("{}_{number}", table.name))
        .find(|name| !taken(name))
        .map(|name| written(engine, &name))
}

pub fn joins(
    engine: Engine,
    prefix: &str,
    references: &[Reference],
    catalog: &Catalog,
) -> Vec<Suggestion> {
    let needle = prefix.to_lowercase();
    let mut found: Vec<Suggestion> = Vec::new();
    for base in references {
        let Some(known) = structure(catalog, &base.table) else {
            continue;
        };
        let outgoing = known
            .foreign_keys
            .iter()
            .map(|key| (&key.referenced, key, true));
        let incoming = known
            .references
            .iter()
            .map(|reference| (&reference.table, &reference.key, false));
        for (table, key, forward) in outgoing.chain(incoming) {
            if !table.name.to_lowercase().starts_with(&needle) {
                continue;
            }
            let alias = alias_for(engine, table, references);
            let target = alias
                .clone()
                .unwrap_or_else(|| written(engine, &table.name));
            let mut source = written(engine, &table.name);
            if table.schema != base.table.schema {
                source = format!("{}.{source}", written(engine, &table.schema));
            }
            if let Some(alias) = &alias {
                source = format!("{source} {alias}");
            }
            let from = named(engine, base);
            let condition = if forward {
                equals(
                    engine,
                    &from,
                    &key.columns,
                    &target,
                    &key.referenced_columns,
                )
            } else {
                equals(
                    engine,
                    &target,
                    &key.columns,
                    &from,
                    &key.referenced_columns,
                )
            };
            let label = format!("{source} ON {condition}");
            if !found.iter().any(|item| item.label == label) {
                found.push(suggestion(label, String::new(), SuggestionKind::Join));
            }
        }
    }
    found
}

pub fn conditions(
    engine: Engine,
    prefix: &str,
    references: &[Reference],
    catalog: &Catalog,
) -> Vec<Suggestion> {
    let needle = prefix.to_lowercase();
    let Some((joined, earlier)) = references.split_last() else {
        return Vec::new();
    };
    let mut found: Vec<Suggestion> = Vec::new();
    for other in earlier.iter().rev() {
        for (from, to) in [(joined, other), (other, joined)] {
            let Some(known) = structure(catalog, &from.table) else {
                continue;
            };
            for key in known
                .foreign_keys
                .iter()
                .filter(|key| key.referenced == to.table)
            {
                let label = equals(
                    engine,
                    &named(engine, from),
                    &key.columns,
                    &named(engine, to),
                    &key.referenced_columns,
                );
                if label.to_lowercase().starts_with(&needle)
                    && !found.iter().any(|item| item.label == label)
                {
                    found.push(suggestion(label, String::new(), SuggestionKind::Join));
                }
            }
        }
    }
    found
}

pub fn expansion(
    engine: Engine,
    qualifier: Option<&str>,
    references: &[Reference],
    catalog: &Catalog,
) -> Option<Suggestion> {
    let selected: Vec<(&Reference, Option<String>)> = match qualifier {
        Some(qualifier) => {
            let target = references
                .iter()
                .find(|reference| {
                    reference
                        .alias
                        .as_deref()
                        .is_some_and(|alias| alias.eq_ignore_ascii_case(qualifier))
                })
                .or_else(|| {
                    references
                        .iter()
                        .find(|reference| reference.table.name.eq_ignore_ascii_case(qualifier))
                })?;
            vec![(target, Some(qualifier.to_string()))]
        }
        None => references
            .iter()
            .map(|reference| {
                let prefix = (references.len() > 1).then(|| named(engine, reference));
                (reference, prefix)
            })
            .collect(),
    };
    let mut columns = Vec::new();
    for (reference, prefix) in selected {
        for column in &structure(catalog, &reference.table)?.columns {
            let name = written(engine, &column.name);
            columns.push(match &prefix {
                Some(prefix) => format!("{prefix}.{name}"),
                None => name,
            });
        }
    }
    if columns.is_empty() {
        return None;
    }
    let list = columns.join(", ");
    Some(Suggestion {
        label: list.clone(),
        detail: columns.len().to_string(),
        kind: SuggestionKind::Column,
        insert: Some(list),
    })
}

#[cfg(test)]
mod tests {
    use raica_domain::{
        ColumnDetail, Engine, ForeignKey, Reference as Incoming, TableKind, TableRef,
        TableStructure, TableSummary,
    };

    use super::{Place, conditions, expansion, joins, place};
    use crate::{connections::Catalog, sql::suggest::references};

    fn table(name: &str) -> TableRef {
        TableRef {
            schema: "public".into(),
            name: name.into(),
        }
    }

    fn column(name: &str) -> ColumnDetail {
        ColumnDetail {
            name: name.into(),
            type_name: "int".into(),
            nullable: false,
            default: None,
            primary_key: false,
        }
    }

    fn catalog() -> Catalog {
        let key = ForeignKey {
            name: "orders_customer".into(),
            columns: vec!["customer_id".into()],
            referenced: table("customer"),
            referenced_columns: vec!["id".into()],
        };
        let mut catalog = Catalog::default();
        catalog.tables.insert(
            "public".into(),
            ["orders", "customer"]
                .map(|name| TableSummary {
                    table: table(name),
                    kind: TableKind::Table,
                    estimated_rows: None,
                })
                .to_vec(),
        );
        catalog.structures.insert(
            table("orders"),
            TableStructure {
                columns: vec![column("id"), column("customer_id"), column("Order")],
                foreign_keys: vec![key.clone()],
                ..Default::default()
            },
        );
        catalog.structures.insert(
            table("customer"),
            TableStructure {
                columns: vec![column("id")],
                references: vec![Incoming {
                    table: table("orders"),
                    key,
                }],
                ..Default::default()
            },
        );
        catalog
    }

    fn labels(found: Vec<super::Suggestion>) -> Vec<String> {
        found.into_iter().map(|item| item.label).collect()
    }

    #[test]
    fn knows_where_the_cursor_is() {
        assert_eq!(place("select *"), (7, Place::Star { qualifier: None }));
        assert_eq!(
            place("select a, o.*"),
            (
                10,
                Place::Star {
                    qualifier: Some("o")
                }
            )
        );
        assert!(matches!(place("select a *").1, Place::Name { .. }));
        assert!(matches!(place("select count(*").1, Place::Name { .. }));
        assert_eq!(place("from a join "), (12, Place::Join { prefix: "" }));
        assert_eq!(place("join b on x"), (10, Place::Condition { prefix: "x" }));
        assert!(matches!(place("join").1, Place::Name { .. }));
    }

    #[test]
    fn offers_joins_along_foreign_keys_in_both_directions() {
        let catalog = catalog();
        let from_orders = references("select * from orders o join ", &catalog);
        assert_eq!(
            labels(joins(Engine::Postgres, "", &from_orders, &catalog)),
            ["customer ON o.customer_id = customer.id"]
        );
        let from_customer = references("select * from customer join ", &catalog);
        assert_eq!(
            labels(joins(Engine::Postgres, "or", &from_customer, &catalog)),
            ["orders ON orders.customer_id = customer.id"]
        );
        assert!(joins(Engine::Postgres, "x", &from_customer, &catalog).is_empty());
    }

    #[test]
    fn offers_the_condition_between_the_joined_table_and_an_earlier_one() {
        let catalog = catalog();
        let both = references("select * from orders o join customer c on ", &catalog);
        assert_eq!(
            labels(conditions(Engine::Postgres, "", &both, &catalog)),
            ["o.customer_id = c.id"]
        );
    }

    #[test]
    fn expands_a_star_and_quotes_only_what_needs_it() {
        let catalog = catalog();
        let one = references("select * from orders", &catalog);
        let list = |qualifier, found| {
            expansion(Engine::Postgres, qualifier, found, &catalog).and_then(|item| item.insert)
        };
        assert_eq!(
            list(None, &one).as_deref(),
            Some("id, customer_id, \"Order\"")
        );
        let two = references("select * from orders o join customer c on true", &catalog);
        assert_eq!(
            list(None, &two).as_deref(),
            Some("o.id, o.customer_id, o.\"Order\", c.id")
        );
        assert_eq!(list(Some("c"), &two).as_deref(), Some("c.id"));
        assert_eq!(list(Some("zz"), &two), None);
    }
}
