use std::collections::{HashMap, HashSet};

use gpui::SharedString;
use raica_domain::{
    ConnectionId, ConnectionProfile, Layout, ObjectKind, SchemaObject, TableKind, TableRef,
    TableSummary,
};
use raica_ui::{IconName, TreeNode, theme::Tone};

use crate::{
    connections::{ConnectionHub, LinkState, SessionKey},
    i18n::Strings,
    workbench::environment_tone,
};

#[derive(Clone, Debug)]
pub enum NodeRef {
    Connection(ConnectionId),
    Databases(ConnectionId),
    Database {
        connection: ConnectionId,
        database: String,
    },
    Schemas {
        connection: ConnectionId,
        database: String,
    },
    Schema {
        connection: ConnectionId,
        database: String,
        schema: String,
    },
    Folder {
        connection: ConnectionId,
        database: String,
    },
    Table {
        connection: ConnectionId,
        database: String,
        summary: TableSummary,
    },
    Column {
        connection: ConnectionId,
        name: String,
    },
    Object {
        connection: ConnectionId,
        database: String,
        object: SchemaObject,
    },
    Note(ConnectionId, String),
}

impl NodeRef {
    pub fn connection(&self) -> ConnectionId {
        match self {
            NodeRef::Connection(id) | NodeRef::Databases(id) | NodeRef::Note(id, _) => *id,
            NodeRef::Database { connection, .. }
            | NodeRef::Schemas { connection, .. }
            | NodeRef::Schema { connection, .. }
            | NodeRef::Folder { connection, .. }
            | NodeRef::Table { connection, .. }
            | NodeRef::Column { connection, .. }
            | NodeRef::Object { connection, .. } => *connection,
        }
    }

