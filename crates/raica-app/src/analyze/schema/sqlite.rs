use raica_domain::{
    Dialect, Result, Session,
    sql::{Kind, quote_identifier, tokens},
};

use super::{Column, Part, PartKind, Reason, Schema, Shape, Table, View, mentions, unquote};
use crate::analyze::read::{grid, value};

struct Parsed {
    items: Vec<String>,
    options: String,
}

pub(super) async fn read(session: &dyn Session) -> Result<Schema> {
    let shadows = grid(
        session,
        "SELECT name FROM pragma_table_list WHERE type = 'shadow'",
    )
    .await?;
    let objects = grid(
        session,
        "SELECT type, name, tbl_name, sql FROM sqlite_schema \
         WHERE type IN ('table', 'index', 'view') AND sql IS NOT NULL \
         AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
    )
    .await?;
    let references = grid(
        session,
        "SELECT m.name, f.\"table\", f.\"to\" FROM sqlite_schema m, \
         pragma_foreign_key_list(m.name) f WHERE m.type = 'table' ORDER BY m.name",
    )
    .await?;
    let mut schema = Schema::default();
    for row in &objects {
        let (kind, name, sql) = (value(row, 0), value(row, 1), value(row, 3));
        match kind.as_str() {
            "view" => schema.views.push(View {
                drop: format!("DROP VIEW {}", quote_identifier(Dialect::Sqlite, &name)),
                compare: normalized(&sql),
                mentions: mentions(&sql, Dialect::Sqlite),
                definition: sql.clone(),
                create: sql,
                materialized: false,
                name,
            }),
            "table" if !shadows.iter().any(|shadow| value(shadow, 0) == name) => {
                let referenced: Vec<String> = references
                    .iter()
                    .filter(|reference| value(reference, 1).eq_ignore_ascii_case(&name))
                    .map(|reference| value(reference, 2).to_lowercase())
                    .collect();
                let mut table = table(name, sql, &referenced);
                table.points_at = references
                    .iter()
                    .filter(|reference| value(reference, 0) == table.name)
                    .map(|reference| value(reference, 1))
                    .collect();
                schema.tables.push(table);
            }
            _ => {}
        }
    }
    for row in &objects {
        if value(row, 0) != "index" {
            continue;
        }
        let (name, owner, sql) = (value(row, 1), value(row, 2), value(row, 3));
        let Some(table) = schema.tables.iter_mut().find(|table| table.name == owner) else {
            continue;
        };
        table.parts.push(Part {
            kind: PartKind::Index,
            compare: normalized(&sql),
            add: Ok(sql.clone()),
            drop: Ok(format!(
                "DROP INDEX {}",
                quote_identifier(Dialect::Sqlite, &name)
            )),
            columns: Vec::new(),
            references: None,
            referable: false,
            definition: sql,
            name,
        });
    }
    Ok(schema)
}

