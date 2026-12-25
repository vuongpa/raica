use std::collections::BTreeSet;

use raica_domain::{TableRef, Uncounted};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Event {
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

pub(crate) type Name = (String, String);

pub(crate) struct Cascade {
    pub child: Name,
    pub parent: Name,
    pub on_update: String,
    pub on_delete: String,
}

pub(crate) struct Trigger {
    pub name: String,
    pub table: Name,
    pub event: String,
}

pub(crate) struct Schema {
    pub current: String,
    pub cascades: Vec<Cascade>,
    pub triggers: Vec<Trigger>,
}

fn folded(name: &Name) -> Name {
    (name.0.to_lowercase(), name.1.to_lowercase())
}

impl Schema {
    pub fn name_of(&self, table: &TableRef) -> Name {
        let schema = if table.schema.is_empty() {
            &self.current
        } else {
            &table.schema
        };
        (schema.clone(), table.name.clone())
    }

    pub fn label(&self, name: &Name) -> String {
        if name.0.eq_ignore_ascii_case(&self.current) {
            name.1.clone()
        } else {
            format!("{}.{}", name.0, name.1)
        }
    }

    pub fn reached(&self, written: Vec<(Name, Event)>) -> BTreeSet<Uncounted> {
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
                    "SET NULL" | "SET DEFAULT" => Event::Update,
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
