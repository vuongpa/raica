use std::collections::{BTreeMap, BTreeSet};

use mysql_async::{Conn, Error, prelude::Queryable};
use raica_domain::{
    Dialect, Impact, RowEffect, TableRef, Uncounted,
    sql::{returns_a_plan, without_set_statement, write_targets},
};

use crate::link::{Counted, Ran};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Event {
    Insert,
    Update,
    Delete,
}

impl Event {
    fn name(self) -> &'static str {
        match self {
            Event::Insert => "INSERT",
            Event::Update => "UPDATE",
            Event::Delete => "DELETE",
        }
    }
}

type Name = (String, String);

struct Cascade {
    child: Name,
    parent: Name,
    on_update: String,
    on_delete: String,
}

struct Trigger {
    name: String,
    table: Name,
    event: String,
}

struct Schema {
    current: String,
    cascades: Vec<Cascade>,
    triggers: Vec<Trigger>,
}

fn folded(name: &Name) -> Name {
    (name.0.to_lowercase(), name.1.to_lowercase())
}

impl Schema {
    async fn read(connection: &mut Conn) -> Result<Self, Error> {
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
        Ok(Self {
            current: current.flatten().unwrap_or_default(),
            cascades,
            triggers,
        })
    }

    fn name_of(&self, table: &TableRef) -> Name {
        let schema = if table.schema.is_empty() {
            &self.current
        } else {
            &table.schema
        };
        (schema.clone(), table.name.clone())
    }

    fn label(&self, name: &Name) -> String {
        if name.0.eq_ignore_ascii_case(&self.current) {
            name.1.clone()
        } else {
            format!("{}.{}", name.0, name.1)
        }
    }

    fn reached(&self, written: Vec<(Name, Event)>) -> BTreeSet<Uncounted> {
        let mut found = BTreeSet::new();
        for (table, event) in &written {
            for trigger in &self.triggers {
                if folded(&trigger.table) == folded(table) && trigger.event == event.name() {
                    found.insert(Uncounted::Trigger {
                        name: trigger.name.clone(),
                        table: self.label(&trigger.table),
                    });
                }
            }
        }
        let mut pending = written;
        let mut visited = BTreeSet::new();
        while let Some((table, event)) = pending.pop() {
            if event == Event::Insert || !visited.insert((folded(&table), event)) {
                continue;
            }
            for cascade in &self.cascades {
                if folded(&cascade.parent) != folded(&table) {
                    continue;
                }
                let rule = match event {
                    Event::Delete => &cascade.on_delete,
                    _ => &cascade.on_update,
                };
                let next = match rule.as_str() {
                    "CASCADE" => event,
                    "SET NULL" => Event::Update,
                    _ => continue,
                };
                found.insert(Uncounted::ForeignKey {
                    table: self.label(&cascade.child),
                    parent: self.label(&cascade.parent),
                    rule: format!("ON {} {rule}", event.name()),
                });
                pending.push((cascade.child.clone(), next));
            }
        }
        found
    }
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
    let schema = Schema::read(connection).await?;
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
            .chain(planned.then_some(Uncounted::PlanRun))
            .collect(),
    })
}