    pub fn database(&self) -> String {
        match self {
            NodeRef::Database { database, .. }
            | NodeRef::Schemas { database, .. }
            | NodeRef::Schema { database, .. }
            | NodeRef::Folder { database, .. }
            | NodeRef::Table { database, .. }
            | NodeRef::Object { database, .. } => database.clone(),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct WantedColumns {
    pub node: SharedString,
    pub key: SessionKey,
    pub table: TableRef,
}

#[derive(Default)]
pub struct NavigatorModel {
    expanded: HashSet<SharedString>,
    defaulted: HashSet<ConnectionId>,
    nodes: HashMap<SharedString, NodeRef>,
    wanted_columns: Vec<WantedColumns>,
    failed_columns: HashMap<SharedString, String>,
}

fn join(parts: &[&str]) -> SharedString {
    parts.join("\u{1f}").into()
}

pub fn connection_id(id: ConnectionId) -> SharedString {
    join(&["c", &id.0.to_string()])
}

fn databases_id(id: ConnectionId) -> SharedString {
    join(&["D", &id.0.to_string()])
}

fn database_id(id: ConnectionId, database: &str) -> SharedString {
    join(&["d", &id.0.to_string(), database])
}

fn schemas_id(id: ConnectionId, database: &str) -> SharedString {
    join(&["S", &id.0.to_string(), database])
}

fn schema_id(id: ConnectionId, database: &str, schema: &str) -> SharedString {
    join(&["s", &id.0.to_string(), database, schema])
}

fn folder_id(id: ConnectionId, database: &str, schema: &str, kind: TableKind) -> SharedString {
    join(&[
        "f",
        &id.0.to_string(),
        database,
        schema,
        &format!("{kind:?}"),
    ])
}

fn table_id(id: ConnectionId, database: &str, table: &TableRef) -> SharedString {
    join(&["t", &id.0.to_string(), database, &table.schema, &table.name])
}

struct Scope<'a> {
    hub: &'a ConnectionHub,
    profile: &'a ConnectionProfile,
    needle: &'a str,
    strings: &'static dyn Strings,
    row_counts: bool,
}

impl NavigatorModel {
    pub fn node(&self, id: &SharedString) -> Option<&NodeRef> {
        self.nodes.get(id)
    }

    pub fn take_wanted_columns(&mut self) -> Vec<WantedColumns> {
        std::mem::take(&mut self.wanted_columns)
    }

    pub fn columns_failed(&mut self, node: SharedString, error: String) {
        self.failed_columns.insert(node, error);
    }

    pub fn retry_columns(&mut self) {
        self.failed_columns.clear();
    }

    pub fn set_expanded(&mut self, id: SharedString, expanded: bool) {
        if expanded {
            self.expanded.insert(id);
        } else {
            self.expanded.remove(&id);
        }
    }

    pub fn reveal(
        &mut self,
        hub: &ConnectionHub,
        id: ConnectionId,
        database: &str,
        table: &TableRef,
        kind: TableKind,
    ) -> SharedString {
        self.expanded.insert(connection_id(id));
        self.expanded.insert(databases_id(id));
        let database = self.tree_database(hub, id, database);
        self.expanded.insert(database_id(id, &database));
        self.expanded.insert(schemas_id(id, &database));
        self.expanded
            .insert(schema_id(id, &database, &table.schema));
        self.expanded
            .insert(folder_id(id, &database, &table.schema, kind));
        table_id(id, &database, table)
    }

    fn tree_database(&self, hub: &ConnectionHub, id: ConnectionId, database: &str) -> String {
        match hub.engine(id).capabilities().layout {
            Layout::DatabasesOfSchemas => hub.key(id, database).database,
            Layout::Databases | Layout::Files => database.to_string(),
        }
    }

    pub fn build(
        &mut self,
        hub: &ConnectionHub,
        filter: &str,
        strings: &'static dyn Strings,
        row_counts: bool,
    ) -> Vec<TreeNode> {
        self.nodes.clear();
        self.wanted_columns.clear();
        let needle = filter.trim().to_lowercase();
        hub.profiles()
            .iter()
            .filter_map(|profile| {
                self.connection(Scope {
                    hub,
                    profile,
                    needle: &needle,
                    strings,
                    row_counts,
                })
            })
            .collect()
    }

    fn open(&self, scope: &Scope, id: &SharedString) -> bool {
        !scope.needle.is_empty() || self.expanded.contains(id)
    }

    fn register(&mut self, id: &SharedString, node: NodeRef) {
        self.nodes.insert(id.clone(), node);
    }

    fn branch(
        &mut self,
        scope: &Scope,
        id: SharedString,
        label: impl Into<SharedString>,
        icon: IconName,
        node: NodeRef,
        children: Vec<TreeNode>,
    ) -> TreeNode {
        let open = self.open(scope, &id) && !children.is_empty();
        self.register(&id, node);
        TreeNode::new(id, label)
            .icon(icon)
            .expandable(open)
            .children(children)
    }

    fn connection(&mut self, scope: Scope) -> Option<TreeNode> {
        let id = scope.profile.id;
        let key = scope.hub.key(id, "");
        let state = scope.hub.state(&key);
        let catalog = scope.hub.catalog(&key);
        if state == LinkState::Open {
            self.expand_defaults(&scope, &key);
        }
        let mut children = Vec::new();
        if let LinkState::Failed(error) = &state {
            children.push(self.note(id, "failed", scope.strings.error(error)));
        }
        if let Some(catalog) = catalog {
            match scope.profile.engine.capabilities().layout {
                Layout::Files => {
                    for schema in &catalog.schemas {
                        children.extend(self.folders(&scope, &key, "", schema));
                    }
                }
                Layout::DatabasesOfSchemas | Layout::Databases => {
                    children.extend(self.databases(&scope, &key));
                }
            }
            if let Some(error) = &catalog.error {
                children.push(self.note(id, "catalog", scope.strings.error(error)));
            }
        }
        let matches_name = scope.profile.name.to_lowercase().contains(scope.needle);
        if !scope.needle.is_empty() && children.is_empty() && !matches_name {
            return None;
        }
        let node_id = connection_id(id);
        let open = self.open(&scope, &node_id) && !children.is_empty();
        self.register(&node_id, NodeRef::Connection(id));
        let mut node = TreeNode::new(node_id, scope.profile.name.clone())
            .icon(IconName::Database)
            .icon_tone(environment_tone(scope.profile.environment))
            .expandable(open)
            .children(children)
            .strong(state == LinkState::Open)
            .status((state == LinkState::Open).then_some(Tone::Success))
            .loading(
                state == LinkState::Connecting || catalog.is_some_and(|catalog| catalog.loading),
            );
        if scope.profile.engine.capabilities().on_a_server() {
            let reached_through = scope.profile.ssh.as_ref().map(|ssh| &ssh.host);
            node = node.detail(
                reached_through
                    .map_or_else(|| scope.profile.host.clone(), |host| format!("SSH {host}")),
            );
        }
        Some(node)
    }

    fn expand_defaults(&mut self, scope: &Scope, key: &SessionKey) {
        let id = scope.profile.id;
        let Some(catalog) = scope.hub.catalog(key) else {
            return;
        };
        if catalog.loading || self.defaulted.contains(&id) {
            return;
        }
        let populated = |schema: &&String| {
            catalog
                .tables
                .get(*schema)
                .is_some_and(|tables| !tables.is_empty())
        };
        let preferred = match scope.profile.engine.capabilities().layout {
            Layout::Databases => scope.profile.database.as_str(),
            Layout::DatabasesOfSchemas | Layout::Files => "public",
        };
        let Some(schema) = catalog
            .schemas
            .iter()
            .filter(|schema| populated(schema))
            .min_by_key(|schema| schema.as_str() != preferred)
        else {
            return;
        };
        let database = match scope.profile.engine.capabilities().layout {
            Layout::DatabasesOfSchemas => key.database.clone(),
            Layout::Databases => schema.clone(),
            Layout::Files => String::new(),
        };
        self.defaulted.insert(id);
        self.expanded.extend([
            connection_id(id),
            databases_id(id),
            database_id(id, &database),
            schemas_id(id, &database),
            schema_id(id, &database, schema),
            folder_id(id, &database, schema, TableKind::Table),
        ]);
    }

    fn databases(&mut self, scope: &Scope, main: &SessionKey) -> Option<TreeNode> {
        let id = scope.profile.id;
        let catalog = scope.hub.catalog(main)?;
        let separate = scope.profile.engine.capabilities().session_per_database();
        let mut names = if separate {
            catalog.databases.clone()
        } else {
            catalog.schemas.clone()
        };
        if separate && !names.contains(&main.database) {
            names.insert(0, main.database.clone());
        }
        let mut children = Vec::new();
        for name in names {
            if let Some(node) = self.database(scope, &name) {
                children.push(node);
            }
        }
        if children.is_empty() {
            return None;
        }
        Some(self.branch(
            scope,
            databases_id(id),
            scope.strings.databases_folder(),
            IconName::Folder,
            NodeRef::Databases(id),
            children,
        ))
    }

    fn database(&mut self, scope: &Scope, database: &str) -> Option<TreeNode> {
        let id = scope.profile.id;
        let node_id = database_id(id, database);
        let node = NodeRef::Database {
            connection: id,
            database: database.to_string(),
        };
        let filtering = !scope.needle.is_empty();
        if !scope.profile.engine.capabilities().session_per_database() {
            let key = scope.hub.key(id, "");
            let folders = self.folders(scope, &key, database, database);
            if filtering && folders.is_empty() {
                return None;
            }
            return Some(self.branch(
                scope,
                node_id,
                database.to_string(),
                IconName::Database,
                node,
                folders,
            ));
        }
        let key = scope.hub.key(id, database);
        let state = scope.hub.state(&key);
        let mut children = Vec::new();
        if let LinkState::Failed(error) = &state {
            children.push(self.note(id, database, scope.strings.error(error)));
        }
        let catalog = scope.hub.catalog(&key);
        if let Some(catalog) = catalog {
            let schemas: Vec<TreeNode> = catalog
                .schemas
                .iter()
                .filter_map(|schema| {
                    let folders = self.folders(scope, &key, database, schema);
                    if filtering && folders.is_empty() {
                        return None;
                    }
                    Some(self.branch(
                        scope,
                        schema_id(id, database, schema),
                        schema.clone(),
                        IconName::Folder,
                        NodeRef::Schema {
                            connection: id,
                            database: database.to_string(),
                            schema: schema.clone(),
                        },
                        folders,
                    ))
                })
                .collect();
            if !schemas.is_empty() {
                children.push(self.branch(
                    scope,
                    schemas_id(id, database),
                    scope.strings.schemas_folder(),
                    IconName::Folder,
                    NodeRef::Schemas {
                        connection: id,
                        database: database.to_string(),
                    },
                    schemas,
                ));
            }
        }
        if filtering && children.is_empty() {
            return None;
        }
        let tree = self
            .branch(
                scope,
                node_id,
                database.to_string(),
                IconName::Database,
                node,
                children,
            )
            .loading(
                state == LinkState::Connecting || catalog.is_some_and(|catalog| catalog.loading),
            );
        Some(tree)
    }

    fn folders(
        &mut self,
        scope: &Scope,
        key: &SessionKey,
        database: &str,
        schema: &str,
    ) -> Vec<TreeNode> {
        let id = scope.profile.id;
        let Some(tables) = scope
            .hub
            .catalog(key)
            .and_then(|catalog| catalog.tables.get(schema))
        else {
            return Vec::new();
        };
        let mut folders: Vec<TreeNode> = [
            (
                TableKind::Table,
                scope.strings.tables_folder(),
                IconName::Table,
            ),
            (
                TableKind::View,
                scope.strings.views_folder(),
                IconName::View,
            ),
            (
                TableKind::MaterializedView,
                scope.strings.materialized_folder(),
                IconName::View,
            ),
        ]
        .into_iter()
        .filter_map(|(kind, label, icon)| {
            let leaves: Vec<TreeNode> = tables
                .iter()
                .filter(|summary| {
                    summary.kind == kind && summary.table.name.to_lowercase().contains(scope.needle)
                })
                .map(|summary| self.table(scope, key, database, summary, icon))
                .collect();
            if leaves.is_empty() {
                return None;
            }
            Some(self.branch(
                scope,
                folder_id(id, database, schema, kind),
                label,
                IconName::Folder,
                NodeRef::Folder {
                    connection: id,
                    database: database.to_string(),
                },
                leaves,
            ))
        })
        .collect();
        folders.extend(self.object_folders(scope, key, database, schema));
        folders
    }

    fn object_folders(
        &mut self,
        scope: &Scope,
        key: &SessionKey,
        database: &str,
        schema: &str,
    ) -> Vec<TreeNode> {
        let id = scope.profile.id;
        let Some(objects) = scope
            .hub
            .catalog(key)
            .and_then(|catalog| catalog.objects.get(schema))
        else {
            return Vec::new();
        };
        let strings = scope.strings;
        [
            (
                "functions",
                &[ObjectKind::Function, ObjectKind::Procedure][..],
                strings.functions_folder(),
                IconName::Function,
            ),
            (
                "sequences",
                &[ObjectKind::Sequence][..],
                strings.sequences_folder(),
                IconName::Hash,
            ),
            (
                "triggers",
                &[ObjectKind::Trigger][..],
                strings.triggers_folder(),
                IconName::Zap,
            ),
            (
                "types",
                &[ObjectKind::Type][..],
                strings.types_folder(),
                IconName::Braces,
            ),
        ]
        .into_iter()
        .filter_map(|(slot, kinds, label, icon)| {
            let leaves: Vec<TreeNode> = objects
                .iter()
                .filter(|object| {
                    kinds.contains(&object.kind)
                        && object.name.to_lowercase().contains(scope.needle)
                })
                .map(|object| self.object(id, database, object, icon))
                .collect();
            if leaves.is_empty() {
                return None;
            }
            Some(self.branch(
                scope,
                join(&["o", &id.0.to_string(), database, schema, slot]),
                label,
                IconName::Folder,
                NodeRef::Folder {
                    connection: id,
                    database: database.to_string(),
                },
                leaves,
            ))
        })
        .collect()
    }

    fn object(
        &mut self,
        id: ConnectionId,
        database: &str,
        object: &SchemaObject,
        icon: IconName,
    ) -> TreeNode {
        let extra = object.detail.as_deref().unwrap_or_default();
        let node_id = join(&[
            "O",
            &id.0.to_string(),
            database,
            &object.schema,
            &format!("{:?}", object.kind),
            &object.name,
            extra,
        ]);
        self.register(
            &node_id,
            NodeRef::Object {
                connection: id,
                database: database.to_string(),
                object: object.clone(),
            },
        );
        let detail = match object.kind {
            ObjectKind::Function => object.detail.as_ref().map(|args| format!("({args})")),
            ObjectKind::Procedure => Some(match &object.detail {
                Some(args) => format!("procedure ({args})"),
                None => "procedure".to_string(),
            }),
            _ => object.detail.clone(),
        };
        let node = TreeNode::new(node_id, object.name.clone())
            .icon(icon)
            .opens();
        match detail {
            Some(detail) => node.detail(detail),
            None => node,
        }
    }

    fn table(
        &mut self,
        scope: &Scope,
        key: &SessionKey,
        database: &str,
        summary: &TableSummary,
        icon: IconName,
    ) -> TreeNode {
        let id = scope.profile.id;
        let node_id = table_id(id, database, &summary.table);
        self.register(
            &node_id,
            NodeRef::Table {
                connection: id,
                database: database.to_string(),
                summary: summary.clone(),
            },
        );
        let open = self.expanded.contains(&node_id);
        let mut node = TreeNode::new(node_id.clone(), summary.table.name.clone())
            .icon(icon)
            .opens()
            .expandable(open);
        if let Some(rows) = summary.estimated_rows.filter(|_| scope.row_counts) {
            node = node.detail(scope.strings.compact_number(rows));
        }
        if !open {
            return node;
        }
        let structure = scope
            .hub
            .catalog(key)
            .and_then(|catalog| catalog.structures.get(&summary.table));
        if let Some(structure) = structure {
            let columns = structure
                .columns
                .iter()
                .map(|column| {
                    let column_id = join(&[&node_id, &column.name]);
                    self.register(
                        &column_id,
                        NodeRef::Column {
                            connection: id,
                            name: column.name.clone(),
                        },
                    );
                    TreeNode::new(column_id, column.name.clone())
                        .icon(if column.primary_key {
                            IconName::Key
                        } else {
                            IconName::Columns
                        })
                        .detail(column.type_name.clone())
                })
                .collect::<Vec<_>>();
            return node.children(columns);
        }
        if let Some(error) = self.failed_columns.get(&node_id).cloned() {
            let slot = format!("columns {node_id}");
            return node.children(vec![self.note(id, &slot, error)]);
        }
        self.wanted_columns.push(WantedColumns {
            node: node_id,
            key: key.clone(),
            table: summary.table.clone(),
        });
        node.loading(true)
    }

    fn note(&mut self, id: ConnectionId, slot: &str, text: String) -> TreeNode {
        let node_id = join(&["n", &id.0.to_string(), slot]);
        let line = text.lines().next().unwrap_or_default().to_string();
        self.register(&node_id, NodeRef::Note(id, text));
        TreeNode::new(node_id, line)
            .icon(IconName::Error)
            .tone(Some(Tone::Danger))
            .note()
            .opens()
    }
}
