use std::collections::HashSet;

use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Focusable as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, WeakEntity,
    Window, div,
};
use raica_domain::{
    ConnectionId, Feature, QueryLanguage, SchemaObject, TableKind, TableRef,
    sql::{TableChange, TemplateKind, table_change_template},
};
use raica_ui::{
    IconName, InputEvent, InputState, Menu, MenuItem, Panel, TextField, TreeEvent, TreeView,
    theme::{self, Surface, Theme, size},
};

use crate::{
    connections::{ConnectionHub, HubEvent, LinkState},
    export::Format,
    i18n::{self, tr},
    navigator::model::{NavigatorModel, NodeRef, WantedColumns, connection_id},
    table::TableView,
};

pub enum NavigatorEvent {
    OpenTable {
        connection: ConnectionId,
        database: String,
        table: TableRef,
        kind: TableKind,
        view: Option<TableView>,
    },
    Export {
        connection: ConnectionId,
        database: String,
        table: TableRef,
        kind: TableKind,
        format: Format,
    },
    Import {
        connection: ConnectionId,
        database: String,
        table: TableRef,
    },
    Generate {
        connection: ConnectionId,
        database: String,
        table: TableRef,
        template: Option<TemplateKind>,
    },
    Definition {
        connection: ConnectionId,
        database: String,
        object: SchemaObject,
    },
    Selected(ConnectionId),
    Sessions(ConnectionId, String),
    Compose {
        connection: ConnectionId,
        database: String,
        content: String,
    },
    NewScript(ConnectionId, String),
    RecentScript(ConnectionId, String),
    ScriptPicker(ConnectionId, String),
    Edit(ConnectionId),
    Duplicate(ConnectionId),
    Delete(ConnectionId),
    Disconnect(ConnectionId),
}

#[derive(Clone, Copy)]
enum Command {
    Activate,
    Connect,
    Disconnect,
    Refresh,
    Edit,
    Duplicate,
    Delete,
    NewScript,
    RecentScript,
    ScriptPicker,
    ViewObject,
    ViewData,
    ViewDefinition,
    Export(Format),
    Import,
    Generate(Option<TemplateKind>),
    CopyName,
    CopyFullName,
    Sessions,
    Change(TableChange),
}

