use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Task, Window, WindowAppearance, div,
};
use raica_domain::{
    ConnectionId, HistoryEntry, IDLE_WARNING, Language, QueryLanguage, SavedTab, SchemaObject,
    ScriptId, Settings, TableKind, TableRef, ThemeChoice, TransactionState, TreeSide, Workspace,
    sql::{TemplateKind, statement_template},
};
use raica_ui::{
    Button, IconName, Menu, MenuItem, Pane, Split, TabStrip, Toast, WindowExt as _,
    theme::{self, Appearance, size},
};

use crate::{
    analyze::{AnalyzeKind, AnalyzeTab, OpenScript},
    connections::{
        ConnectionHub, HubEvent, LinkState, SessionKey, TransactionOp, open_connection_dialog,
        open_import_dialog, open_local_review, open_password_prompt, open_tunnel_failure,
        open_url_dialog,
    },
    dialogs::{self, Confirmation},
    export::Format,
    history::{HistoryEvent, HistoryPanel},
    i18n::{self, tr},
    keymap,
    navigator::{NavigatorEvent, NavigatorPanel, NodeRef},
    services::Services,
    sessions::SessionsTab,
    sql::{Placement, RunScope, SqlTab, SqlTabEvent},
    table::{TableTab, TableTabEvent, TableView},
    undo,
    workbench::{pickers, status::status_bar, work_tab::WorkTab},
};

const PERSIST_DELAY: Duration = Duration::from_millis(600);
const IDLE_CHECK: Duration = Duration::from_secs(1);

const REOPENABLE_TABS: usize = 20;

pub struct Workbench {
    pub(super) hub: Entity<ConnectionHub>,
    navigator: Entity<NavigatorPanel>,
    pub(super) tabs: Vec<WorkTab>,
    closed: Vec<(usize, SavedTab)>,
    pub(super) active: usize,
    selected: Option<ConnectionId>,
    pub(super) theme: ThemeChoice,
    pub(super) language: Language,
    local_reviewed: bool,
    editor_height: Option<u32>,
    last_view: TableView,
    focus: FocusHandle,
    restored: bool,
    quit_confirmed: bool,
    persisted: Workspace,
    persist_task: Option<Task<()>>,
    history_subscription: Option<Subscription>,
    idle_warned: HashSet<(SessionKey, Instant)>,
    subscriptions: Vec<Subscription>,
}

