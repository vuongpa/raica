use raica_domain::TableRef;

use crate::connections::Catalog;

const LIMIT: usize = 60;

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "JOIN",
    "LEFT JOIN",
    "INNER JOIN",
    "ON",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS",
    "NULL",
    "LIKE",
    "ILIKE",
    "BETWEEN",
    "EXISTS",
    "GROUP BY",
    "ORDER BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "DISTINCT",
    "AS",
    "ASC",
    "DESC",
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "COALESCE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "ALTER TABLE",
    "DROP TABLE",
    "TRUNCATE",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "UNION",
    "WITH",
    "RETURNING",
    "EXPLAIN",
    "ANALYZE",
    "NOW",
    "INTERVAL",
    "CURRENT_DATE",
    "CURRENT_TIMESTAMP",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuggestionKind {
    Column,
    Table,
    Schema,
    Keyword,
    Join,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub label: String,
    pub detail: String,
    pub kind: SuggestionKind,
    pub insert: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub table: TableRef,
    pub schema: Option<String>,
    pub alias: Option<String>,
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn words(text: &str) -> Vec<&str> {
    text.split(|character: char| !(is_word(character) || character == '.' || character == ','))
        .flat_map(|chunk| chunk.split_inclusive(','))
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_keyword(word: &str) -> bool {
    KEYWORDS.iter().any(|keyword| {
        keyword
            .split(' ')
            .any(|part| part.eq_ignore_ascii_case(word))
    }) || ["left", "right", "full", "cross", "outer", "using", "inner"]
        .iter()
        .any(|extra| extra.eq_ignore_ascii_case(word))
}

pub fn tables_to_read(references: &[Reference]) -> Vec<TableRef> {
    let mut tables = Vec::new();
    for reference in references {
        if !tables.contains(&reference.table) {
            tables.push(reference.table.clone());
        }
    }
    tables
}

pub fn references(text: &str, catalog: &Catalog) -> Vec<Reference> {
    let cleaned: String = text
        .chars()
        .filter(|character| !matches!(character, '"' | '`'))
        .collect();
    let words = words(&cleaned);
    let mut found = Vec::new();
    let mut expects_table = false;
    let mut index = 0;
    while index < words.len() {
        let word = words[index];
        let name = word.trim_end_matches(',');
        if expects_table {
            let (schema, table) = match name.rsplit_once('.') {
                Some((schema, table)) => (Some(schema), table),
                None => (None, name),
            };
            expects_table = false;
            let written = schema.map(str::to_string);
            if let Some(table) = catalog.resolve(schema, table) {
                let mut alias = None;
                let mut continues = word.ends_with(',');
                if !continues {
                    let mut next = index + 1;
                    if words
                        .get(next)
                        .is_some_and(|w| w.eq_ignore_ascii_case("as"))
                    {
                        next += 1;
                    }
                    if let Some(candidate) = words.get(next) {
                        let bare = candidate.trim_end_matches(',');
                        if !is_keyword(bare) && !bare.is_empty() {
                            alias = Some(bare.to_string());
                            continues = candidate.ends_with(',');
                            index = next;
                        }
                    }
                }
                found.push(Reference {
                    table: table.clone(),
                    schema: written,
                    alias,
                });
                expects_table = continues;
            }
        } else if ["from", "join", "update", "into"]
            .iter()
            .any(|keyword| keyword.eq_ignore_ascii_case(name))
        {
            expects_table = true;
        }
        index += 1;
    }
    found
}

pub fn qualifier_and_prefix(before_cursor: &str) -> (Option<&str>, &str) {
    let prefix_start = before_cursor
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(*character))
        .last()
        .map_or(before_cursor.len(), |(index, _)| index);
    let (head, prefix) = before_cursor.split_at(prefix_start);
    let Some(head) = head.strip_suffix('.') else {
        return (None, prefix);
    };
    let head = head.trim_end_matches(['"', '`']);
    let qualifier_start = head
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_word(*character))
        .last()
        .map_or(head.len(), |(index, _)| index);
    (
        Some(&head[qualifier_start..]).filter(|qualifier| !qualifier.is_empty()),
        prefix,
    )
}

