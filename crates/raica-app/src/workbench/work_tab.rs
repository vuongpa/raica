use gpui::{App, Context, Entity, Window};
use raica_domain::{ConnectionId, Engine, SavedTab, ScriptId, TableKind, TableRef, Totals};
use raica_ui::{IconName, Tab};

use crate::{
    analyze::AnalyzeTab,
    connections::{ConnectionHub, SessionKey},
    i18n::tr,
    sessions::SessionsTab,
    sql::SqlTab,
    table::TableTab,
    workbench::environment_tone,
};

pub type ShownTable = (ConnectionId, String, TableRef, TableKind);

fn table_label(shown: &ShownTable, open: &[ShownTable], connection: &str) -> String {
    let (id, database, table, _) = shown;
    let twins: Vec<&ShownTable> = open
        .iter()
        .filter(|(other, at, twin, _)| {
            twin.name == table.name && (other, at, twin) != (id, database, table)
        })
        .collect();
    let mut label = table.name.clone();
    if twins.iter().any(|(other, ..)| other == id) {
        label = format!("{}.{label}", table.schema);
    }
    if twins.iter().any(|(other, ..)| other != id) {
        label = format!("{label} · {connection}");
    }
    if twins
        .iter()
        .any(|(other, at, twin, _)| other == id && at != database && twin.schema == table.schema)
    {
        label = format!("{label} · {database}");
    }
    label
}

pub enum WorkTab {
    Sql(Entity<SqlTab>),
    Table(Entity<TableTab>),
    Analyze(Entity<AnalyzeTab>),
    Sessions(Entity<SessionsTab>),
}

impl WorkTab {
    pub fn connection(&self, cx: &App) -> ConnectionId {
        match self {
            WorkTab::Sql(tab) => tab.read(cx).connection,
            WorkTab::Table(tab) => tab.read(cx).connection,
            WorkTab::Analyze(tab) => tab.read(cx).connection(cx),
            WorkTab::Sessions(tab) => tab.read(cx).connection,
        }
    }

    pub fn database(&self, cx: &App) -> String {
        match self {
            WorkTab::Sql(tab) => tab.read(cx).database.clone(),
            WorkTab::Table(tab) => tab.read(cx).database.clone(),
            WorkTab::Analyze(_) => String::new(),
            WorkTab::Sessions(tab) => tab.read(cx).database.clone(),
        }
    }

    pub fn place(&self, engine: Engine, cx: &App) -> String {
        match self {
            WorkTab::Table(tab) if engine.capabilities().database_is_schema() => {
                tab.read(cx).table.schema.clone()
            }
            _ => self.database(cx),
        }
    }

    pub fn key(&self, cx: &App) -> SessionKey {
        match self {
            WorkTab::Sql(tab) => tab.read(cx).key(cx),
            WorkTab::Table(tab) => tab.read(cx).key(cx),
            WorkTab::Analyze(_) | WorkTab::Sessions(_) => SessionKey {
                connection: self.connection(cx),
                database: self.database(cx),
            },
        }
    }

    pub fn shows(&self, key: &SessionKey, table: &TableRef, cx: &App) -> bool {
        match self {
            WorkTab::Sql(_) | WorkTab::Analyze(_) | WorkTab::Sessions(_) => false,
            WorkTab::Table(tab) => tab.read(cx).key(cx) == *key && tab.read(cx).table == *table,
        }
    }

    pub fn script(&self, cx: &App) -> Option<ScriptId> {
        match self {
            WorkTab::Sql(tab) => Some(tab.read(cx).script),
            WorkTab::Table(_) | WorkTab::Analyze(_) | WorkTab::Sessions(_) => None,
        }
    }

    pub fn table(&self, cx: &App) -> Option<ShownTable> {
        match self {
            WorkTab::Sql(_) | WorkTab::Analyze(_) | WorkTab::Sessions(_) => None,
            WorkTab::Table(tab) => {
                let tab = tab.read(cx);
                Some((
                    tab.connection,
                    tab.database.clone(),
                    tab.table.clone(),
                    tab.kind,
                ))
            }
        }
    }

    pub fn pending(&self, cx: &App) -> usize {
        match self {
            WorkTab::Sql(_) | WorkTab::Analyze(_) | WorkTab::Sessions(_) => 0,
            WorkTab::Table(tab) => tab.read(cx).pending(cx),
        }
    }

