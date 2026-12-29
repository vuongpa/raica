use raica_domain::{
    Dialect, Result, Session,
    sql::{quote_identifier, text_literal},
};

use super::{
    Altered, Column, OWN, Part, PartKind, Phase, Reason, Schema, Shape as ColumnShape, Step, Table,
    View, mark, mentions,
};
use crate::analyze::read::{Grid, grid, value};

pub struct Shape {
    pub type_name: String,
    pub collation: Option<String>,
    pub not_null: bool,
    pub generated: String,
}

pub fn alter(
    table: &str,
    definition: &str,
    new: &Shape,
    old: &Shape,
) -> std::result::Result<Altered, Reason> {
    if new.generated != old.generated {
        return Err(Reason::Generated);
    }
    let retyped = new.type_name != old.type_name || new.collation != old.collation;
    Ok(Altered {
        steps: vec![Step::new(
            Phase::AlterColumn,
            format!("ALTER TABLE {table} MODIFY COLUMN {definition}"),
        )],
        destructive: retyped || (new.not_null && !old.not_null),
        retyped,
    })
}

struct Facts {
    name: String,
    type_name: String,
    collation: Option<String>,
    charset: Option<String>,
    not_null: bool,
    generated: String,
}

struct Reader<'a> {
    session: &'a dyn Session,
    schema: &'a str,
}

pub(super) async fn read(session: &dyn Session, schema: &str) -> Result<Schema> {
    let reader = Reader { session, schema };
    let mut found = Schema {
        views: reader.views().await?,
        ..Schema::default()
    };
    let names = reader
        .grid(
            "SELECT table_name FROM information_schema.tables \
             WHERE table_schema = $schema AND table_type = 'BASE TABLE' ORDER BY table_name",
        )
        .await?;
    let columns = reader
        .grid(
            "SELECT table_name, column_name, column_type, collation_name, character_set_name, \
             is_nullable, extra FROM information_schema.columns WHERE table_schema = $schema",
        )
        .await?;
    let keys = reader
        .grid(
            "SELECT table_name, index_name, column_name FROM information_schema.statistics \
             WHERE table_schema = $schema ORDER BY table_name, index_name, seq_in_index",
        )
        .await?;
    let references = reader
        .grid(
            "SELECT table_name, constraint_name, column_name, referenced_table_schema, \
             referenced_table_name, referenced_column_name \
             FROM information_schema.key_column_usage \
             WHERE table_schema = $schema AND referenced_table_name IS NOT NULL \
             ORDER BY table_name, constraint_name, ordinal_position",
        )
        .await?;
    for row in &names {
        let name = value(row, 0);
        let show = format!(
            "SHOW CREATE TABLE {}.{}",
            quote_identifier(Dialect::Mysql, schema),
            quote_identifier(Dialect::Mysql, &name)
        );
        let shown = grid(session, &show).await?;
        let text = shown.first().map(|row| value(row, 1)).unwrap_or_default();
        found
            .tables
            .push(reader.table(&name, &text, &columns, &keys, &references));
    }
    Ok(found)
}

