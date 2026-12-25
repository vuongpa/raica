use std::collections::BTreeMap;

use raica_domain::{
    Dialect, Impact, RowEffect, Uncounted,
    sql::{Kind, tokens, write_targets},
};
use tokio_postgres::{Client, Error};

use crate::{
    link::{Counted, Ran},
    reach::{Cascade, Event, Name, Schema, Trigger},
};

const CURRENT_SCHEMA: &str = "SELECT current_schema()::text";

const CASCADES: &str = "
SELECT cn.nspname::text, c.relname::text, pn.nspname::text, p.relname::text,
  con.confupdtype::text, con.confdeltype::text
FROM pg_catalog.pg_constraint con
JOIN pg_catalog.pg_class c ON c.oid = con.conrelid
JOIN pg_catalog.pg_namespace cn ON cn.oid = c.relnamespace
JOIN pg_catalog.pg_class p ON p.oid = con.confrelid
JOIN pg_catalog.pg_namespace pn ON pn.oid = p.relnamespace
WHERE con.contype = 'f'";

const TRIGGERS: &str = "
SELECT t.tgname::text, n.nspname::text, c.relname::text, t.tgtype::int8
FROM pg_catalog.pg_trigger t
JOIN pg_catalog.pg_class c ON c.oid = t.tgrelid
JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
WHERE NOT t.tgisinternal
ORDER BY t.tgname";

const TRIGGER_EVENTS: [(i64, &str); 3] = [(4, "INSERT"), (8, "DELETE"), (16, "UPDATE")];

fn rule(code: &str) -> String {
    match code {
        "c" => "CASCADE",
        "n" => "SET NULL",
        "d" => "SET DEFAULT",
        _ => "",
    }
    .into()
}

async fn read(client: &Client) -> Result<Schema, Error> {
    let current: Option<String> = client.query_one(CURRENT_SCHEMA, &[]).await?.try_get(0)?;
    let mut cascades = Vec::new();
    for row in client.query(CASCADES, &[]).await? {
        cascades.push(Cascade {
            child: (row.try_get(0)?, row.try_get(1)?),
            parent: (row.try_get(2)?, row.try_get(3)?),
            on_update: rule(row.try_get(4)?),
            on_delete: rule(row.try_get(5)?),
        });
    }
    let mut triggers = Vec::new();
    for row in client.query(TRIGGERS, &[]).await? {
        let name: String = row.try_get(0)?;
        let table: Name = (row.try_get(1)?, row.try_get(2)?);
        let kind: i64 = row.try_get(3)?;
        for (bit, event) in TRIGGER_EVENTS {
            if kind & bit != 0 {
                triggers.push(Trigger {
                    name: name.clone(),
                    table: table.clone(),
                    event: event.into(),
                });
            }
        }
    }
    Ok(Schema {
        current: current.unwrap_or_default(),
        cascades,
        triggers,
    })
}

struct Written {
    effect: RowEffect,
    events: Vec<Event>,
    counted: bool,
}

fn written(statement: &str) -> Written {
    let words: Vec<String> = tokens(statement, Dialect::Postgres)
        .into_iter()
        .filter(|token| token.kind == Kind::Word)
        .map(|token| statement[token.range].to_ascii_uppercase())
        .collect();
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    let updates_on_conflict = words.windows(2).any(|pair| pair == ["DO", "UPDATE"]);
    let verbs = words
        .iter()
        .filter(|word| matches!(word.as_str(), "INSERT" | "UPSERT" | "UPDATE" | "DELETE"))
        .count()
        - usize::from(updates_on_conflict);
    let head = words.first().map(String::as_str).unwrap_or_default();
    let (effect, events) = match head {
        "INSERT" if updates_on_conflict => (RowEffect::Touched, vec![Event::Insert, Event::Update]),
        "INSERT" => (RowEffect::Inserted, vec![Event::Insert]),
        "UPSERT" => (RowEffect::Touched, vec![Event::Insert, Event::Update]),
        "UPDATE" => (RowEffect::Updated, vec![Event::Update]),
        "DELETE" => (RowEffect::Deleted, vec![Event::Delete]),
        _ => {
            let events = [
                ("INSERT", Event::Insert),
                ("UPSERT", Event::Update),
                ("UPDATE", Event::Update),
                ("DELETE", Event::Delete),
            ]
            .into_iter()
            .filter_map(|(word, event)| has(word).then_some(event))
            .collect();
            (RowEffect::Touched, events)
        }
    };
    Written {
        counted: verbs == 1
            && !has("RETURNING")
            && matches!(head, "INSERT" | "UPSERT" | "UPDATE" | "DELETE"),
        effect,
        events,
    }
}

pub(super) async fn count(client: &Client, ran: &[Ran]) -> Result<Counted, Error> {
    let schema = read(client).await?;
    let mut rows: BTreeMap<(String, RowEffect), u64> = BTreeMap::new();
    let mut reaching = Vec::new();
    let mut uncounted_answer = false;
    for ran in ran {
        let written = written(&ran.statement);
        let targets: Vec<Name> = write_targets(&ran.statement, Dialect::Postgres)
            .iter()
            .map(|table| schema.name_of(table))
            .collect();
        for target in &targets {
            reaching.extend(written.events.iter().map(|event| (target.clone(), *event)));
        }
        if written.counted {
            let label = targets
                .iter()
                .map(|target| schema.label(target))
                .collect::<Vec<_>>()
                .join(", ");
            *rows.entry((label, written.effect)).or_default() += ran.affected;
        } else if !written.events.is_empty() {
            uncounted_answer = true;
        }
    }
    Ok(Counted {
        impacts: rows
            .into_iter()
            .map(|((table, effect), rows)| Impact {
                table,
                effect,
                rows,
            })
            .collect(),
        uncounted: schema
            .reached(reaching)
            .into_iter()
            .chain(uncounted_answer.then_some(Uncounted::NotARowCount))
            .collect(),
    })
}