    pub fn totals<'a>(&self, cx: &'a App) -> Option<&'a Totals> {
        match self {
            WorkTab::Sql(tab) => tab.read(cx).totals(cx),
            WorkTab::Table(tab) => tab.read(cx).totals(cx),
            WorkTab::Analyze(_) | WorkTab::Sessions(_) => None,
        }
    }

    pub fn commit_edit<T>(&self, cx: &mut Context<T>) {
        match self {
            WorkTab::Sql(tab) => tab.update(cx, |tab, cx| tab.save_script(cx)),
            WorkTab::Table(tab) => tab.update(cx, |tab, cx| tab.commit_edit(cx)),
            WorkTab::Analyze(_) | WorkTab::Sessions(_) => {}
        }
    }

    pub fn activate<T>(&self, window: &mut Window, cx: &mut Context<T>) {
        match self {
            WorkTab::Sql(tab) => tab.update(cx, |tab, cx| tab.activate(window, cx)),
            WorkTab::Table(tab) => tab.update(cx, |tab, cx| tab.activate(window, cx)),
            WorkTab::Analyze(tab) => tab.update(cx, |tab, cx| tab.activate(window, cx)),
            WorkTab::Sessions(tab) => tab.update(cx, |tab, cx| tab.activate(window, cx)),
        }
    }

    pub fn cancel<T>(&self, cx: &mut Context<T>) {
        match self {
            WorkTab::Sql(tab) => tab.update(cx, |tab, cx| {
                if tab.is_busy() {
                    tab.cancel(cx)
                }
            }),
            WorkTab::Table(tab) => tab.update(cx, |tab, cx| {
                if tab.is_busy() {
                    tab.cancel(cx)
                }
            }),
            WorkTab::Analyze(tab) => tab.update(cx, |tab, cx| {
                if tab.is_busy(cx) {
                    tab.cancel(cx)
                }
            }),
            WorkTab::Sessions(tab) => tab.update(cx, |tab, cx| {
                if tab.is_busy() {
                    tab.cancel(cx)
                }
            }),
        }
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        match self {
            WorkTab::Sql(tab) => tab.read(cx).is_busy(),
            WorkTab::Table(tab) => tab.read(cx).is_busy(),
            WorkTab::Analyze(tab) => tab.read(cx).is_busy(cx),
            WorkTab::Sessions(tab) => tab.read(cx).is_busy(),
        }
    }

    pub fn snapshot(&self, cx: &App) -> Option<SavedTab> {
        Some(match self {
            WorkTab::Sql(tab) => {
                let tab = tab.read(cx);
                SavedTab::Script {
                    connection: tab.connection,
                    database: tab.database.clone(),
                    script: tab.script,
                }
            }
            WorkTab::Table(tab) => {
                let tab = tab.read(cx);
                SavedTab::Table {
                    connection: tab.connection,
                    database: tab.database.clone(),
                    table: tab.table.clone(),
                    kind: tab.kind,
                    filter: tab.filter_text(cx),
                }
            }
            WorkTab::Analyze(_) | WorkTab::Sessions(_) => return None,
        })
    }

    pub fn header(&self, hub: &ConnectionHub, open: &[ShownTable], cx: &App) -> Tab {
        let connection = self.connection(cx);
        let profile = hub.profile(connection);
        let name = profile
            .map(|profile| profile.name.clone())
            .unwrap_or_default();
        let tone = profile.and_then(|profile| environment_tone(profile.environment));
        let tab = match self {
            WorkTab::Analyze(tab) => {
                let tab = tab.read(cx);
                Tab::new(tab.title(cx)).icon(tab.kind.icon())
            }
            WorkTab::Sessions(_) => {
                Tab::new(format!("<{name}> {}", tr(cx).sessions_and_locks())).icon(IconName::Lock)
            }
            WorkTab::Sql(tab) => {
                let tab = tab.read(cx);
                let header = Tab::new(format!("<{name}> {}", tab.name))
                    .icon(IconName::Terminal)
                    .dirty(tab.differs_from_file(cx));
                match tab.file_path() {
                    Some(path) => header.tooltip(path.display().to_string()),
                    None => header,
                }
            }
            WorkTab::Table(tab) => {
                let label = self
                    .table(cx)
                    .map(|shown| table_label(&shown, open, &name))
                    .unwrap_or_default();
                let tab = tab.read(cx);
                let icon = if tab.kind == TableKind::Table {
                    IconName::Table
                } else {
                    IconName::View
                };
                Tab::new(label)
                    .icon(icon)
                    .tooltip(format!("{name} · {}.{}", tab.table.schema, tab.table.name))
                    .dirty(tab.pending(cx) > 0)
            }
        };
        tab.tone(tone)
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::{ConnectionId, TableKind, TableRef};

    use super::{ShownTable, table_label};

    fn open(connection: ConnectionId, database: &str, schema: &str) -> ShownTable {
        let table = TableRef {
            schema: schema.into(),
            name: "orders".into(),
        };
        (connection, database.into(), table, TableKind::Table)
    }

    #[test]
    fn tabs_of_the_same_table_name_say_what_sets_them_apart() {
        let (here, there) = (ConnectionId::new(), ConnectionId::new());
        let first = open(here, "shop", "public");
        let label = |others: &[ShownTable]| table_label(&first, others, "local");
        assert_eq!(label(std::slice::from_ref(&first)), "orders");
        assert_eq!(label(&[open(there, "shop", "public")]), "orders · local");
        assert_eq!(label(&[open(here, "shop", "old")]), "public.orders");
        assert_eq!(
            label(&[open(here, "copy", "public")]),
            "public.orders · shop"
        );
    }
}
