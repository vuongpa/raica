use std::collections::BTreeMap;

use mysql_async::{Conn, Error, prelude::Queryable};
use raica_domain::{
    Dialect, Impact, RowEffect, Uncounted,
    sql::{returns_a_plan, without_set_statement, write_targets},
};

use crate::{
    link::{Counted, Ran},
    reach::{Cascade, Event, Name, Schema, Trigger},
};

async fn read(connection: &mut Conn) -> Result<Schema, Error> {
    let current: Option<Option<String>> = connection.query_first("SELECT DATABASE()").await?;
    let cascades = connection
        .query_map(
            "SELECT CONSTRAINT_SCHEMA, TABLE_NAME, UNIQUE_CONSTRAINT_SCHEMA, \
             REFERENCED_TABLE_NAME, UPDATE_RULE, DELETE_RULE \
             FROM information_schema.REFERENTIAL_CONSTRAINTS \
             WHERE UPDATE_RULE IN ('CASCADE', 'SET NULL') \
             OR DELETE_RULE IN ('CASCADE', 'SET NULL')",
            |(schema, table, parent_schema, parent, on_update, on_delete): (
                String,
                String,
                String,
                String,
                String,
                String,
            )| Cascade {
                child: (schema, table),
                parent: (parent_schema, parent),
                on_update,
                on_delete,
            },
        )
        .await?;
    let triggers = connection
        .query_map(
            "SELECT TRIGGER_NAME, EVENT_OBJECT_SCHEMA, EVENT_OBJECT_TABLE, \
             EVENT_MANIPULATION FROM information_schema.TRIGGERS ORDER BY TRIGGER_NAME",
            |(name, schema, table, event): (String, String, String, String)| Trigger {
                name,
                table: (schema, table),
                event,
            },
        )
        .await?;
    Ok(Schema {
        current: current.flatten().unwrap_or_default(),
        cascades,
        triggers,
    })
}

fn words(statement: &str) -> Vec<String> {
    statement
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

fn effect(words: &[String]) -> (RowEffect, Vec<Event>) {
    let has = |wanted: &str| words.iter().any(|word| word == wanted);
    match words.first().map(String::as_str).unwrap_or_default() {
        "INSERT"
            if words
                .windows(3)
                .any(|phrase| phrase == ["ON", "DUPLICATE", "KEY"]) =>
        {
            (RowEffect::Touched, vec![Event::Insert, Event::Update])
        }
        "INSERT" => (RowEffect::Inserted, vec![Event::Insert]),
        "UPDATE" => (RowEffect::Updated, vec![Event::Update]),
        "DELETE" => (RowEffect::Deleted, vec![Event::Delete]),
        "REPLACE" | "LOAD" => (RowEffect::Touched, vec![Event::Insert, Event::Delete]),
        _ => {
            let events = [("UPDATE", Event::Update), ("DELETE", Event::Delete)]
                .into_iter()
                .filter_map(|(word, event)| has(word).then_some(event))
                .collect();
            (RowEffect::Touched, events)
        }
    }
}

pub(super) async fn count(connection: &mut Conn, ran: &[Ran]) -> Result<Counted, Error> {
    let schema = read(connection).await?;
    let mut rows: BTreeMap<(String, RowEffect), u64> = BTreeMap::new();
    let mut written = Vec::new();
    let mut planned = false;
    for ran in ran {
        let (effect, events) = effect(&words(without_set_statement(
            &ran.statement,
            Dialect::Mysql,
        )));
        let targets: Vec<Name> = write_targets(&ran.statement, Dialect::Mysql)
            .iter()
            .map(|table| schema.name_of(table))
            .collect();
        for target in &targets {
            written.extend(events.iter().map(|event| (target.clone(), *event)));
        }
        let label = targets
            .iter()
            .map(|target| schema.label(target))
            .collect::<Vec<_>>()
            .join(", ");
        if returns_a_plan(&ran.statement, Dialect::Mysql) {
            planned = true;
        } else if !label.is_empty() || ran.affected > 0 {
            *rows.entry((label, effect)).or_default() += ran.affected;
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
            .reached(written)
            .into_iter()
            .chain(planned.then_some(Uncounted::NotARowCount))
            .collect(),
    })
}