impl Workbench {
    pub fn new(services: Services, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = cx.new(|_| ConnectionHub::new(services));
        let navigator = cx.new(|cx| NavigatorPanel::new(hub.clone(), window, cx));
        let subscriptions = vec![
            i18n::follow(window, cx, |_, window, cx| {
                window.set_window_title(tr(cx).app_name());
                cx.notify();
            }),
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |shell, window, cx| {
                shell.apply_appearance(window, cx)
            }),
            cx.subscribe_in(&hub, window, |shell, hub, event, window, cx| match event {
                HubEvent::PasswordNeeded(connection) => {
                    open_password_prompt(hub.clone(), *connection, window, cx)
                }
                HubEvent::Failed(key) => open_tunnel_failure(hub, key, window, cx),
                HubEvent::Connected(_) => {}
                HubEvent::RowsRestored(key) => shell.transaction_ended(key, window, cx),
                HubEvent::Created(connection) => {
                    shell.selected = Some(*connection);
                    cx.notify();
                }
            }),
            cx.subscribe_in(&navigator, window, |shell, _, event, window, cx| {
                shell.on_navigator(event, window, cx)
            }),
            cx.on_app_quit(|shell, cx| {
                for tab in &shell.tabs {
                    tab.commit_edit(cx);
                }
                let snapshot = shell.restored.then(|| shell.workspace(cx));
                let store = shell.hub.read(cx).services().workspace.clone();
                cx.background_executor().spawn(async move {
                    if let Some(snapshot) = snapshot
                        && let Err(error) = store.store(&snapshot)
                    {
                        eprintln!("Could not save the workspace: {error}");
                    }
                })
            }),
        ];
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut shell = Self {
            hub,
            navigator,
            tabs: Vec::new(),
            closed: Vec::new(),
            active: 0,
            selected: None,
            theme: ThemeChoice::default(),
            language: Language::default(),
            local_reviewed: false,
            editor_height: None,
            last_view: TableView::default(),
            focus,
            restored: false,
            quit_confirmed: false,
            persisted: Workspace::default(),
            persist_task: None,
            history_subscription: None,
            idle_warned: HashSet::new(),
            subscriptions,
        };
        shell.restore(window, cx);
        shell.watch_idle(window, cx);
        let this = cx.entity().downgrade();
        window.set_close_guard(cx, move |window, cx| {
            this.update(cx, |shell, cx| shell.may_close(window, cx))
                .unwrap_or(true)
        });
        shell
    }

    fn watch_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(IDLE_CHECK).await;
                if this
                    .update_in(cx, |shell, window, cx| shell.expire_idle(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn expire_idle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let held: Vec<_> = hub
            .open_sessions()
            .filter_map(|(key, session)| {
                let profile = hub.profile(key.connection)?;
                let limit = profile.environment.policy().idle_rollback?;
                let state = session.state();
                Some((
                    key.clone(),
                    session.clone(),
                    profile.name.clone(),
                    state.transaction.pending_writes(),
                    state.touched?,
                    limit,
                ))
            })
            .collect();
        if held.is_empty() {
            return;
        }
        for (key, session, name, writes, touched, limit) in held {
            let idle = touched.elapsed();
            if idle >= limit {
                let expiring = cx
                    .background_executor()
                    .spawn(async move { session.expire_idle(limit).await });
                cx.spawn_in(window, async move |this, cx| {
                    let outcome = expiring.await;
                    this.update_in(cx, |shell, window, cx| {
                        match outcome {
                            Ok(Some(rows)) => {
                                if writes > 0 {
                                    let text = tr(cx).idle_rolled_back(&name, rows);
                                    window.toast(Toast::warning(text), cx);
                                }
                                shell.transaction_ended(&key, window, cx);
                            }
                            Ok(None) => {}
                            Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
                        }
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            } else if idle >= IDLE_WARNING && writes > 0 && self.idle_warned.insert((key, touched))
            {
                window.toast(Toast::warning(tr(cx).idle_warning(&name)), cx);
            }
        }
        cx.notify();
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let profiles = self.hub.update(cx, |hub, cx| hub.reload(cx));
        let store = self.hub.read(cx).services().workspace.clone();
        let load = cx.background_executor().spawn(async move { store.load() });
        cx.spawn_in(window, async move |this, cx| {
            profiles.await;
            let loaded = load.await;
            this.update_in(cx, |shell, window, cx| match loaded {
                Ok(workspace) => {
                    shell.apply_workspace(workspace, window, cx);
                    shell.restored = true;
                    shell.review_local_connections(window, cx);
                }
                Err(error) => window.toast(Toast::error(tr(cx).restore_failed(&error)), cx),
            })
            .ok();
        })
        .detach();
    }

    fn apply_workspace(
        &mut self,
        workspace: Workspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme = workspace.theme;
        theme::apply(self.appearance(window), workspace.settings.clone(), cx);
        self.language = workspace.language;
        i18n::apply(self.language, cx);
        self.persisted = workspace.clone();
        self.local_reviewed = workspace.local_reviewed;
        self.editor_height = workspace.editor_height;
        let mut active = 0;
        let reopened = if workspace.settings.window.reopen_tabs {
            workspace.tabs
        } else {
            Vec::new()
        };
        for (index, saved) in reopened.into_iter().enumerate() {
            if let Some(tab) = self.build_saved_tab(saved, window, cx) {
                if index == workspace.active {
                    active = self.tabs.len();
                }
                self.tabs.push(tab);
            }
        }
        if !self.tabs.is_empty() {
            self.activate(active, window, cx);
        }
        cx.notify();
    }

    fn build_saved_tab(
        &mut self,
        saved: SavedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<WorkTab> {
        let connection = match &saved {
            SavedTab::Script { connection, .. } | SavedTab::Table { connection, .. } => *connection,
        };
        self.hub.read(cx).profile(connection)?;
        match saved {
            SavedTab::Script {
                database, script, ..
            } => self.build_sql_tab(script, database, window, cx),
            SavedTab::Table {
                connection,
                database,
                table,
                kind,
                filter,
            } => Some(self.build_table_tab(connection, database, table, kind, filter, window, cx)),
        }
    }

    fn can_reopen(&self, saved: &SavedTab, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        match saved {
            SavedTab::Script {
                connection, script, ..
            } => {
                hub.profile(*connection).is_some()
                    && self.tabs.iter().all(|tab| tab.script(cx) != Some(*script))
                    && hub.services().scripts.script(*script).is_ok()
            }
            SavedTab::Table { connection, .. } => hub.profile(*connection).is_some(),
        }
    }

    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some((index, saved)) = self.closed.pop() {
            if !self.can_reopen(&saved, cx) {
                continue;
            }
            let Some(tab) = self.build_saved_tab(saved, window, cx) else {
                continue;
            };
            if let Some(previous) = self.tabs.get(self.active) {
                previous.commit_edit(cx);
            }
            let index = index.min(self.tabs.len());
            self.tabs.insert(index, tab);
            self.active = usize::MAX;
            return self.activate(index, window, cx);
        }
    }

    fn workspace(&self, cx: &App) -> Workspace {
        let saved: Vec<(usize, SavedTab)> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| Some((index, tab.snapshot(cx)?)))
            .collect();
        let before = saved.iter().filter(|(index, _)| *index < self.active);
        let active = before.count().min(saved.len().saturating_sub(1));
        Workspace {
            tabs: saved.into_iter().map(|(_, tab)| tab).collect(),
            active,
            theme: self.theme,
            language: self.language,
            local_reviewed: self.local_reviewed,
            editor_height: self.editor_height,
            settings: theme::settings(cx).clone(),
        }
    }

    fn review_local_connections(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local_reviewed {
            return;
        }
        let this = cx.entity().downgrade();
        let opened = open_local_review(self.hub.clone(), window, cx, move |cx| {
            this.update(cx, |shell, cx| {
                shell.local_reviewed = true;
                shell.schedule_persist(cx);
            })
            .ok();
        });
        if !opened {
            self.local_reviewed = true;
            self.schedule_persist(cx);
        }
    }

    fn remember_editor_height(&mut self, height: u32, cx: &mut Context<Self>) {
        self.editor_height = Some(height);
        for tab in &self.tabs {
            if let WorkTab::Sql(tab) = tab {
                tab.update(cx, |tab, _| tab.set_editor_height(Some(height)));
            }
        }
        self.schedule_persist(cx);
    }

    fn schedule_persist(&mut self, cx: &mut Context<Self>) {
        if !self.restored {
            return;
        }
        self.persist_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PERSIST_DELAY).await;
            let Ok(Some((store, snapshot))) = this.update(cx, |shell, cx| {
                let snapshot = shell.workspace(cx);
                (snapshot != shell.persisted).then(|| {
                    shell.persisted = snapshot.clone();
                    (shell.hub.read(cx).services().workspace.clone(), snapshot)
                })
            }) else {
                return;
            };
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = store.store(&snapshot) {
                        eprintln!("Could not save the workspace: {error}");
                    }
                })
                .await;
        }));
    }

    fn build_sql_tab(
        &mut self,
        script: ScriptId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<WorkTab> {
        let store = self.hub.read(cx).services().scripts.clone();
        let (info, content) = match store.script(script) {
            Ok(found) => found,
            Err(error) => {
                window.toast(Toast::error(tr(cx).error(&error)), cx);
                return None;
            }
        };
        let hub = self.hub.clone();
        let tab = cx.new(|cx| SqlTab::new(hub, database, info, content, window, cx));
        let height = self.editor_height;
        tab.update(cx, |tab, _| tab.set_editor_height(height));
        self.subscriptions.push(
            cx.subscribe_in(&tab, window, |shell, tab, event, window, cx| {
                match event {
                    SqlTabEvent::Retargeted => shell.schedule_persist(cx),
                    SqlTabEvent::Resized(height) => {
                        shell.remember_editor_height(f32::from(*height).round() as u32, cx)
                    }
                    SqlTabEvent::OpenTable(summary) => {
                        let (connection, database) = {
                            let tab = tab.read(cx);
                            (tab.connection, tab.database.clone())
                        };
                        let table = summary.table.clone();
                        shell.open_table(
                            connection,
                            database,
                            table,
                            summary.kind,
                            None,
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
            }),
        );
        self.subscriptions
            .push(cx.observe(&tab, |_, _, cx| cx.notify()));
        Some(WorkTab::Sql(tab))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_table_tab(
        &mut self,
        connection: ConnectionId,
        database: String,
        table: TableRef,
        kind: TableKind,
        filter: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> WorkTab {
        let hub = self.hub.clone();
        let view = self.last_view;
        let tab = cx.new(|cx| {
            TableTab::new(
                hub, connection, database, table, kind, filter, view, window, cx,
            )
        });
        self.subscriptions.push(cx.subscribe_in(
            &tab,
            window,
            |shell, emitter, event, window, cx| {
                match event {
                    TableTabEvent::Open {
                        database,
                        table,
                        kind,
                        filter,
                    } => {
                        let connection = shell.tabs.get(shell.active).map(|tab| tab.connection(cx));
                        if let Some(connection) = connection {
                            let tab = shell.build_table_tab(
                                connection,
                                database.clone(),
                                table.clone(),
                                *kind,
                                filter.clone(),
                                window,
                                cx,
                            );
                            shell.tabs.push(tab);
                            shell.activate(shell.tabs.len() - 1, window, cx);
                        }
                    }
                    TableTabEvent::ViewChanged(view) => shell.last_view = *view,
                    TableTabEvent::Changed => shell.schedule_persist(cx),
                    TableTabEvent::Generate(template) => {
                        let tab = emitter.read(cx);
                        let target = (tab.connection, tab.database.clone());
                        let table = tab.table.clone();
                        shell.generate(target, table, *template, window, cx);
                    }
                }
                cx.notify();
            },
        ));
        self.subscriptions.push(cx.observe(&tab, |shell, _, cx| {
            shell.schedule_persist(cx);
            cx.notify();
        }));
        WorkTab::Table(tab)
    }

    pub(super) fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.tabs.get(self.active) {
            previous.commit_edit(cx);
        }
        if self.tabs.is_empty() {
            self.active = 0;
            self.focus.focus(window, cx);
        } else {
            self.active = index.min(self.tabs.len() - 1);
            self.tabs[self.active].activate(window, cx);
        }
        let shown = self.tabs.get(self.active).and_then(|tab| tab.table(cx));
        self.navigator
            .update(cx, |navigator, cx| navigator.follow(shown, cx));
        self.schedule_persist(cx);
        cx.notify();
    }

    fn current(&self, cx: &App) -> Option<(ConnectionId, String)> {
        let shown = self.tabs.get(self.active);
        let hub = self.hub.read(cx);
        if let Some(tab) = shown.filter(|tab| hub.profile(tab.connection(cx)).is_some()) {
            return Some((tab.connection(cx), tab.database(cx)));
        }
        self.selected
            .filter(|id| hub.profile(*id).is_some())
            .or_else(|| hub.profiles().first().map(|profile| profile.id))
            .map(|id| (id, String::new()))
    }

    fn current_key(&self, cx: &App) -> Option<SessionKey> {
        let (connection, database) = self.current(cx)?;
        Some(self.hub.read(cx).key(connection, &database))
    }

    pub(super) fn new_script(
        &mut self,
        connection: ConnectionId,
        database: String,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.hub.read(cx).services().scripts.clone();
        match store.create_script(connection, &content) {
            Ok(script) => self.open_script(script.id, database, window, cx),
            Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
        }
    }

    pub fn open_analysis(
        &mut self,
        kind: AnalyzeKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self
            .tabs
            .iter()
            .position(|tab| matches!(tab, WorkTab::Analyze(tab) if tab.read(cx).kind == kind));
        if let Some(index) = open {
            return self.activate(index, window, cx);
        }
        let services = self.hub.read(cx).services().clone();
        let connection = self.current(cx).map(|(connection, _)| connection);
        let tab = cx.new(|cx| AnalyzeTab::new(kind, services, connection, window, cx));
        cx.subscribe_in(&tab, window, |shell, _, event: &OpenScript, window, cx| {
            let content = event.content.clone();
            shell.new_script(event.connection, String::new(), content, window, cx)
        })
        .detach();
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        self.tabs.push(WorkTab::Analyze(tab));
        self.activate(self.tabs.len() - 1, window, cx);
    }

    pub(super) fn open_script(
        &mut self,
        script: ScriptId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.script(cx) == Some(script))
        {
            return self.activate(index, window, cx);
        }
        if let Some(tab) = self.build_sql_tab(script, database, window, cx) {
            self.tabs.push(tab);
            self.activate(self.tabs.len() - 1, window, cx);
        }
    }

    pub(super) fn recent_script(
        &mut self,
        target: Option<(ConnectionId, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((connection, database)) = target.or_else(|| self.current(cx)) else {
            return open_connection_dialog(self.hub.clone(), None, window, cx);
        };
        let store = self.hub.read(cx).services().scripts.clone();
        match store.recent_script(connection) {
            Ok(Some(script)) => self.open_script(script.id, database, window, cx),
            Ok(None) => self.new_script(connection, database, String::new(), window, cx),
            Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
        }
    }

    fn open_sessions(
        &mut self,
        connection: ConnectionId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open = self.tabs.iter().position(
            |tab| matches!(tab, WorkTab::Sessions(sessions) if sessions.read(cx).connection == connection),
        );
        if let Some(index) = open {
            return self.activate(index, window, cx);
        }
        let hub = self.hub.clone();
        let services = hub.read(cx).services().clone();
        let tab = cx.new(|cx| SessionsTab::new(hub, services, connection, database, window, cx));
        cx.observe(&tab, |_, _, cx| cx.notify()).detach();
        self.tabs.push(WorkTab::Sessions(tab));
        self.activate(self.tabs.len() - 1, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_table(
        &mut self,
        connection: ConnectionId,
        database: String,
        table: TableRef,
        kind: TableKind,
        view: Option<TableView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.hub.read(cx).key(connection, &database);
        let index = match self.tabs.iter().position(|tab| tab.shows(&key, &table, cx)) {
            Some(index) => index,
            None => {
                let tab = self.build_table_tab(
                    connection,
                    database,
                    table,
                    kind,
                    String::new(),
                    window,
                    cx,
                );
                self.tabs.push(tab);
                self.tabs.len() - 1
            }
        };
        if let (Some(view), WorkTab::Table(tab)) = (view, &self.tabs[index]) {
            tab.update(cx, |tab, cx| tab.set_view(view, window, cx));
        }
        self.activate(index, window, cx);
    }

    fn on_navigator(
        &mut self,
        event: &NavigatorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NavigatorEvent::OpenTable {
                connection,
                database,
                table,
                kind,
                view,
            } => self.open_table(
                *connection,
                database.clone(),
                table.clone(),
                *kind,
                *view,
                window,
                cx,
            ),
            NavigatorEvent::Export {
                connection,
                database,
                table,
                kind,
                format,
            } => self.export_table(
                (*connection, database.clone()),
                table.clone(),
                *kind,
                *format,
                window,
                cx,
            ),
            NavigatorEvent::Import {
                connection,
                database,
                table,
            } => self.import_table((*connection, database.clone()), table.clone(), window, cx),
            NavigatorEvent::Generate {
                connection,
                database,
                table,
                template,
            } => self.generate(
                (*connection, database.clone()),
                table.clone(),
                *template,
                window,
                cx,
            ),
            NavigatorEvent::Definition {
                connection,
                database,
                object,
            } => self.definition((*connection, database.clone()), object.clone(), window, cx),
            NavigatorEvent::Selected(connection) => {
                self.selected = Some(*connection);
                cx.notify();
            }
            NavigatorEvent::NewScript(connection, database) => {
                self.new_script(*connection, database.clone(), String::new(), window, cx)
            }
            NavigatorEvent::RecentScript(connection, database) => {
                self.recent_script(Some((*connection, database.clone())), window, cx)
            }
            NavigatorEvent::ScriptPicker(connection, database) => {
                pickers::scripts(&self.hub, *connection, database.clone(), window, cx)
            }
            NavigatorEvent::Sessions(connection, database) => {
                self.open_sessions(*connection, database.clone(), window, cx)
            }
            NavigatorEvent::Compose {
                connection,
                database,
                content,
            } => self.new_script(*connection, database.clone(), content.clone(), window, cx),
            NavigatorEvent::Edit(connection) => {
                let profile = self.hub.read(cx).profile(*connection).cloned();
                open_connection_dialog(self.hub.clone(), profile, window, cx);
            }
            NavigatorEvent::Duplicate(connection) => self.duplicate(*connection, window, cx),
            NavigatorEvent::Delete(connection) => self.confirm_delete(*connection, window, cx),
            NavigatorEvent::Disconnect(connection) => self.disconnect(*connection, window, cx),
        }
    }

    fn export_table(
        &mut self,
        (connection, database): (ConnectionId, String),
        table: TableRef,
        kind: TableKind,
        format: Format,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table(
            connection,
            database,
            table,
            kind,
            Some(TableView::Data),
            window,
            cx,
        );
        if let Some(WorkTab::Table(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.export_data(format, window, cx));
        }
    }

    fn import_table(
        &mut self,
        (connection, database): (ConnectionId, String),
        table: TableRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table(
            connection,
            database,
            table,
            TableKind::Table,
            Some(TableView::Data),
            window,
            cx,
        );
        if let Some(WorkTab::Table(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.import_csv(window, cx));
        }
    }

    fn generate(
        &mut self,
        (connection, database): (ConnectionId, String),
        table: TableRef,
        template: Option<TemplateKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.hub.read(cx).key(connection, &database);
        let engine = self.hub.read(cx).engine(connection);
        if engine.capabilities().language != QueryLanguage::Sql {
            return;
        }
        let structure = self
            .hub
            .update(cx, |hub, cx| hub.structure(&key, table.clone(), cx));
        cx.spawn_in(window, async move |_, cx| {
            let structure = structure.await;
            cx.update(|window, cx| match structure {
                Ok(structure) => {
                    let sql = match template {
                        Some(kind) => Some(statement_template(
                            engine.dialect(),
                            &table,
                            &structure.columns,
                            kind,
                        )),
                        None => structure.ddl,
                    };
                    match sql {
                        Some(sql) => dialogs::show_sql(table.name.clone(), vec![sql], window, cx),
                        None => window.toast(Toast::warning(tr(cx).no_ddl()), cx),
                    }
                }
                Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
            })
            .ok();
        })
        .detach();
    }

    fn definition(
        &mut self,
        (connection, database): (ConnectionId, String),
        object: SchemaObject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.hub.read(cx).key(connection, &database);
        let name = object.name.clone();
        let definition = self
            .hub
            .update(cx, |hub, cx| hub.definition(&key, object, cx));
        cx.spawn_in(window, async move |_, cx| {
            let definition = definition.await;
            cx.update(|window, cx| match definition {
                Ok(Some(sql)) => dialogs::show_sql(name, vec![sql], window, cx),
                Ok(None) => window.toast(Toast::warning(tr(cx).no_definition()), cx),
                Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
            })
            .ok();
        })
        .detach();
    }

    fn confirm_delete(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.hub.read(cx).profile(connection).cloned() else {
            return;
        };
        for tab in &self.tabs {
            tab.commit_edit(cx);
        }
        let strings = tr(cx);
        let mine: Vec<&WorkTab> = self
            .tabs
            .iter()
            .filter(|tab| tab.connection(cx) == connection)
            .collect();
        let rows: usize = mine.iter().map(|tab| tab.pending(cx)).sum();
        let scripts = self
            .hub
            .read(cx)
            .services()
            .scripts
            .scripts(connection)
            .map(|scripts| scripts.len())
            .unwrap_or_default();
        let mut message = strings.delete_connection_message(&profile.name);
        if !mine.is_empty() || scripts > 0 {
            message.push('\n');
            message.push_str(&strings.delete_connection_closes(
                mine.len() as u64,
                rows as u64,
                scripts as u64,
            ));
        }
        let writes = self.hub.read(cx).uncommitted(connection);
        if writes > 0 {
            message.push('\n');
            message.push_str(&strings.uncommitted_lost(writes));
        }
        let shell = cx.entity();
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.delete_connection_title().into(),
                message: message.into(),
                statements: Vec::new(),
                ok_text: strings.delete().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                shell.update(cx, |shell, cx| {
                    shell.delete_connection(connection, window, cx)
                })
            },
        );
    }

    fn duplicate(&mut self, connection: ConnectionId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.hub.read(cx).profile(connection) else {
            return;
        };
        let wanted = tr(cx).duplicate_of(&profile.name);
        let duplicate = self
            .hub
            .update(cx, |hub, cx| hub.duplicate_profile(connection, wanted, cx));
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = duplicate.await {
                cx.update(|window, cx| window.toast(Toast::error(tr(cx).error(&error)), cx))
                    .ok();
            }
        })
        .detach();
    }

    fn delete_connection(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kept: Vec<WorkTab> = std::mem::take(&mut self.tabs)
            .into_iter()
            .filter(|tab| {
                let keep = tab.connection(cx) != connection;
                if !keep {
                    tab.cancel(cx);
                }
                keep
            })
            .collect();
        self.tabs = kept;
        self.activate(self.active, window, cx);
        let delete = self
            .hub
            .update(cx, |hub, cx| hub.delete_profile(connection, cx));
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = delete.await {
                cx.update(|window, cx| window.toast(Toast::error(tr(cx).error(&error)), cx))
                    .ok();
            }
        })
        .detach();
    }

    pub(super) fn connect_current(&mut self, cx: &mut Context<Self>) {
        if let Some(key) = self.current_key(cx) {
            self.hub
                .update(cx, |hub, cx| hub.session(&key, cx))
                .detach();
        }
    }

    pub(super) fn disconnect_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((connection, _)) = self.current(cx) {
            self.disconnect(connection, window, cx);
        }
    }

    fn disconnect(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let writes = self.hub.read(cx).uncommitted(connection);
        if writes == 0 {
            return self
                .hub
                .update(cx, |hub, cx| hub.disconnect(connection, cx));
        }
        let strings = tr(cx);
        let hub = self.hub.clone();
        dialogs::confirm(
            Confirmation {
                target: self.hub.read(cx).profile(connection).map(Into::into),
                title: strings.disconnect().into(),
                message: strings.uncommitted_lost(writes).into(),
                statements: Vec::new(),
                ok_text: strings.disconnect().into(),
                danger: true,
            },
            window,
            cx,
            move |_, cx| hub.update(cx, |hub, cx| hub.disconnect(connection, cx)),
        );
    }

    pub(super) fn choose_connection(
        &mut self,
        connection: ConnectionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = Some(connection);
        if let Some(WorkTab::Sql(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| {
                tab.retarget(connection, String::new(), window, cx)
            });
        }
        cx.notify();
    }

    pub(super) fn choose_schema(
        &mut self,
        database: String,
        schema: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(WorkTab::Sql(tab)) = self.tabs.get(self.active) else {
            return;
        };
        let connection = tab.read(cx).connection;
        tab.update(cx, |tab, cx| {
            tab.retarget(connection, database.clone(), window, cx)
        });
        let Some(schema) = schema else {
            return;
        };
        let key = self.hub.read(cx).key(connection, &database);
        let switch = self
            .hub
            .update(cx, |hub, cx| hub.use_schema(&key, schema, cx));
        cx.spawn_in(window, async move |_, cx| {
            if let Err(error) = switch.await {
                cx.update(|window, cx| window.toast(Toast::error(tr(cx).error(&error)), cx))
                    .ok();
            }
        })
        .detach();
    }

    pub(super) fn transaction(
        &mut self,
        op: TransactionOp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.current_key(cx) else {
            return;
        };
        let work = self.hub.update(cx, |hub, cx| hub.transaction(&key, op, cx));
        cx.spawn_in(window, async move |this, cx| {
            let outcome = work.await;
            this.update_in(cx, |shell, window, cx| match outcome {
                Ok(()) => {
                    if matches!(op, TransactionOp::Commit | TransactionOp::Rollback) {
                        shell.transaction_ended(&key, window, cx);
                    }
                }
                Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
            })
            .ok();
        })
        .detach();
    }

    fn transaction_ended(&mut self, key: &SessionKey, window: &mut Window, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            if let WorkTab::Table(table) = tab
                && tab.key(cx) == *key
            {
                table.update(cx, |table, cx| table.transaction_ended(window, cx));
            }
        }
    }

    pub(super) fn toggle_read_only(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read_only = self
            .current_key(cx)
            .and_then(|key| self.hub.read(cx).session_state(&key))
            .is_some_and(|state| state.read_only);
        self.transaction(TransactionOp::ReadOnly(!read_only), window, cx);
    }

    fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.quit_confirmed {
            return true;
        }
        for tab in &self.tabs {
            tab.commit_edit(cx);
        }
        let dirty: Vec<u64> = self
            .tabs
            .iter()
            .map(|tab| tab.pending(cx) as u64)
            .filter(|pending| *pending > 0)
            .collect();
        let writes: u64 = self
            .hub
            .read(cx)
            .open_transactions()
            .iter()
            .map(|(_, writes)| u64::from(*writes))
            .sum();
        if dirty.is_empty() && writes == 0 {
            return true;
        }
        if window.has_dialog(cx) {
            return false;
        }
        let shell = cx.entity();
        let strings = tr(cx);
        let mut message = Vec::new();
        if !dirty.is_empty() {
            message.push(strings.quit_message(dirty.iter().sum(), dirty.len() as u64));
        }
        if writes > 0 {
            message.push(strings.uncommitted_lost(writes));
        }
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.quit_title().into(),
                message: message.join("\n").into(),
                statements: Vec::new(),
                ok_text: strings.discard_and_quit().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                shell.update(cx, |shell, _| shell.quit_confirmed = true);
                window.remove_window();
            },
        );
        false
    }

    pub(super) fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        tab.commit_edit(cx);
        let pending = tab.pending(cx);
        if pending == 0 {
            return self.remove_tab(index, window, cx);
        }
        self.activate(index, window, cx);
        let shell = cx.entity();
        let strings = tr(cx);
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.close_dirty_tab_title().into(),
                message: strings.close_dirty_tab_message(pending as u64).into(),
                statements: Vec::new(),
                ok_text: strings.close_and_discard().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| shell.update(cx, |shell, cx| shell.remove_tab(index, window, cx)),
        );
    }

    pub(super) fn remove_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(index);
        tab.cancel(cx);
        if let WorkTab::Sql(sql) = &tab {
            sql.update(cx, |sql, cx| sql.discard_if_empty(cx));
        }
        if let Some(saved) = tab.snapshot(cx)
            && self.can_reopen(&saved, cx)
        {
            self.closed.push((index, saved));
            let excess = self.closed.len().saturating_sub(REOPENABLE_TABS);
            self.closed.drain(..excess);
        }
        if index < self.active {
            self.active -= 1;
        }
        let next = self.active;
        self.active = usize::MAX;
        self.activate(next, window, cx);
    }

    fn step_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len();
        if count < 2 {
            return;
        }
        let next = if forward {
            (self.active + 1) % count
        } else {
            (self.active + count - 1) % count
        };
        self.activate(next, window, cx);
    }

    pub(super) fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        let panel = cx.new(|cx| HistoryPanel::new(hub, window, cx));
        self.history_subscription =
            Some(
                cx.subscribe_in(&panel, window, |shell, _, event, window, cx| match event {
                    HistoryEvent::Open(entry) => shell.reuse_statement(entry, window, cx),
                    HistoryEvent::Undo(id) => {
                        window.close_sheet(cx);
                        undo::run(shell.hub.clone(), *id, window, cx);
                    }
                }),
            );
        window.open_sheet(cx, move |sheet, _, cx| {
            sheet
                .title(tr(cx).statement_history())
                .width(size::sheet_width(cx))
                .child(panel.clone())
        });
    }

    fn reuse_statement(
        &mut self,
        entry: &HistoryEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.close_sheet(cx);
        let connection = Some(entry.connection)
            .filter(|id| self.hub.read(cx).profile(*id).is_some())
            .or_else(|| self.current(cx).map(|(id, _)| id));
        if let Some(connection) = connection {
            self.new_script(
                connection,
                String::new(),
                entry.statement.clone(),
                window,
                cx,
            );
        }
    }

    pub(super) fn set_language(&mut self, language: Language, cx: &mut Context<Self>) {
        self.language = language;
        i18n::apply(language, cx);
        self.schedule_persist(cx);
    }

    fn appearance(&self, window: &Window) -> Appearance {
        match (self.theme, window.appearance()) {
            (ThemeChoice::Light, _) => Appearance::Light,
            (ThemeChoice::Dark, _) => Appearance::Dark,
            (ThemeChoice::System, WindowAppearance::Dark | WindowAppearance::VibrantDark) => {
                Appearance::Dark
            }
            (ThemeChoice::System, _) => Appearance::Light,
        }
    }

    fn apply_appearance(&self, window: &Window, cx: &mut App) {
        let chosen = theme::settings(cx).clone();
        theme::apply(self.appearance(window), chosen, cx);
    }

    pub(super) fn change_settings(
        &mut self,
        chosen: Settings,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        theme::apply(self.appearance(window), chosen.sanitized(), cx);
        self.schedule_persist(cx);
        cx.notify();
    }

    fn shows_status_bar(&self, key: Option<&SessionKey>, cx: &App) -> bool {
        if theme::settings(cx).window.status_bar {
            return true;
        }
        let Some(key) = key else {
            return false;
        };
        let hub = self.hub.read(cx);
        hub.state(key) == LinkState::Connecting
            || hub
                .session_state(key)
                .is_some_and(|session| session.transaction != TransactionState::Idle)
    }

    fn body_split(&self, body: AnyElement, cx: &mut Context<Self>) -> Split {
        let navigator = Pane::new()
            .size(size::navigator_width(cx))
            .fixed()
            .child(self.navigator.clone());
        let work = Pane::new().child(
            div()
                .flex()
                .flex_col()
                .size_full()
                .child(self.tab_strip(cx))
                .child(div().flex_1().min_h_0().child(body)),
        );
        let tree = &theme::settings(cx).tree;
        let size = usize::from(tree.font_size);
        match tree.side {
            TreeSide::Left => Split::horizontal(("workbench-split", size))
                .pane(navigator)
                .pane(work),
            TreeSide::Right => Split::horizontal(("workbench-split-mirrored", size))
                .pane(work)
                .pane(navigator),
        }
    }

    pub(super) fn set_theme(
        &mut self,
        theme: ThemeChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme = theme;
        self.apply_appearance(window, cx);
        self.schedule_persist(cx);
        cx.notify();
    }

    fn run_sql(
        &mut self,
        scope: RunScope,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(WorkTab::Sql(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.run(scope, placement, window, cx));
        }
    }

    fn open_object(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigator.read(cx).is_focused(window, cx) {
            self.navigator
                .update(cx, |navigator, cx| navigator.open_selected(cx));
        } else if let Some(WorkTab::Sql(tab)) = self.tabs.get(self.active) {
            tab.update(cx, |tab, cx| tab.open_object_at_caret(window, cx));
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigator.read(cx).is_focused(window, cx) {
            return self
                .navigator
                .update(cx, |navigator, cx| navigator.refresh_selected(cx));
        }
        match self.tabs.get(self.active) {
            Some(WorkTab::Table(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(WorkTab::Sql(tab)) => {
                let key = tab.read(cx).key(cx);
                self.hub.update(cx, |hub, cx| hub.refresh_catalog(&key, cx));
            }
            Some(WorkTab::Sessions(tab)) => tab.update(cx, |tab, cx| tab.reload(window, cx)),
            Some(WorkTab::Analyze(_)) | None => {}
        }
    }

    fn navigator_target(&self, cx: &App) -> Option<(ConnectionId, String)> {
        let node: NodeRef = self.navigator.read(cx).selected_node(cx)?;
        Some((node.connection(), node.database()))
    }

    pub(super) fn scoped_target(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(ConnectionId, String)> {
        let navigating = self.navigator.read(cx).is_focused(window, cx);
        navigating
            .then(|| self.navigator_target(cx))
            .flatten()
            .or_else(|| self.current(cx))
    }

    fn first_run(&self, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        let (new, url, import) = (self.hub.clone(), self.hub.clone(), self.hub.clone());
        div()
            .flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(size::GAP)
            .child(
                Button::new("first-new")
                    .primary()
                    .icon(IconName::Plus)
                    .label(strings.new_connection())
                    .on_click(move |_, window, cx| {
                        open_connection_dialog(new.clone(), None, window, cx)
                    }),
            )
            .child(
                Button::new("first-url")
                    .icon(IconName::Link)
                    .label(strings.paste_url())
                    .on_click(move |_, window, cx| open_url_dialog(url.clone(), window, cx)),
            )
            .child(
                Button::new("first-import")
                    .icon(IconName::Download)
                    .label(strings.import_short())
                    .on_click(move |_, window, cx| open_import_dialog(import.clone(), window, cx)),
            )
            .into_any_element()
    }

    fn tab_strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let hub = self.hub.read(cx);
        let open: Vec<_> = self.tabs.iter().filter_map(|tab| tab.table(cx)).collect();
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .map(|tab| tab.header(hub, &open, cx))
            .collect();
        let shell = cx.entity();
        let select = shell.clone();
        let close = shell.clone();
        let menu = shell.clone();
        TabStrip::new("work-tabs")
            .tabs(tabs)
            .selected((!self.tabs.is_empty()).then_some(self.active))
            .on_select(move |index, window, cx| {
                select.update(cx, |shell, cx| shell.activate(index, window, cx))
            })
            .on_close(move |index, window, cx| {
                close.update(cx, |shell, cx| shell.close_tab(index, window, cx))
            })
            .menu(move |index, items: Menu, _, cx| {
                let reopening = menu.clone();
                let items = if menu.read(cx).closed.is_empty() {
                    items
                } else {
                    items.separator().item(
                        MenuItem::new(tr(cx).reopen_closed_tab())
                            .shortcut("Ctrl+Shift+T")
                            .on_select(move |window, cx| {
                                reopening.update(cx, |shell, cx| shell.reopen_tab(window, cx))
                            }),
                    )
                };
                let Some(script) = menu.read(cx).tabs.get(index).and_then(|tab| tab.script(cx))
                else {
                    return items;
                };
                let strings = tr(cx);
                let [renaming, saving, deleting] = std::array::from_fn(|_| menu.clone());
                items
                    .separator()
                    .item(
                        MenuItem::new(strings.rename_script())
                            .shortcut("F2")
                            .on_select(move |window, cx| {
                                renaming
                                    .update(cx, |shell, cx| shell.rename_script(script, window, cx))
                            }),
                    )
                    .item(
                        MenuItem::new(strings.save_script_as())
                            .shortcut("Ctrl+Shift+S")
                            .on_select(move |window, cx| {
                                saving.update(cx, |shell, cx| {
                                    shell.save_script_as(script, window, cx)
                                })
                            }),
                    )
                    .item(
                        MenuItem::new(strings.delete_script()).on_select(move |window, cx| {
                            deleting.update(cx, |shell, cx| shell.delete_script(script, window, cx))
                        }),
                    )
            })
    }
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let key = self.current_key(cx);
        let body = match self.tabs.get(self.active) {
            Some(WorkTab::Sql(tab)) => tab.clone().into_any_element(),
            Some(WorkTab::Table(tab)) => tab.clone().into_any_element(),
            Some(WorkTab::Analyze(tab)) => tab.clone().into_any_element(),
            Some(WorkTab::Sessions(tab)) => tab.clone().into_any_element(),
            None if self.hub.read(cx).profiles().is_empty() => self.first_run(cx),
            None => div().into_any_element(),
        };
        let caret = match self.tabs.get(self.active) {
            Some(WorkTab::Sql(tab)) => Some(tab.read(cx).caret()),
            _ => None,
        };
        let engine = key
            .as_ref()
            .map(|key| self.hub.read(cx).engine(key.connection))
            .unwrap_or_default();
        let database = self
            .tabs
            .get(self.active)
            .map(|tab| tab.place(engine, cx))
            .unwrap_or_default();
        let entity = cx.entity();
        let status = self.shows_status_bar(key.as_ref(), cx).then(|| {
            status_bar(
                &self.hub,
                key.clone(),
                database,
                caret,
                self.tabs.get(self.active).and_then(|tab| tab.totals(cx)),
                &entity,
                cx,
            )
        });
        div()
            .key_context(keymap::WORKBENCH)
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .on_action(cx.listener(|shell, _: &keymap::NewConnection, window, cx| {
                open_connection_dialog(shell.hub.clone(), None, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::NewScript, window, cx| {
                match shell.scoped_target(window, cx) {
                    Some((connection, database)) => {
                        shell.new_script(connection, database, String::new(), window, cx)
                    }
                    None => open_connection_dialog(shell.hub.clone(), None, window, cx),
                }
            }))
            .on_action(cx.listener(|shell, _: &keymap::RecentScript, window, cx| {
                let target = shell.scoped_target(window, cx);
                shell.recent_script(target, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::ScriptPicker, window, cx| {
                if let Some((connection, database)) = shell.scoped_target(window, cx) {
                    pickers::scripts(&shell.hub, connection, database, window, cx)
                }
            }))
            .on_action(cx.listener(|shell, _: &keymap::FindObject, window, cx| {
                if let Some((connection, database)) = shell.scoped_target(window, cx) {
                    pickers::objects(&shell.hub, connection, database, window, cx)
                }
            }))
            .on_action(cx.listener(|shell, _: &keymap::OpenObject, window, cx| {
                shell.open_object(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::CloseTab, window, cx| {
                shell.close_tab(shell.active, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::NextTab, window, cx| {
                shell.step_tab(true, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::PreviousTab, window, cx| {
                shell.step_tab(false, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::ShowHistory, window, cx| {
                shell.open_history(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::RunStatement, window, cx| {
                shell.run_sql(RunScope::Current, Placement::Reuse, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::RunInNewTab, window, cx| {
                shell.run_sql(RunScope::Current, Placement::NewTab, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::RunScript, window, cx| {
                shell.run_sql(RunScope::Script, Placement::Script, window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::CancelRun, _, cx| {
                match shell.tabs.get(shell.active) {
                    Some(tab) if tab.is_busy(cx) => tab.cancel(cx),
                    _ => cx.propagate(),
                }
            }))
            .on_action(cx.listener(|shell, _: &keymap::SaveChanges, window, cx| {
                match shell.tabs.get(shell.active) {
                    Some(WorkTab::Table(tab)) => tab.update(cx, |tab, cx| tab.save(window, cx)),
                    Some(WorkTab::Sql(tab)) => tab.update(cx, |tab, cx| tab.save(window, cx)),
                    Some(WorkTab::Analyze(_) | WorkTab::Sessions(_)) | None => {}
                }
            }))
            .on_action(
                cx.listener(|shell, _: &keymap::ExplainStatement, window, cx| {
                    if let Some(WorkTab::Sql(tab)) = shell.tabs.get(shell.active) {
                        tab.update(cx, |tab, cx| tab.explain(window, cx))
                    }
                }),
            )
            .on_action(
                cx.listener(|shell, _: &keymap::ReopenTab, window, cx| {
                    shell.reopen_tab(window, cx)
                }),
            )
            .on_action(cx.listener(|shell, _: &keymap::OpenFile, window, cx| {
                shell.open_sql_file_dialog(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &keymap::SaveAs, window, cx| {
                if let Some(script) = shell.active_script(cx) {
                    shell.save_script_as(script, window, cx)
                }
            }))
            .on_action(cx.listener(|shell, _: &keymap::RenameScript, window, cx| {
                if let Some(script) = shell.active_script(cx) {
                    shell.rename_script(script, window, cx)
                }
            }))
            .on_action(
                cx.listener(|shell, _: &keymap::DiscardChanges, window, cx| {
                    if let Some(WorkTab::Table(tab)) = shell.tabs.get(shell.active) {
                        tab.update(cx, |tab, cx| tab.discard(window, cx))
                    }
                }),
            )
            .on_action(
                cx.listener(|shell, _: &keymap::Refresh, window, cx| shell.refresh(window, cx)),
            )
            .on_action(cx.listener(|shell, _: &keymap::ToggleResults, window, cx| {
                if let Some(WorkTab::Sql(tab)) = shell.tabs.get(shell.active) {
                    tab.update(cx, |tab, cx| tab.toggle_results(window, cx))
                }
            }))
            .on_action(
                cx.listener(|shell, _: &keymap::CommitTransaction, window, cx| {
                    shell.transaction(TransactionOp::Commit, window, cx)
                }),
            )
            .on_action(
                cx.listener(|shell, _: &keymap::RollbackTransaction, window, cx| {
                    shell.transaction(TransactionOp::Rollback, window, cx)
                }),
            )
            .on_action(cx.listener(|shell, _: &keymap::OpenSettings, window, cx| {
                shell.open_settings(window, cx)
            }))
            .on_action(
                cx.listener(|_, _: &keymap::Quit, window, cx| window.request_window_close(cx)),
            )
            .child(self.title_bar(key.clone(), window, cx))
            .child(div().flex_1().min_h_0().child(self.body_split(body, cx)))
            .children(status)
    }
}