pub fn suggest(
    qualifier: Option<&str>,
    prefix: &str,
    references: &[Reference],
    catalog: &Catalog,
) -> Vec<Suggestion> {
    let needle = prefix.to_lowercase();
    let matches = |label: &str| {
        let label = label.to_lowercase();
        label.starts_with(&needle) && label != needle
    };
    let mut found: Vec<Suggestion> = Vec::new();
    let mut push = |label: &str, detail: &str, kind: SuggestionKind| {
        if found.len() < LIMIT && matches(label) && !found.iter().any(|item| item.label == label) {
            found.push(Suggestion {
                label: label.to_string(),
                detail: detail.to_string(),
                kind,
                insert: None,
            });
        }
    };
    let columns_of = |table: &TableRef| {
        catalog
            .structures
            .get(table)
            .into_iter()
            .flat_map(|structure| &structure.columns)
    };

    if let Some(qualifier) = qualifier {
        if let Some(tables) = catalog
            .tables
            .iter()
            .find(|(schema, _)| schema.eq_ignore_ascii_case(qualifier))
            .map(|(_, tables)| tables)
        {
            for summary in tables {
                push(&summary.table.name, "", SuggestionKind::Table);
            }
        } else {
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
                })
                .map(|reference| &reference.table);
            for column in target.into_iter().flat_map(columns_of) {
                push(&column.name, &column.type_name, SuggestionKind::Column);
            }
        }
    } else if !needle.is_empty() {
        for reference in references {
            for column in columns_of(&reference.table) {
                push(&column.name, &column.type_name, SuggestionKind::Column);
            }
        }
        for summary in catalog.all_tables() {
            push(
                &summary.table.name,
                &summary.table.schema,
                SuggestionKind::Table,
            );
        }
        for schema in &catalog.schemas {
            push(schema, "schema", SuggestionKind::Schema);
        }
        let lowercase = prefix.chars().all(|c| !c.is_uppercase());
        for keyword in KEYWORDS {
            let keyword = if lowercase {
                keyword.to_lowercase()
            } else {
                keyword.to_string()
            };
            push(&keyword, "", SuggestionKind::Keyword);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use raica_domain::{ColumnDetail, TableKind, TableStructure, TableSummary};

    use super::*;

    fn catalog() -> Catalog {
        let table = TableRef {
            schema: "demo".into(),
            name: "orders".into(),
        };
        let mut catalog = Catalog {
            schemas: vec!["demo".into()],
            ..Default::default()
        };
        catalog.tables.insert(
            "demo".into(),
            vec![TableSummary {
                table: table.clone(),
                kind: TableKind::Table,
                estimated_rows: None,
            }],
        );
        catalog.structures.insert(
            table,
            TableStructure {
                columns: vec![ColumnDetail {
                    name: "status".into(),
                    type_name: "text".into(),
                    nullable: false,
                    default: None,
                    primary_key: false,
                }],
                ..Default::default()
            },
        );
        catalog
    }

    #[test]
    fn a_table_named_many_times_is_read_once() {
        let catalog = catalog();
        let text = "insert into demo.orders values (1); ".repeat(200);
        let references = references(&text, &catalog);
        assert_eq!(references.len(), 200);
        assert_eq!(tables_to_read(&references), [references[0].table.clone()]);
    }

    #[test]
    fn alias_dot_suggests_columns_of_the_aliased_table() {
        let catalog = catalog();
        let text = "select o. from demo.orders o where 1=1";
        let references = references(text, &catalog);
        assert_eq!(references[0].alias.as_deref(), Some("o"));
        let (qualifier, prefix) = qualifier_and_prefix("select o.");
        let found = suggest(qualifier, prefix, &references, &catalog);
        assert_eq!(found[0].label, "status");
    }

    #[test]
    fn a_keyword_after_the_table_is_not_an_alias() {
        let references = references("select * from orders where id = 1", &catalog());
        assert_eq!(references[0].alias, None);
    }

    #[test]
    fn a_large_schema_offers_only_the_first_matches() {
        let mut catalog = catalog();
        let table = catalog.tables["demo"][0].clone();
        let named = |number: usize| {
            let mut summary = table.clone();
            summary.table.name = format!("t_{number:04}");
            summary
        };
        catalog
            .tables
            .insert("demo".into(), (1..=5000).map(named).collect());
        let found = suggest(None, "t", &[], &catalog);
        assert_eq!(found.len(), LIMIT);
        assert_eq!(found[LIMIT - 1].label, format!("t_{LIMIT:04}"));
    }

    #[test]
    fn prefix_offers_tables_and_keywords() {
        let found = suggest(None, "or", &[], &catalog());
        let labels: Vec<_> = found.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(labels, ["orders", "order by"]);
    }
}