pub struct NavigatorPanel {
    hub: Entity<ConnectionHub>,
    model: NavigatorModel,
    tree: Entity<TreeView>,
    filter: Entity<InputState>,
    wanted: Option<SharedString>,
    fetching: HashSet<WantedColumns>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<NavigatorEvent> for NavigatorPanel {}

impl NavigatorPanel {
    pub fn new(hub: Entity<ConnectionHub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(TreeView::new);
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx).filter_objects()));
        let panel = cx.entity().downgrade();
        tree.update(cx, |tree, _| {
            tree.set_surface(Surface::Navigator);
            tree.set_menu(move |id, menu, _, cx| context_menu(&panel, id, menu, cx));
        });
        let subscriptions = vec![
            i18n::follow(window, cx, |panel: &mut Self, window, cx| {
                let placeholder = tr(cx).filter_objects();
                panel.filter.update(cx, |filter, cx| {
                    filter.set_placeholder(placeholder, window, cx)
                });
                panel.rebuild(cx);
            }),
            cx.observe(&hub, |panel, _, cx| panel.rebuild(cx)),
            cx.observe_global::<Theme>(Self::rebuild),
            cx.subscribe(&hub, |panel, _, event, cx| {
                let key = match event {
                    HubEvent::Connected(key) | HubEvent::Failed(key) => key,
                    HubEvent::Created(connection) => {
                        panel.wanted = Some(connection_id(*connection));
                        return panel.rebuild(cx);
                    }
                    HubEvent::PasswordNeeded(_) | HubEvent::RowsRestored(_) => return,
                };
                panel
                    .model
                    .set_expanded(connection_id(key.connection), true);
                panel.rebuild(cx);
            }),
            cx.subscribe(&filter, |panel, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    panel.rebuild(cx);
                }
            }),
            cx.subscribe_in(&tree, window, |panel, _, event, window, cx| {
                panel.on_tree(event, window, cx)
            }),
        ];
        let mut panel = Self {
            hub,
            model: NavigatorModel::default(),
            tree,
            filter,
            wanted: None,
            fetching: HashSet::new(),
            _subscriptions: subscriptions,
        };
        panel.rebuild(cx);
        panel
    }

    fn on_tree(&mut self, event: &TreeEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event {
            TreeEvent::Selected(id) => {
                if let Some(node) = self.model.node(id) {
                    cx.emit(NavigatorEvent::Selected(node.connection()));
                }
            }
            TreeEvent::Activated(id) => self.run(Command::Activate, &id.clone(), cx),
            TreeEvent::Expanded(id) | TreeEvent::Collapsed(id) => {
                let filtering = !self.filter.read(cx).value().is_empty();
                if filtering && !matches!(self.model.node(id), Some(NodeRef::Table { .. })) {
                    return;
                }
                let expanded = matches!(event, TreeEvent::Expanded(_));
                self.model.set_expanded(id.clone(), expanded);
                if expanded {
                    self.expanded(&id.clone(), cx);
                }
                self.rebuild(cx);
            }
        }
    }

    fn expanded(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        match self.model.node(id) {
            Some(NodeRef::Connection(connection)) => {
                let connection = *connection;
                self.connect(connection, "", cx);
            }
            Some(NodeRef::Database {
                connection,
                database,
            }) => {
                let (connection, database) = (*connection, database.clone());
                if self
                    .hub
                    .read(cx)
                    .engine(connection)
                    .capabilities()
                    .session_per_database()
                {
                    self.connect(connection, &database, cx);
                }
            }
            _ => {}
        }
    }

    fn connect(&mut self, connection: ConnectionId, database: &str, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            let key = hub.key(connection, database);
            if hub.state(&key) != LinkState::Open {
                hub.session(&key, cx).detach();
            }
        });
    }

    pub fn follow(
        &mut self,
        shown: Option<(ConnectionId, String, TableRef, TableKind)>,
        cx: &mut Context<Self>,
    ) {
        let Some((connection, database, table, kind)) = shown else {
            return;
        };
        let hub = self.hub.read(cx);
        self.wanted = Some(self.model.reveal(hub, connection, &database, &table, kind));
        self.rebuild(cx);
    }

    pub fn selected_node(&self, cx: &App) -> Option<NodeRef> {
        self.tree
            .read(cx)
            .selected()
            .and_then(|id| self.model.node(id))
            .cloned()
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.tree.focus_handle(cx).is_focused(window)
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let strings = tr(cx);
        let filter = self.filter.read(cx).value().to_string();
        let row_counts = theme::settings(cx).tree.row_counts;
        let nodes = self
            .model
            .build(self.hub.read(cx), &filter, strings, row_counts);
        let wanted = self.wanted.take();
        let found = wanted
            .as_ref()
            .is_some_and(|id| self.model.node(id).is_some());
        if !found {
            self.wanted = wanted.clone();
        }
        self.tree.update(cx, |tree, cx| {
            tree.set_nodes(nodes, cx);
            if found {
                tree.set_selected(wanted, cx);
            }
        });
        for columns in self.model.take_wanted_columns() {
            self.fetch_columns(columns, cx);
        }
        cx.notify();
    }

    fn fetch_columns(&mut self, wanted: WantedColumns, cx: &mut Context<Self>) {
        if !self.fetching.insert(wanted.clone()) {
            return;
        }
        let structure = self.hub.update(cx, |hub, cx| {
            hub.structure(&wanted.key, wanted.table.clone(), cx)
        });
        cx.spawn(async move |this, cx| {
            let outcome = structure.await;
            this.update(cx, |panel, cx| {
                panel.fetching.remove(&wanted);
                if let Err(error) = outcome {
                    let message = tr(cx).error(&error);
                    panel.model.columns_failed(wanted.node, message);
                }
                panel.rebuild(cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn open_selected(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.tree.read(cx).selected().cloned() else {
            return;
        };
        match self.model.node(&id) {
            Some(NodeRef::Connection(_)) => self.run(Command::Edit, &id, cx),
            Some(NodeRef::Table { .. }) => self.run(Command::ViewObject, &id, cx),
            Some(NodeRef::Object { .. }) => self.run(Command::ViewDefinition, &id, cx),
            _ => {}
        }
    }

    pub fn refresh_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.tree.read(cx).selected().cloned() {
            self.run(Command::Refresh, &id, cx);
        }
    }

    fn run(&mut self, command: Command, id: &SharedString, cx: &mut Context<Self>) {
        let Some(node) = self.model.node(id).cloned() else {
            return;
        };
        let connection = node.connection();
        let database = node.database();
        let command = match (command, &node) {
            (Command::Activate, NodeRef::Table { .. }) => Command::ViewObject,
            (Command::Activate, NodeRef::Object { .. }) => Command::ViewDefinition,
            _ => command,
        };
        match command {
            Command::Activate => {
                if matches!(node, NodeRef::Note(..)) {
                    self.connect(connection, "", cx);
                }
            }
            Command::Connect => {
                self.model.retry_columns();
                self.model.set_expanded(connection_id(connection), true);
                self.connect(connection, "", cx);
                self.rebuild(cx);
            }
            Command::Disconnect => cx.emit(NavigatorEvent::Disconnect(connection)),
            Command::Refresh => {
                self.model.retry_columns();
                self.hub.update(cx, |hub, cx| {
                    let key = hub.key(connection, &database);
                    if hub.state(&key) == LinkState::Open {
                        hub.refresh_catalog(&key, cx);
                    }
                })
            }
            Command::Edit => cx.emit(NavigatorEvent::Edit(connection)),
            Command::Duplicate => cx.emit(NavigatorEvent::Duplicate(connection)),
            Command::Delete => cx.emit(NavigatorEvent::Delete(connection)),
            Command::NewScript => cx.emit(NavigatorEvent::NewScript(connection, database)),
            Command::RecentScript => cx.emit(NavigatorEvent::RecentScript(connection, database)),
            Command::ScriptPicker => cx.emit(NavigatorEvent::ScriptPicker(connection, database)),
            Command::ViewObject | Command::ViewData => {
                if let NodeRef::Table { summary, .. } = node {
                    cx.emit(NavigatorEvent::OpenTable {
                        connection,
                        database,
                        table: summary.table,
                        kind: summary.kind,
                        view: matches!(command, Command::ViewData).then_some(TableView::Data),
                    });
                }
            }
            Command::ViewDefinition => {
                if let NodeRef::Object { object, .. } = node {
                    cx.emit(NavigatorEvent::Definition {
                        connection,
                        database,
                        object,
                    });
                }
            }
            Command::Export(format) => {
                if let NodeRef::Table { summary, .. } = node {
                    cx.emit(NavigatorEvent::Export {
                        connection,
                        database,
                        table: summary.table,
                        kind: summary.kind,
                        format,
                    });
                }
            }
            Command::Import => {
                if let NodeRef::Table { summary, .. } = node {
                    cx.emit(NavigatorEvent::Import {
                        connection,
                        database,
                        table: summary.table,
                    });
                }
            }
            Command::Generate(template) => {
                if let NodeRef::Table { summary, .. } = node {
                    cx.emit(NavigatorEvent::Generate {
                        connection,
                        database,
                        table: summary.table,
                        template,
                    });
                }
            }
            Command::Sessions => cx.emit(NavigatorEvent::Sessions(connection, database)),
            Command::Change(change) => {
                if let NodeRef::Table { summary, .. } = node {
                    let engine = self.hub.read(cx).engine(connection);
                    cx.emit(NavigatorEvent::Compose {
                        connection,
                        database,
                        content: table_change_template(engine.dialect(), &summary.table, change),
                    });
                }
            }
            Command::CopyName | Command::CopyFullName => {
                let name = match node {
                    NodeRef::Table { summary, .. } => {
                        if matches!(command, Command::CopyFullName) {
                            Some(format!("{}.{}", summary.table.schema, summary.table.name))
                        } else {
                            Some(summary.table.name)
                        }
                    }
                    NodeRef::Object { object, .. } => {
                        if matches!(command, Command::CopyFullName) {
                            Some(format!("{}.{}", object.schema, object.name))
                        } else {
                            Some(object.name)
                        }
                    }
                    NodeRef::Schema { schema, .. } => Some(schema),
                    NodeRef::Database { database, .. } => Some(database),
                    NodeRef::Connection(id) => self
                        .hub
                        .read(cx)
                        .profile(id)
                        .map(|profile| profile.name.clone()),
                    NodeRef::Note(_, text) => Some(text),
                    NodeRef::Column { name, .. } => Some(name),
                    _ => None,
                };
                if let Some(name) = name {
                    cx.write_to_clipboard(ClipboardItem::new_string(name));
                }
            }
        }
    }
}

fn item(
    panel: &WeakEntity<NavigatorPanel>,
    id: &SharedString,
    label: &'static str,
    command: Command,
) -> MenuItem {
    let panel = panel.clone();
    let id = id.clone();
    MenuItem::new(label).on_select(move |_, cx| {
        panel
            .update(cx, |panel, cx| panel.run(command, &id, cx))
            .ok();
    })
}

fn context_menu(
    panel: &WeakEntity<NavigatorPanel>,
    id: &SharedString,
    menu: Menu,
    cx: &mut App,
) -> Menu {
    let Some(owner) = panel.upgrade() else {
        return menu;
    };
    let owner = owner.read(cx);
    let Some(node) = owner.model.node(id).cloned() else {
        return menu;
    };
    let strings = tr(cx);
    let entry = |label: &'static str, command: Command| item(panel, id, label, command);
    let editor_for = |language: QueryLanguage| {
        let new_tab = match language {
            QueryLanguage::Sql => strings.new_sql_tab(),
            QueryLanguage::Json | QueryLanguage::Commands => strings.new_query_tab(),
        };
        Menu::new()
            .item(entry(strings.open_script(), Command::ScriptPicker).shortcut("F3"))
            .item(entry(strings.recent_script(), Command::RecentScript).shortcut("Ctrl+Enter"))
            .item(entry(new_tab, Command::NewScript).shortcut("Ctrl+]"))
    };
    let console_label = |language: QueryLanguage| match language {
        QueryLanguage::Sql => strings.sql_editor(),
        QueryLanguage::Json | QueryLanguage::Commands => strings.query_console(),
    };
    let refresh = entry(strings.refresh(), Command::Refresh)
        .icon(IconName::Refresh)
        .shortcut("F5");
    match node {
        NodeRef::Connection(connection) => {
            let hub = owner.hub.read(cx);
            let open = hub.state(&hub.key(connection, "")) != LinkState::Closed;
            let served = hub.engine(connection).capabilities().sessions;
            let language = hub.engine(connection).capabilities().language;
            let menu = menu.submenu(console_label(language), editor_for(language));
            let menu = if served {
                menu.item(
                    entry(strings.sessions_and_locks(), Command::Sessions).icon(IconName::Lock),
                )
            } else {
                menu
            };
            menu.separator()
                .item(
                    entry(strings.edit_connection_item(), Command::Edit)
                        .icon(IconName::Edit)
                        .shortcut("F4"),
                )
                .item(entry(strings.duplicate(), Command::Duplicate).icon(IconName::Plus))
                .item(if open {
                    entry(strings.disconnect(), Command::Disconnect).icon(IconName::Unplug)
                } else {
                    entry(strings.connect(), Command::Connect).icon(IconName::Plug)
                })
                .item(entry(strings.copy_name(), Command::CopyName).icon(IconName::Copy))
                .item(
                    entry(strings.delete_connection_item(), Command::Delete)
                        .icon(IconName::Trash)
                        .danger(),
                )
                .separator()
                .item(refresh)
        }
        NodeRef::Table { ref summary, .. } => {
            let hub = owner.hub.read(cx);
            let engine = hub.engine(node.connection());
            let language = engine.capabilities().language;
            let writable = summary.kind == TableKind::Table
                && engine.capabilities().allows(Feature::Writes)
                && !hub.is_read_only(&hub.key(node.connection(), &node.database()));
            let imports = engine.capabilities().allows(Feature::Import);
            let changes = [
                (strings.rename_table(), IconName::Edit, TableChange::Rename),
                (
                    strings.truncate_table(),
                    IconName::Remove,
                    TableChange::Truncate,
                ),
                (strings.drop_table(), IconName::Trash, TableChange::Drop),
            ];
            let templates = [
                ("SELECT", Some(TemplateKind::Select)),
                ("INSERT", Some(TemplateKind::Insert)),
                ("UPDATE", Some(TemplateKind::Update)),
                ("DELETE", Some(TemplateKind::Delete)),
                ("DDL", None),
            ]
            .into_iter()
            .fold(Menu::new(), |menu, (label, template)| {
                menu.item(entry(label, Command::Generate(template)))
            });
            let export = Menu::new()
                .item(entry(strings.export_csv(), Command::Export(Format::Csv)))
                .item(entry(strings.export_json(), Command::Export(Format::Json)))
                .item(entry(
                    strings.export_markdown(),
                    Command::Export(Format::Markdown),
                ));
            let menu = menu
                .item(entry(strings.view_object(), Command::ViewObject).shortcut("F4"))
                .item(entry(strings.open_data(), Command::ViewData).icon(IconName::Table))
                .separator()
                .submenu(console_label(language), editor_for(language));
            let menu = if language == QueryLanguage::Sql {
                menu.submenu(strings.generate_sql(), templates)
            } else {
                menu
            };
            let menu = menu.submenu(strings.export_data(), export);
            let menu = if writable && imports {
                menu.item(entry(strings.csv_import(), Command::Import).icon(IconName::Upload))
            } else {
                menu
            };
            let menu = menu
                .separator()
                .item(entry(strings.copy(), Command::CopyName).icon(IconName::Copy))
                .item(entry(strings.copy_full_name(), Command::CopyFullName))
                .separator();
            let menu = if writable {
                changes
                    .into_iter()
                    .fold(menu, |menu, (label, icon, change)| {
                        menu.item(entry(label, Command::Change(change)).icon(icon))
                    })
                    .separator()
            } else {
                menu
            };
            menu.item(refresh)
        }
        NodeRef::Database { connection, .. }
            if owner
                .hub
                .read(cx)
                .engine(connection)
                .capabilities()
                .sessions =>
        {
            let language = owner
                .hub
                .read(cx)
                .engine(connection)
                .capabilities()
                .language;
            menu.submenu(console_label(language), editor_for(language))
                .item(entry(strings.sessions_and_locks(), Command::Sessions).icon(IconName::Lock))
                .separator()
                .item(entry(strings.copy_name(), Command::CopyName).icon(IconName::Copy))
                .item(refresh)
        }
        NodeRef::Database { connection, .. } | NodeRef::Schema { connection, .. } => {
            let language = owner
                .hub
                .read(cx)
                .engine(connection)
                .capabilities()
                .language;
            menu.submenu(console_label(language), editor_for(language))
                .separator()
                .item(entry(strings.copy_name(), Command::CopyName).icon(IconName::Copy))
                .item(refresh)
        }
        NodeRef::Databases(_) | NodeRef::Schemas { .. } | NodeRef::Folder { .. } => {
            menu.item(refresh)
        }
        NodeRef::Object { .. } => menu
            .item(entry(strings.view_definition(), Command::ViewDefinition).shortcut("F4"))
            .separator()
            .item(entry(strings.copy(), Command::CopyName).icon(IconName::Copy))
            .item(entry(strings.copy_full_name(), Command::CopyFullName))
            .separator()
            .item(refresh),
        NodeRef::Column { .. } => {
            menu.item(entry(strings.copy_name(), Command::CopyName).icon(IconName::Copy))
        }
        NodeRef::Note(..) => menu
            .item(entry(strings.retry(), Command::Connect).icon(IconName::Refresh))
            .item(entry(strings.copy(), Command::CopyName).icon(IconName::Copy)),
    }
}

impl Render for NavigatorPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.hub.read(cx).profiles().is_empty();
        let strings = tr(cx);
        Panel::new(Surface::Navigator).child(
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(
                    div().flex_none().p(size::TIGHT_GAP).child(
                        TextField::new(&self.filter)
                            .dense()
                            .prefix(IconName::Filter)
                            .cleanable(),
                    ),
                )
                .children(empty.then(|| div().px(size::PADDING).child(strings.no_connections())))
                .child(div().flex_1().min_h_0().child(self.tree.clone())),
        )
    }
}