impl Reader<'_> {
    async fn grid(&self, statement: &str) -> Result<Grid> {
        let literal = text_literal(Dialect::Mysql, self.schema);
        grid(self.session, &statement.replace("$schema", &literal)).await
    }

    async fn views(&self) -> Result<Vec<View>> {
        let rows = self
            .grid(
                "SELECT table_name, view_definition, check_option, security_type \
                 FROM information_schema.views WHERE table_schema = $schema ORDER BY table_name",
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let name = value(row, 0);
                let text = value(row, 1);
                let body = mark(&text, Dialect::Mysql, self.schema);
                let option = value(row, 2);
                let check = match option.as_str() {
                    "" | "NONE" => String::new(),
                    option => format!(" WITH {option} CHECK OPTION"),
                };
                let security = value(row, 3);
                let qualified = format!("{OWN}.{}", quote_identifier(Dialect::Mysql, &name));
                View {
                    create: format!(
                        "CREATE SQL SECURITY {security} VIEW {qualified} AS {body}{check}"
                    ),
                    drop: format!("DROP VIEW {qualified}"),
                    compare: format!("{security}{check}\n{body}"),
                    mentions: mentions(&text, Dialect::Mysql),
                    definition: body,
                    materialized: false,
                    name,
                }
            })
            .collect())
    }

    fn table(
        &self,
        name: &str,
        shown: &str,
        columns: &Grid,
        keys: &Grid,
        references: &Grid,
    ) -> Table {
        let qualified = format!("{OWN}.{}", quote_identifier(Dialect::Mysql, name));
        let mut table = Table {
            name: name.to_string(),
            qualified: qualified.clone(),
            ..Table::default()
        };
        let mut lines = shown.lines().skip(1);
        let mut kept = Vec::new();
        let mut options = Vec::new();
        for line in lines.by_ref() {
            if let Some(rest) = line.strip_prefix(')') {
                options.push(without_counter(rest));
                break;
            }
            let item = line.trim().trim_end_matches(',');
            if item.starts_with('`') {
                let facts = columns
                    .iter()
                    .filter(|row| value(row, 0) == name)
                    .map(|row| Facts {
                        name: value(row, 1),
                        type_name: value(row, 2),
                        collation: row.get(3).cloned().flatten(),
                        charset: row.get(4).cloned().flatten(),
                        not_null: value(row, 5) == "NO",
                        generated: generation(&value(row, 6)),
                    })
                    .find(|facts| item.starts_with(&quote_identifier(Dialect::Mysql, &facts.name)));
                match facts {
                    Some(facts) => {
                        table.columns.push(column(&qualified, item, facts));
                        kept.push(item.to_string());
                    }
                    None => table.unsupported = true,
                }
                continue;
            }
            match self.part(name, &qualified, item, keys, references) {
                Some(part) => {
                    if let Some((referenced, _)) = &part.references {
                        table.points_at.push(referenced.clone());
                    }
                    if part.kind != PartKind::ForeignKey {
                        kept.push(item.to_string());
                    }
                    table.parts.push(part);
                }
                None => table.unsupported = true,
            }
        }
        options.extend(lines.map(str::to_string));
        table.create = format!(
            "CREATE TABLE {qualified} (\n  {}\n){}",
            kept.join(",\n  "),
            options.join("\n")
        );
        table
    }

    fn part(
        &self,
        table: &str,
        qualified: &str,
        item: &str,
        keys: &Grid,
        references: &Grid,
    ) -> Option<Part> {
        let columns_of = |index: &str| -> Vec<String> {
            keys.iter()
                .filter(|row| value(row, 0) == table && value(row, 1) == index)
                .map(|row| value(row, 2))
                .collect()
        };
        let head = format!("ALTER TABLE {qualified}");
        let mut definition = item.to_string();
        let index_head = ["KEY `", "UNIQUE KEY `", "FULLTEXT KEY `", "SPATIAL KEY `"]
            .iter()
            .find(|prefix| item.starts_with(**prefix));
        let (kind, name, drop, columns) = if item.starts_with("PRIMARY KEY") {
            let drop = "DROP PRIMARY KEY".to_string();
            (
                PartKind::PrimaryKey,
                "PRIMARY".to_string(),
                drop,
                columns_of("PRIMARY"),
            )
        } else if let Some(prefix) = index_head {
            let name = quoted_name(&item[prefix.len() - 1..])?;
            let drop = format!("DROP INDEX {}", quote_identifier(Dialect::Mysql, &name));
            let columns = columns_of(&name);
            (PartKind::Index, name, drop, columns)
        } else {
            let rest = item.strip_prefix("CONSTRAINT ")?;
            let name = quoted_name(rest)?;
            let quoted = quote_identifier(Dialect::Mysql, &name);
            let body = rest.strip_prefix(&quoted)?.trim_start();
            if body.starts_with("FOREIGN KEY") {
                let drop = format!("DROP FOREIGN KEY {quoted}");
                let columns = references
                    .iter()
                    .filter(|row| value(row, 0) == table && value(row, 1) == name)
                    .map(|row| value(row, 2))
                    .collect();
                (PartKind::ForeignKey, name, drop, columns)
            } else if body.starts_with("CHECK") {
                let drop = format!("DROP CONSTRAINT {quoted}");
                (PartKind::Check, name, drop, Vec::new())
            } else {
                return None;
            }
        };
        let mut referenced = None;
        if kind == PartKind::ForeignKey {
            let rows: Vec<_> = references
                .iter()
                .filter(|row| value(row, 0) == table && value(row, 1) == name)
                .collect();
            let first = rows.first()?;
            let (schema, target) = (value(first, 3), value(first, 4));
            let used = rows.iter().map(|row| value(row, 5)).collect();
            if schema == self.schema {
                let plain = quote_identifier(Dialect::Mysql, &target);
                let long = format!(
                    "REFERENCES {}.{plain}",
                    quote_identifier(Dialect::Mysql, &schema)
                );
                definition = definition.replace(&long, &format!("REFERENCES {plain}"));
                referenced = Some((target, used));
            } else {
                referenced = Some((format!("{schema}.{target}"), used));
            }
        }
        let added = definition.replace("REFERENCES `", &format!("REFERENCES {OWN}.`"));
        let added = match &referenced {
            Some((target, _)) if target.contains('.') => definition.clone(),
            _ => added,
        };
        Some(Part {
            kind,
            name,
            compare: definition.clone(),
            add: Ok(format!("{head} ADD {added}")),
            drop: Ok(format!("{head} {drop}")),
            columns,
            references: referenced,
            referable: kind != PartKind::ForeignKey && kind != PartKind::Check,
            definition,
        })
    }
}