fn table(name: String, sql: String, referenced: &[String]) -> Table {
    let qualified = quote_identifier(Dialect::Sqlite, &name);
    let parsed =
        parse(&sql).filter(|_| !words(&sql).starts_with(&["CREATE".into(), "VIRTUAL".into()]));
    let mut table = Table {
        qualified: qualified.clone(),
        unsupported: parsed.is_none(),
        create: sql,
        name,
        ..Table::default()
    };
    let Some(parsed) = parsed else {
        return table;
    };
    table.options = normalized(&parsed.options);
    let (constraints, columns): (Vec<String>, Vec<String>) =
        parsed.items.into_iter().partition(|item| {
            words(item).first().is_some_and(|word| {
                ["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN"].contains(&word.as_str())
            })
        });
    for item in &columns {
        let Some(first) = tokens(item, Dialect::Sqlite).into_iter().next() else {
            continue;
        };
        let column_name = unquote(&item[first.range.clone()]);
        let key = column_name.to_lowercase();
        let rest = item[first.range.end..].trim();
        let quoted = quote_identifier(Dialect::Sqlite, &column_name);
        let found = words(item);
        let bound = ["PRIMARY", "UNIQUE", "REFERENCES"]
            .iter()
            .any(|word| found.iter().any(|found| found == word))
            || constraints
                .iter()
                .any(|constraint| mentions(constraint, Dialect::Sqlite).contains(&key))
            || referenced.contains(&key);
        table.columns.push(Column {
            compare: normalized(rest),
            definition: item.clone(),
            add: if addable(item) {
                Ok(format!("ALTER TABLE {qualified} ADD COLUMN {item}"))
            } else {
                Err(Reason::CannotAdd)
            },
            drop: if bound {
                Err(Reason::ColumnInUse)
            } else {
                Ok(format!("ALTER TABLE {qualified} DROP COLUMN {quoted}"))
            },
            shape: Shape::Sqlite,
            name: column_name,
            key,
        });
    }
    for item in constraints {
        let found = words(&item);
        let head = match found.first().map(String::as_str) {
            Some("CONSTRAINT") => found.get(2),
            _ => found.first(),
        };
        let kind = match head.map(String::as_str) {
            Some("PRIMARY") => PartKind::PrimaryKey,
            Some("UNIQUE") => PartKind::Unique,
            Some("FOREIGN") => PartKind::ForeignKey,
            _ => PartKind::Check,
        };
        let compare = normalized(&item);
        table.parts.push(Part {
            kind,
            name: compare.clone(),
            compare,
            add: Err(Reason::Rebuild),
            drop: Err(Reason::Rebuild),
            columns: Vec::new(),
            references: None,
            referable: false,
            definition: item,
        });
    }
    table
}

fn parse(sql: &str) -> Option<Parsed> {
    let mut depth = 0;
    let mut start = 0;
    let mut items = Vec::new();
    for token in tokens(sql, Dialect::Sqlite) {
        match token.kind {
            Kind::Symbol('(') => {
                depth += 1;
                if depth == 1 {
                    start = token.range.end;
                }
            }
            Kind::Symbol(',') if depth == 1 => {
                items.push(sql[start..token.range.start].trim().to_string());
                start = token.range.end;
            }
            Kind::Symbol(')') => {
                depth -= 1;
                if depth == 0 {
                    items.push(sql[start..token.range.start].trim().to_string());
                    return Some(Parsed {
                        items,
                        options: sql[token.range.end..].trim().to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    None
}

fn words(text: &str) -> Vec<String> {
    tokens(text, Dialect::Sqlite)
        .into_iter()
        .filter(|token| token.kind == Kind::Word)
        .map(|token| text[token.range].to_ascii_uppercase())
        .collect()
}

fn normalized(text: &str) -> String {
    tokens(text, Dialect::Sqlite)
        .into_iter()
        .map(|token| {
            let word = &text[token.range];
            match token.kind {
                Kind::Quoted if word.starts_with('\'') => word.to_string(),
                Kind::Quoted => unquote(word).to_uppercase(),
                _ => word.to_uppercase(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn addable(item: &str) -> bool {
    let terms: Vec<String> = tokens(item, Dialect::Sqlite)
        .into_iter()
        .map(|token| item[token.range].to_ascii_uppercase())
        .collect();
    let has = |wanted: &str| terms.iter().any(|term| term == wanted);
    let default = terms
        .iter()
        .position(|term| term == "DEFAULT")
        .and_then(|index| terms.get(index + 1))
        .map(String::as_str);
    let valued = default.is_some_and(|value| value != "NULL");
    let required = terms
        .windows(2)
        .any(|pair| pair[0] == "NOT" && pair[1] == "NULL");
    let computed = default.is_some_and(|value| value == "(" || value.starts_with("CURRENT_"));
    !(has("PRIMARY")
        || has("UNIQUE")
        || has("STORED")
        || computed
        || (required && !valued && !has("AS"))
        || (has("REFERENCES") && valued))
}