fn column(qualified: &str, item: &str, facts: Facts) -> Column {
    let name = quote_identifier(Dialect::Mysql, &facts.name);
    let typed = format!("{name} {}", facts.type_name);
    let definition = match item.strip_prefix(&typed) {
        Some(rest) => {
            let mut rest = rest.to_string();
            let mut clause = String::new();
            if let (Some(charset), Some(collation)) = (&facts.charset, &facts.collation) {
                rest = rest
                    .replacen(&format!(" CHARACTER SET {charset}"), "", 1)
                    .replacen(&format!(" COLLATE {collation}"), "", 1);
                clause = format!(" CHARACTER SET {charset} COLLATE {collation}");
            }
            format!("{typed}{clause}{rest}")
        }
        None => item.to_string(),
    };
    let head = format!("ALTER TABLE {qualified}");
    let add = if definition.contains(" AUTO_INCREMENT") {
        Err(Reason::AutoIncrement)
    } else {
        Ok(format!("{head} ADD COLUMN {definition}"))
    };
    Column {
        key: facts.name.to_lowercase(),
        compare: definition.clone(),
        add,
        drop: Ok(format!("{head} DROP COLUMN {name}")),
        definition,
        shape: ColumnShape::Mysql(Shape {
            type_name: facts.type_name,
            collation: facts.collation,
            not_null: facts.not_null,
            generated: facts.generated,
        }),
        name: facts.name,
    }
}

fn generation(extra: &str) -> String {
    ["VIRTUAL GENERATED", "STORED GENERATED"]
        .iter()
        .find(|kind| extra.contains(**kind))
        .map(|kind| kind.to_string())
        .unwrap_or_default()
}

fn quoted_name(text: &str) -> Option<String> {
    let mut chars = text.strip_prefix('`')?.chars().peekable();
    let mut name = String::new();
    while let Some(c) = chars.next() {
        if c == '`' && chars.next_if_eq(&'`').is_none() {
            return Some(name);
        }
        name.push(c);
    }
    None
}

fn without_counter(options: &str) -> String {
    let Some(start) = options.find(" AUTO_INCREMENT=") else {
        return options.to_string();
    };
    let after = &options[start + " AUTO_INCREMENT=".len()..];
    let end = after
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after.len());
    format!("{}{}", &options[..start], &after[end..])
}
