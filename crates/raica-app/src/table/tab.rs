use std::time::{Duration, Instant};

use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task,
    WeakEntity, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    Cell, CommitMode, ConnectionId, CsvImport, Engine, Error, Failure, Feature, Outcome,
    PageRequest, QueryLanguage, Refusal, Result, ResultSet, RowChange, RowsDone, SAFE_RUN_HOLD,
    ServerMessages, Sort, TableKind, TableRef, TableStructure, Totals, UndoId, Verdict, Work,
    sql::{
        TemplateKind, change_statement, full_query, insert_head, key_filter, narrow_filter,
        stable_order, value_filter,
    },
};
use raica_ui::{
    Breadcrumb, Button, IconName, InputEvent, InputState, MenuItem, Segmented, Separator, Spinner,
    TextField, Toast, Toolbar, WindowExt as _,
    theme::{self, Surface, Theme, Tone, size},
};

use crate::{
    connections::{ConnectionHub, SessionKey, Target},
    dialogs::{self, Confirmation},
    export::{self, Format},
    grid::{DataGrid, EditAccess, GridEvent, Lock, Narrowing, Place, Shown},
    i18n::{self, Message, Strings, tr},
    keymap, safe_run,
    server_messages::server_messages,
    table::{
        import,
        properties::{Properties, general},
    },
};

pub fn rows_per_load(cx: &App) -> usize {
    theme::settings(cx).grid.rows_per_load as usize
}
const FETCH_ALL_LIMIT: u64 = 100_000;
const PROGRESS: Duration = Duration::from_millis(200);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reload {
    FromTop,
    InPlace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableView {
    Properties,
    #[default]
    Data,
}

pub enum TableTabEvent {
    Open {
        database: String,
        table: TableRef,
        kind: TableKind,
        filter: String,
    },
    ViewChanged(TableView),
    Changed,
    Generate(Option<TemplateKind>),
}

#[derive(Clone)]
struct Location {
    table: TableRef,
    kind: TableKind,
    filter: String,
    sort: Vec<Sort>,
    spot: Option<Spot>,
}

#[derive(Clone)]
struct Spot {
    rows: u64,
    place: Place,
}

pub struct TableTab {
    hub: Entity<ConnectionHub>,
    pub connection: ConnectionId,
    pub database: String,
    pub table: TableRef,
    pub kind: TableKind,
    view: TableView,
    filter: Entity<InputState>,
    applied_filter: Option<String>,
    filter_history: Vec<String>,
    sort: Vec<Sort>,
    grid: Entity<DataGrid>,
    properties: Entity<Properties>,
    structure: Option<TableStructure>,
    loading: Option<Task<()>>,
    saving: bool,
    rehearsing: bool,
    importing: Option<RowsDone>,
    replacing: bool,
    loaded: bool,
    has_more: bool,
    elapsed_ms: u64,
    total: Option<u64>,
    fetch_size: Entity<InputState>,
    default_fetch: usize,
    error: Option<Message>,
    notice: Option<Message>,
    messages: ServerMessages,
    back: Vec<Location>,
    forward: Vec<Location>,
    returning: Option<Spot>,
    pending_export: Option<Format>,
    pending_import: bool,
    pending_last: bool,
    read_only: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TableTabEvent> for TableTab {}

fn file_name(import: &CsvImport) -> String {
    import
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn import_failure(error: &Error, strings: &dyn Strings) -> String {
    let detail = strings.error(error);
    let unknown =
        error.lost_connection() || matches!(error, Error::Refused(Refusal::CommitUnknown));
    if unknown {
        strings.csv_unknown(&detail)
    } else {
        strings.csv_failed(&detail)
    }
}

fn filter_placeholder(strings: &dyn Strings, language: QueryLanguage) -> &'static str {
    match language {
        QueryLanguage::Json => strings.json_filter_placeholder(),
        QueryLanguage::Sql | QueryLanguage::Commands => strings.where_placeholder(),
    }
}

fn save_failure(error: &Error, strings: &dyn Strings) -> String {
    let detail = strings.error(error);
    if error.lost_connection() {
        strings.save_connection_lost(&detail)
    } else {
        strings.save_rejected(&detail)
    }
}

impl TableTab {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hub: Entity<ConnectionHub>,
        connection: ConnectionId,
        database: String,
        table: TableRef,
        kind: TableKind,
        filter: String,
        view: TableView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = hub.read(cx).engine(connection).capabilities().language;
        let initial = if language == QueryLanguage::Commands {
            String::new()
        } else {
            filter
        };
        let applied_filter = Some(initial.trim().to_string()).filter(|filter| !filter.is_empty());
        let placeholder = filter_placeholder(tr(cx), language);
        let filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial)
        });
        let default_fetch = rows_per_load(cx);
        let fetch_size =
            cx.new(|cx| InputState::new(window, cx).default_value(default_fetch.to_string()));
        let grid = cx.new(|cx| DataGrid::new(window, cx));
        grid.update(cx, |grid, _| {
            grid.language = language;
            grid.narrowing = match language {
                QueryLanguage::Commands => Narrowing::Off,
                QueryLanguage::Sql | QueryLanguage::Json => Narrowing::Table,
            };
        });
        let properties = cx.new(|cx| Properties::new(window, cx));
        let subscriptions = vec![
            i18n::follow(window, cx, |tab: &mut Self, window, cx| {
                let placeholder =
                    filter_placeholder(tr(cx), tab.engine(cx).capabilities().language);
                tab.filter.update(cx, |filter, cx| {
                    filter.set_placeholder(placeholder, window, cx)
                });
                tab.properties.update(cx, |properties, cx| {
                    properties.show(tab.structure.clone(), cx)
                });
            }),
            cx.observe(&hub, |tab, _, cx| tab.follow_read_only(cx)),
            cx.observe_global_in::<Theme>(window, Self::follow_rows_per_load),
            cx.subscribe_in(&filter, window, |tab, _, event, window, cx| {
                let cleared = matches!(event, InputEvent::Change)
                    && tab.applied_filter.is_some()
                    && tab.filter.read(cx).value().trim().is_empty();
                if cleared || matches!(event, InputEvent::PressEnter { .. }) {
                    tab.reload(window, cx);
                }
            }),
            cx.subscribe_in(&grid, window, |tab, _, event, window, cx| {
                tab.on_grid(event, window, cx)
            }),
        ];
        Self {
            hub,
            connection,
            database,
            table,
            kind,
            view,
            filter,
            applied_filter,
            filter_history: Vec::new(),
            sort: Vec::new(),
            grid,
            properties,
            structure: None,
            loading: None,
            saving: false,
            rehearsing: false,
            importing: None,
            replacing: false,
            loaded: false,
            has_more: false,
            elapsed_ms: 0,
            total: None,
            fetch_size,
            default_fetch,
            error: None,
            notice: None,
            messages: ServerMessages::default(),
            back: Vec::new(),
            forward: Vec::new(),
            returning: None,
            pending_export: None,
            pending_import: false,
            pending_last: false,
            read_only: false,
            _subscriptions: subscriptions,
        }
    }

    fn on_grid(&mut self, event: &GridEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            GridEvent::SortRequested(sort) => {
                let sort = sort.clone();
                self.guard_discard(window, cx, move |tab, window, cx| {
                    tab.sort = sort.clone();
                    tab.load(Reload::FromTop, window, cx);
                });
            }
            GridEvent::FilterRequested {
                column,
                cell,
                operator,
            } => {
                if self.engine(cx).capabilities().language != QueryLanguage::Sql {
                    return;
                }
                let Some(clause) = value_filter(self.engine(cx).dialect(), column, cell, *operator)
                else {
                    return;
                };
                self.guard_discard(window, cx, move |tab, window, cx| {
                    let filter = narrow_filter(&tab.filter_text(cx), &clause);
                    tab.filter
                        .update(cx, |input, cx| input.set_value(filter.clone(), window, cx));
                    tab.apply_filter(Some(filter));
                    tab.load(Reload::FromTop, window, cx);
                });
            }
            GridEvent::Follow {
                row,
                column,
                new_tab,
            } => self.follow(*row, column, *new_tab, window, cx),
            GridEvent::Referencing { row, index } => self.referencing(*row, *index, window, cx),
            GridEvent::Changed => {
                self.notice = None;
                cx.emit(TableTabEvent::Changed);
                cx.notify();
            }
            GridEvent::Selected => cx.notify(),
            GridEvent::ReachedEnd => {
                if self.has_more
                    && self.loading.is_none()
                    && self.error.is_none()
                    && !self.grid.read(cx).has_inserts(cx)
                {
                    self.load_more(self.fetch_limit(cx), window, cx);
                }
            }
            GridEvent::Notice(notice) => {
                self.notice = Some(notice.clone());
                cx.notify();
            }
            GridEvent::Export(format) => self.export(*format, window, cx),
            GridEvent::Generate(template) => cx.emit(TableTabEvent::Generate(*template)),
            GridEvent::Refresh => self.reload(window, cx),
        }
    }

    pub fn key(&self, cx: &App) -> SessionKey {
        self.hub.read(cx).key(self.connection, &self.database)
    }

    pub fn filter_text(&self, cx: &App) -> String {
        self.filter.read(cx).value().to_string()
    }

    pub fn totals<'a>(&self, cx: &'a App) -> Option<&'a Totals> {
        match self.view {
            TableView::Data => self.grid.read(cx).totals(),
            TableView::Properties => None,
        }
    }

    pub fn pending(&self, cx: &App) -> usize {
        self.grid.read(cx).pending(cx)
    }

    pub fn commit_edit(&mut self, cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| grid.commit_edit(cx));
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded && self.loading.is_none() {
            self.load(Reload::FromTop, window, cx);
        }
        if self.view == TableView::Data {
            self.grid.update(cx, |grid, cx| grid.focus(window, cx));
        }
    }

    pub fn set_view(&mut self, view: TableView, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.view = view;
        if view == TableView::Data {
            self.grid.update(cx, |grid, cx| grid.focus(window, cx));
        }
        cx.emit(TableTabEvent::ViewChanged(view));
        cx.notify();
    }

    pub fn export_data(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        self.view = TableView::Data;
        if self.loaded && self.loading.is_none() {
            self.export(format, window, cx);
        } else {
            self.pending_export = Some(format);
        }
    }

    pub fn import_csv(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view = TableView::Data;
        if self.loaded && self.loading.is_none() {
            self.choose_import(window, cx);
        } else {
            self.pending_import = true;
        }
    }

    fn engine(&self, cx: &App) -> Engine {
        self.hub.read(cx).engine(self.connection)
    }

    fn is_read_only(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        hub.is_read_only(&hub.key(self.connection, &self.database))
    }

    fn follow_read_only(&mut self, cx: &mut Context<Self>) {
        let read_only = self.is_read_only(cx);
        if read_only != self.read_only && self.loaded {
            let columns = self.grid.read(cx).snapshot(cx).columns;
            let access = self.access(&columns, cx);
            self.grid.update(cx, |grid, cx| grid.set_access(access, cx));
        }
        self.read_only = read_only;
        cx.notify();
    }

    fn access(&self, columns: &[raica_domain::Column], cx: &App) -> EditAccess {
        if self.is_read_only(cx) {
            return EditAccess::locked(Lock::ReadOnlyConnection);
        }
        if self.kind != TableKind::Table {
            return EditAccess::locked(Lock::View);
        }
        if !self.engine(cx).capabilities().allows(Feature::Editing) {
            return EditAccess::locked(Lock::Engine);
        }
        let keys = self
            .structure
            .as_ref()
            .map(TableStructure::primary_key)
            .unwrap_or_default();
        EditAccess::new(keys.is_empty().then_some(Lock::NoPrimaryKey)).guarding(
            self.engine(cx),
            columns,
            &keys,
        )
    }

    fn guard_discard(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        proceed: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.saving {
            self.notice = Some(Message::text(|strings| strings.still_saving()));
            return cx.notify();
        }
        self.commit_edit(cx);
        let pending = self.pending(cx);
        if pending == 0 {
            return proceed(self, window, cx);
        }
        let tab = cx.entity();
        let strings = tr(cx);
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.discard_title().into(),
                message: strings.discard_message(pending as u64).into(),
                statements: Vec::new(),
                ok_text: strings.discard_changes().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.grid.update(cx, |grid, cx| grid.discard(cx));
                    proceed(tab, window, cx);
                })
            },
        );
    }

    fn apply_filter(&mut self, filter: Option<String>) {
        if let Some(filter) = &filter {
            self.filter_history.retain(|known| known != filter);
            self.filter_history.insert(0, filter.clone());
            self.filter_history.truncate(20);
        }
        self.applied_filter = filter;
    }

    fn set_filter_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.filter_text(cx) != text {
            self.filter
                .update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.filter_text(cx);
        self.commit_edit(cx);
        if self.saving || self.pending(cx) > 0 {
            let applied = self.applied_filter.clone().unwrap_or_default();
            self.set_filter_text(applied, window, cx);
        }
        self.guard_discard(window, cx, move |tab, window, cx| {
            tab.set_filter_text(wanted.clone(), window, cx);
            let filter = Some(wanted.trim().to_string()).filter(|filter| !filter.is_empty());
            let reload = if filter == tab.applied_filter && tab.loaded {
                Reload::InPlace
            } else {
                Reload::FromTop
            };
            tab.apply_filter(filter);
            tab.load(reload, window, cx);
        });
    }

    fn clear_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.guard_discard(window, cx, |tab, window, cx| {
            tab.sort.clear();
            tab.filter
                .update(cx, |input, cx| input.set_value("", window, cx));
            tab.apply_filter(None);
            tab.load(Reload::FromTop, window, cx);
        });
    }

    fn sync_freeze(&mut self, cx: &mut Context<Self>) {
        let frozen = self.saving || self.replacing;
        self.grid.update(cx, |grid, cx| grid.freeze(frozen, cx));
    }

    pub fn transaction_ended(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        if self.loaded && self.pending(cx) == 0 {
            self.load(Reload::InPlace, window, cx);
        }
    }

    fn key_columns(&self) -> Vec<String> {
        self.structure
            .as_ref()
            .map(|structure| {
                structure
                    .primary_key()
                    .into_iter()
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn request(&self, offset: u64, limit: u64) -> PageRequest {
        PageRequest {
            table: self.table.clone(),
            filter: self.applied_filter.clone(),
            sort: self.sort.clone(),
            offset,
            limit,
        }
    }

    fn follow_rows_per_load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = rows_per_load(cx);
        if chosen != self.default_fetch {
            self.default_fetch = chosen;
            self.fetch_size.update(cx, |input, cx| {
                input.set_value(chosen.to_string(), window, cx)
            });
        }
    }

    fn fetch_limit(&self, cx: &App) -> u64 {
        self.fetch_size
            .read(cx)
            .value()
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|size| *size > 0)
            .map_or(self.default_fetch as u64, |size| size.min(FETCH_ALL_LIMIT))
    }

    fn load(&mut self, reload: Reload, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let returning = self.returning.take();
        let loaded_rows = self.grid.read(cx).row_count(cx) as u64;
        let wanted = match (reload, &returning) {
            (Reload::InPlace, _) => loaded_rows,
            (Reload::FromTop, Some(spot)) => spot.rows,
            (Reload::FromTop, None) => 0,
        };
        let limit = wanted.max(self.fetch_limit(cx));
        let mut request = self.request(0, limit);
        self.replacing = true;
        self.sync_freeze(cx);
        let table = self.table.clone();
        let known = self.structure.clone().filter(|_| reload == Reload::InPlace);
        self.error = None;
        self.notice = None;
        self.messages = ServerMessages::default();
        self.total = None;
        self.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let loaded = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move {
                        let structure = match known {
                            Some(structure) => structure,
                            None => session.structure(&table).await?,
                        };
                        request.sort = stable_order(&request.sort, &structure.primary_key());
                        let page = session.fetch_page(&request).await;
                        Ok::<_, Error>((structure, page))
                    })
                    .await
            }
            .await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update_in(cx, |tab, window, cx| {
                tab.loading = None;
                tab.replacing = false;
                tab.sync_freeze(cx);
                tab.elapsed_ms = elapsed;
                tab.hub.update(cx, |_, cx| cx.notify());
                match loaded {
                    Ok((structure, Ok(page))) => {
                        tab.describe(structure, cx);
                        tab.present(reload, page, returning, window, cx);
                    }
                    Ok((structure, Err(error))) => {
                        tab.describe(structure, cx);
                        tab.fail(reload, error, cx);
                    }
                    Err(error) => tab.fail(reload, error, cx),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn describe(&mut self, structure: TableStructure, cx: &mut Context<Self>) {
        let referencing = structure
            .references
            .iter()
            .map(|reference| {
                SharedString::from(format!(
                    "{} ({})",
                    reference.table.name,
                    reference.key.columns.join(", ")
                ))
            })
            .collect();
        self.structure = Some(structure.clone());
        self.properties
            .update(cx, |properties, cx| properties.show(Some(structure), cx));
        let engine = self.engine(cx);
        let target = (engine.capabilities().language == QueryLanguage::Sql)
            .then(|| (engine, self.table.clone()));
        self.grid.update(cx, |grid, _| {
            grid.referencing = referencing;
            grid.insert_target = target;
        });
    }

    fn fail(&mut self, reload: Reload, error: Error, cx: &mut Context<Self>) {
        self.pending_export = None;
        self.pending_import = false;
        self.pending_last = false;
        if reload == Reload::FromTop {
            self.loaded = false;
            self.has_more = false;
            self.grid.update(cx, |grid, cx| grid.clear_rows(cx));
        }
        self.error = Some(Message::error(error));
    }

    fn present(
        &mut self,
        reload: Reload,
        page: ResultSet,
        returning: Option<Spot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.loaded = true;
        self.has_more = page.truncated;
        self.read_only = self.is_read_only(cx);
        let access = self.access(&page.columns, cx);
        let keys = self.key_columns();
        let implicit_sort = self.sort.is_empty();
        let sort = if implicit_sort {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            stable_order(&[], &keys)
        } else {
            self.sort.clone()
        };
        let links = self
            .structure
            .iter()
            .flat_map(|structure| &structure.foreign_keys)
            .flat_map(|key| key.columns.iter().cloned())
            .collect();
        let shown = Shown {
            result: page,
            sort,
            implicit_sort,
            access,
            keys: keys.into_iter().collect(),
            links,
        };
        self.grid.update(cx, |grid, cx| match reload {
            Reload::InPlace => grid.refresh(shown, cx),
            Reload::FromTop => {
                grid.show(shown, cx);
                match &returning {
                    Some(spot) => grid.return_to(&spot.place, cx),
                    None => grid.select_first(cx),
                }
            }
        });
        if let Some(format) = self.pending_export.take() {
            self.export(format, window, cx);
        }
        if std::mem::take(&mut self.pending_import) {
            self.choose_import(window, cx);
        }
        if std::mem::take(&mut self.pending_last) {
            self.grid.update(cx, |grid, cx| grid.select_last(cx));
        }
    }

    fn load_more(&mut self, amount: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading.is_some() || !self.has_more {
            return;
        }
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let mut request = self.request(self.grid.read(cx).row_count(cx) as u64, amount);
        let keys = self.key_columns();
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        request.sort = stable_order(&request.sort, &keys);
        self.error = None;
        self.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let loaded = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move { session.fetch_page(&request).await })
                    .await
            }
            .await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update(cx, |tab, cx| {
                tab.loading = None;
                tab.elapsed_ms = elapsed;
                match loaded {
                    Ok(page) => {
                        tab.has_more = page.truncated;
                        let has_more = tab.has_more;
                        let last = std::mem::take(&mut tab.pending_last);
                        tab.grid.update(cx, |grid, cx| {
                            grid.append(page.rows, has_more, cx);
                            if last {
                                grid.select_last(cx);
                            }
                        });
                    }
                    Err(error) => tab.error = Some(Message::error(error)),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn fetch_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_more {
            self.pending_last = true;
            self.load_more(FETCH_ALL_LIMIT, window, cx);
        } else {
            self.grid.update(cx, |grid, cx| grid.select_last(cx));
        }
    }

    fn count_total(&mut self, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let request = self.request(0, 0);
        let requested = (self.table.clone(), self.applied_filter.clone());
        cx.spawn(async move |this, cx| {
            let counted = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move { session.count_rows(&request).await })
                    .await
            }
            .await;
            this.update(cx, |tab, cx| {
                if (tab.table.clone(), tab.applied_filter.clone()) != requested {
                    return;
                }
                match counted {
                    Ok(total) => tab.total = Some(total),
                    Err(error) => tab.error = Some(Message::error(error)),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn is_busy(&self) -> bool {
        self.loading.is_some() || self.is_writing_stoppable()
    }

    fn is_writing_stoppable(&self) -> bool {
        self.rehearsing || self.importing.is_some()
    }

    fn stop_writing(&mut self, cx: &mut Context<Self>) {
        let key = self.key(cx);
        self.hub.update(cx, |hub, cx| match hub.opened(&key) {
            Some(session) => {
                cx.background_executor()
                    .spawn(async move { session.cancel().await.ok() })
                    .detach();
            }
            None => hub.cancel_connecting(&key, cx),
        });
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.is_writing_stoppable() {
            return self.stop_writing(cx);
        }
        if self.loading.is_none() {
            return cx.propagate();
        }
        let key = self.key(cx);
        self.hub.update(cx, |hub, cx| match hub.opened(&key) {
            Some(session) => {
                cx.background_executor()
                    .spawn(async move { session.cancel().await.ok() })
                    .detach();
            }
            None => hub.cancel_connecting(&key, cx),
        });
        self.loading = None;
        self.replacing = false;
        self.sync_freeze(cx);
        self.pending_export = None;
        self.pending_import = false;
        self.pending_last = false;
        self.notice = Some(Message::text(|strings| strings.cancelled()));
        cx.notify();
    }

    fn changes(&self, cx: &App) -> Vec<RowChange> {
        self.grid.read(cx).row_changes(&self.key_columns(), cx)
    }

    fn statements(&self, changes: &[RowChange], cx: &App) -> Vec<String> {
        let engine = self.engine(cx);
        changes
            .iter()
            .map(|change| change_statement(engine.dialect(), &self.table, change))
            .collect()
    }

    fn preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        let changes = self.changes(cx);
        if changes.is_empty() {
            self.notice = Some(Message::text(|strings| strings.no_changes()));
            return cx.notify();
        }
        let statements = self.statements(&changes, cx);
        dialogs::show_sql(tr(cx).sql_preview_title(), statements, window, cx);
    }

    pub fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            self.notice = Some(Message::text(|strings| strings.still_saving()));
            return cx.notify();
        }
        self.grid.update(cx, |grid, cx| {
            grid.discard(cx);
            grid.focus(window, cx);
        });
        self.error = None;
        self.messages = ServerMessages::default();
        cx.notify();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.commit_edit(cx);
        let changes = self.changes(cx);
        if changes.is_empty() {
            self.notice = Some(Message::text(|strings| strings.no_changes()));
            return cx.notify();
        }
        let Some(target) = self.hub.read(cx).profile(self.connection).map(Target::from) else {
            return;
        };
        let key = self.key(cx);
        if self.hub.read(cx).commit_mode(&key) == CommitMode::Safe {
            return self.rehearse(target, changes, window, cx);
        }
        if !target.environment.policy().confirm_data_save {
            return self.apply(changes, false, window, cx);
        }
        let entity = cx.entity();
        let strings = tr(cx);
        let table = format!("{}.{}", self.table.schema, self.table.name);
        let environment = target.environment.label().to_uppercase();
        dialogs::confirm(
            Confirmation {
                title: strings.save_guarded_title(&environment).into(),
                message: strings
                    .save_guarded_message(changes.len() as u64, &table)
                    .into(),
                statements: self.statements(&changes, cx),
                ok_text: strings.save_to(&environment).into(),
                danger: true,
                target: Some(target),
            },
            window,
            cx,
            move |window, cx| {
                entity.update(cx, |tab, cx| {
                    tab.apply(changes.clone(), false, window, cx);
                })
            },
        );
    }

    fn start_saving(&mut self, cx: &mut Context<Self>) {
        self.saving = true;
        self.sync_freeze(cx);
        self.error = None;
        self.notice = None;
        self.messages = ServerMessages::default();
        cx.notify();
    }

    fn record_save(
        &mut self,
        statements: &[String],
        elapsed: u64,
        failure: Option<String>,
        undo: Option<UndoId>,
        cx: &mut Context<Self>,
    ) {
        let entries = match undo {
            Some(_) => vec![statements.join(";\n")],
            None => statements.to_vec(),
        };
        self.hub.update(cx, |hub, cx| {
            for statement in entries {
                hub.record(
                    self.connection,
                    statement,
                    elapsed,
                    failure.clone(),
                    undo,
                    cx,
                );
            }
            cx.notify();
        });
    }

    fn saved(
        &mut self,
        statements: &[String],
        elapsed: u64,
        applied: std::result::Result<(u64, ServerMessages), Failure>,
        undo: Option<UndoId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        let failure = applied
            .as_ref()
            .err()
            .map(|failure| failure.error.to_string());
        self.record_save(statements, elapsed, failure, undo, cx);
        match applied {
            Ok((rows, messages)) => {
                let strings = tr(cx);
                window.toast(Toast::success(strings.rows_saved(rows)), cx);
                self.grid.update(cx, |grid, cx| grid.discard(cx));
                self.load(Reload::InPlace, window, cx);
                self.messages = messages;
            }
            Err(Failure { error, messages }) => {
                self.messages = messages;
                self.error = Some(Message::new(move |strings| save_failure(&error, strings)));
            }
        }
        self.sync_freeze(cx);
        cx.notify();
    }

    fn apply(
        &mut self,
        changes: Vec<RowChange>,
        irreversible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let statements = self.statements(&changes, cx);
        let table = self.table.clone();
        self.start_saving(cx);
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let applied = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move {
                        session
                            .apply_reporting(&table, &changes, irreversible)
                            .await
                    })
                    .await
            }
            .await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update_in(cx, |tab, window, cx| {
                tab.saved(&statements, elapsed, applied, None, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn rehearse(
        &mut self,
        target: Target,
        changes: Vec<RowChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let statements = self.statements(&changes, cx);
        let engine = self.hub.read(cx).engine(self.connection);
        let work = Work::Changes {
            table: self.table.clone(),
            changes: changes.clone(),
        };
        let journal = safe_run::Journal {
            store: self.hub.read(cx).services().undo.clone(),
            connection: self.connection,
            database: self.database.clone(),
            statement: statements.join(";\n"),
        };
        self.start_saving(cx);
        self.rehearsing = true;
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let opened = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move {
                        session
                            .safe_run_reporting(None, work, 0, SAFE_RUN_HOLD)
                            .await
                    })
                    .await
            }
            .await;
            this.update(cx, |tab, cx| {
                tab.rehearsing = false;
                cx.notify();
            })
            .ok();
            let run = match opened {
                Ok(run) => run,
                Err(failure) => {
                    let elapsed = started.elapsed().as_millis() as u64;
                    this.update_in(cx, |tab, window, cx| match failure {
                        Failure {
                            error: Error::Refused(Refusal::NotTransactional(table)),
                            ..
                        } => {
                            tab.saving = false;
                            tab.sync_freeze(cx);
                            tab.confirm_irreversible(target, table, changes, window, cx);
                        }
                        failure => tab.saved(&statements, elapsed, Err(failure), None, window, cx),
                    })
                    .ok();
                    return;
                }
            };
            let rows = run
                .report()
                .executions
                .iter()
                .map(|execution| match execution.outcome {
                    Outcome::Affected(rows) => rows,
                    Outcome::Rows(_) => 0,
                })
                .sum();
            let shown = statements.clone();
            let safe_run::Decision { verdict, undo } =
                safe_run::decide(target, engine, shown, run.clone(), Some(journal), cx).await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update_in(cx, |tab, window, cx| match verdict {
                Ok(Verdict::Committed) => {
                    let saved = Ok((rows, ServerMessages::default()));
                    tab.saved(&statements, elapsed, saved, undo, window, cx)
                }
                Ok(verdict) => {
                    tab.saving = false;
                    let rolled_back = Some(Error::RolledBack.to_string());
                    tab.record_save(&statements, elapsed, rolled_back, None, cx);
                    tab.notice = Some(safe_run::announce(verdict, window, cx));
                    tab.sync_freeze(cx);
                    cx.notify();
                }
                Err(error) => tab.saved(&statements, elapsed, Err(error.into()), undo, window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn confirm_irreversible(
        &mut self,
        target: Target,
        table: String,
        changes: Vec<RowChange>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let strings = tr(cx);
        let message = [
            strings.refusal(&Refusal::NotTransactional(table)),
            strings.irreversible_message().to_string(),
        ]
        .join("\n");
        let entity = cx.entity();
        dialogs::confirm(
            Confirmation {
                title: strings.irreversible_title().into(),
                message: message.into(),
                statements: self.statements(&changes, cx),
                ok_text: strings.run_irreversible().into(),
                danger: true,
                target: Some(target),
            },
            window,
            cx,
            move |window, cx| {
                entity.update(cx, |tab, cx| {
                    tab.apply(changes.clone(), true, window, cx);
                })
            },
        );
    }

    fn choose_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.kind != TableKind::Table
            || self.is_read_only(cx)
            || !self.engine(cx).capabilities().allows(Feature::Import)
        {
            return;
        }
        self.guard_discard(window, cx, |tab, window, cx| {
            let Some(target) = tab.hub.read(cx).profile(tab.connection).map(Target::from) else {
                return;
            };
            let grid = tab.grid.read(cx);
            let access = grid.access(cx);
            let columns = grid
                .snapshot(cx)
                .columns
                .into_iter()
                .enumerate()
                .filter(|(index, _)| access.cell(true, *index).is_none())
                .map(|(_, column)| column.name)
                .collect();
            let entity = cx.entity();
            import::open(
                target,
                tab.table.clone(),
                columns,
                window,
                cx,
                move |import, window, cx| {
                    entity.update(cx, |tab, cx| tab.confirm_import(import, window, cx));
                },
            );
        });
    }

    fn import_statement(&self, import: &CsvImport, cx: &App) -> String {
        let columns: Vec<&str> = import
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        format!(
            "{} VALUES (…)",
            insert_head(self.engine(cx).dialect(), &import.table, &columns)
        )
    }

    fn confirm_import(&mut self, import: CsvImport, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let Some(target) = self.hub.read(cx).profile(self.connection).map(Target::from) else {
            return;
        };
        let key = self.key(cx);
        if self.hub.read(cx).commit_mode(&key) == CommitMode::Safe {
            return self.rehearse_import(target, import, window, cx);
        }
        if !target.environment.policy().confirm_data_save {
            return self.apply_import(import, window, cx);
        }
        let entity = cx.entity();
        let strings = tr(cx);
        let table = format!("{}.{}", self.table.schema, self.table.name);
        let environment = target.environment.label().to_uppercase();
        dialogs::confirm(
            Confirmation {
                title: strings.csv_guarded_title(&environment).into(),
                message: strings
                    .csv_guarded_message(&file_name(&import), &table)
                    .into(),
                statements: vec![self.import_statement(&import, cx)],
                ok_text: strings.csv_import_to(&environment).into(),
                danger: true,
                target: Some(target),
            },
            window,
            cx,
            move |window, cx| {
                entity.update(cx, |tab, cx| {
                    tab.apply_import(import.clone(), window, cx);
                })
            },
        );
    }

    fn watch_import(&mut self, done: RowsDone, cx: &mut Context<Self>) {
        self.importing = Some(done);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS).await;
                let running = this.update(cx, |tab, cx| {
                    cx.notify();
                    tab.importing.is_some()
                });
                if !running.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn apply_import(&mut self, import: CsvImport, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        self.start_saving(cx);
        self.watch_import(import.done.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let running = import.clone();
            let imported = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move { session.import(&running).await })
                    .await
            }
            .await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update_in(cx, |tab, window, cx| {
                tab.imported(&import, elapsed, imported, window, cx)
            })
            .ok();
        })
        .detach();
    }

    fn rehearse_import(
        &mut self,
        target: Target,
        import: CsvImport,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let statements = vec![self.import_statement(&import, cx)];
        let engine = self.engine(cx);
        let work = Work::Import(import.clone());
        self.start_saving(cx);
        self.watch_import(import.done.clone(), cx);
        cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let opened = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move { session.safe_run(None, work, 0, SAFE_RUN_HOLD).await })
                    .await
            }
            .await;
            this.update(cx, |tab, cx| {
                tab.importing = None;
                cx.notify();
            })
            .ok();
            let run = match opened {
                Ok(run) => run,
                Err(error) => {
                    let elapsed = started.elapsed().as_millis() as u64;
                    this.update_in(cx, |tab, window, cx| {
                        tab.imported(&import, elapsed, Err(error), window, cx)
                    })
                    .ok();
                    return;
                }
            };
            let rows = run
                .report()
                .executions
                .iter()
                .map(|execution| match execution.outcome {
                    Outcome::Affected(rows) => rows,
                    Outcome::Rows(_) => 0,
                })
                .sum();
            let decision = safe_run::decide(target, engine, statements, run, None, cx).await;
            let elapsed = started.elapsed().as_millis() as u64;
            this.update_in(cx, |tab, window, cx| match decision.verdict {
                Ok(Verdict::Committed) => tab.imported(&import, elapsed, Ok(rows), window, cx),
                Ok(verdict) => {
                    tab.saving = false;
                    tab.record_import(&import, elapsed, None, Some(Error::RolledBack), cx);
                    tab.notice = Some(safe_run::announce(verdict, window, cx));
                    tab.sync_freeze(cx);
                    cx.notify();
                }
                Err(error) => tab.imported(&import, elapsed, Err(error), window, cx),
            })
            .ok();
        })
        .detach();
    }

    fn record_import(
        &mut self,
        import: &CsvImport,
        elapsed: u64,
        rows: Option<u64>,
        failure: Option<Error>,
        cx: &mut Context<Self>,
    ) {
        let columns: Vec<&str> = import
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        let rows = rows.map_or_else(String::new, |rows| format!(", {rows} rows"));
        let statement = format!(
            "-- Import CSV {} into {}.{} ({}){rows}",
            file_name(import),
            import.table.schema,
            import.table.name,
            columns.join(", "),
        )
        .replace(['\r', '\n'], " ");
        self.hub.update(cx, |hub, cx| {
            hub.record(
                self.connection,
                statement,
                elapsed,
                failure.map(|error| error.to_string()),
                None,
                cx,
            );
            cx.notify();
        });
    }

    fn imported(
        &mut self,
        import: &CsvImport,
        elapsed: u64,
        outcome: Result<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = false;
        self.importing = None;
        let rows = outcome.as_ref().ok().copied();
        self.record_import(import, elapsed, rows, outcome.as_ref().err().cloned(), cx);
        match outcome {
            Ok(rows) => {
                let strings = tr(cx);
                window.toast(Toast::success(strings.csv_imported(rows)), cx);
                self.load(Reload::InPlace, window, cx);
            }
            Err(error) => {
                self.error = Some(Message::new(move |strings| import_failure(&error, strings)));
            }
        }
        self.sync_freeze(cx);
        cx.notify();
    }

    fn follow(
        &mut self,
        row: usize,
        column: &str,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(key) = self.structure.as_ref().and_then(|structure| {
            structure
                .foreign_keys
                .iter()
                .find(|key| key.columns.iter().any(|name| name == column))
        }) else {
            return;
        };
        let values = self.grid.read(cx).row_values(row, cx);
        let wanted = matching(&values, &key.columns, &key.referenced_columns);
        let table = key.referenced.clone();
        self.jump(table, wanted, new_tab, window, cx);
    }

    fn referencing(
        &mut self,
        row: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(reference) = self
            .structure
            .as_ref()
            .and_then(|structure| structure.references.get(index))
        else {
            return;
        };
        let values = self.grid.read(cx).row_values(row, cx);
        let wanted = matching(
            &values,
            &reference.key.referenced_columns,
            &reference.key.columns,
        );
        let table = reference.table.clone();
        self.jump(table, wanted, false, window, cx);
    }

    fn jump(
        &mut self,
        table: TableRef,
        wanted: Vec<(String, Cell)>,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(filter) = key_filter(self.engine(cx).dialect(), &wanted) else {
            return;
        };
        let key = self.key(cx);
        let kind = self
            .hub
            .read(cx)
            .catalog(&key)
            .and_then(|catalog| catalog.all_tables().find(|summary| summary.table == table))
            .map_or(TableKind::Table, |summary| summary.kind);
        if new_tab {
            return cx.emit(TableTabEvent::Open {
                database: self.database.clone(),
                table,
                kind,
                filter,
            });
        }
        let target = Location {
            table,
            kind,
            filter,
            sort: Vec::new(),
            spot: None,
        };
        self.guard_discard(window, cx, move |tab, window, cx| {
            let current = tab.location(cx);
            tab.back.push(current);
            tab.forward.clear();
            tab.go(target.clone(), window, cx);
        });
    }

    fn location(&self, cx: &App) -> Location {
        let grid = self.grid.read(cx);
        Location {
            table: self.table.clone(),
            kind: self.kind,
            filter: self.applied_filter.clone().unwrap_or_default(),
            sort: self.sort.clone(),
            spot: self.loaded.then(|| Spot {
                rows: grid.row_count(cx) as u64,
                place: grid.place(cx),
            }),
        }
    }

    fn go(&mut self, location: Location, window: &mut Window, cx: &mut Context<Self>) {
        self.table = location.table;
        self.kind = location.kind;
        self.view = TableView::Data;
        self.sort = location.sort;
        self.structure = None;
        self.loaded = false;
        self.has_more = false;
        self.loading = None;
        let filter = location.filter;
        self.filter
            .update(cx, |input, cx| input.set_value(filter.clone(), window, cx));
        self.apply_filter(Some(filter).filter(|filter| !filter.is_empty()));
        self.grid.update(cx, |grid, cx| {
            grid.show(Shown::locked(ResultSet::default(), Lock::GridResult), cx)
        });
        self.returning = location.spot;
        self.load(Reload::FromTop, window, cx);
        cx.emit(TableTabEvent::Changed);
    }

    pub fn navigate(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let has_target = if forward {
            !self.forward.is_empty()
        } else {
            !self.back.is_empty()
        };
        if !has_target {
            return;
        }
        self.guard_discard(window, cx, move |tab, window, cx| {
            let current = tab.location(cx);
            let target = if forward {
                tab.forward.pop()
            } else {
                tab.back.pop()
            };
            let Some(target) = target else {
                return;
            };
            if forward {
                tab.back.push(current);
            } else {
                tab.forward.push(current);
            }
            tab.go(target, window, cx);
        });
    }

    fn export(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        let grid = self.grid.read(cx);
        let (result, unsaved) = (grid.snapshot(cx), grid.pending(cx));
        let rerun = self.rerun(cx);
        export::export(result, format, &self.table.name, unsaved, rerun, window, cx);
    }

    fn rerun(&self, cx: &App) -> Option<export::Rerun> {
        let engine = self.engine(cx);
        if engine.capabilities().language != QueryLanguage::Sql {
            return None;
        }
        let mut request = self.request(0, 0);
        request.sort = stable_order(&request.sort, &self.structure.as_ref()?.primary_key());
        let database = if engine.capabilities().database_is_schema() {
            self.table.schema.clone()
        } else {
            self.database.clone()
        };
        Some(export::Rerun {
            hub: self.hub.clone(),
            key: self.key(cx),
            database,
            statement: full_query(engine.dialect(), &request),
            target: self
                .hub
                .read(cx)
                .profile(self.connection)
                .map(Target::from)?,
        })
    }

    fn sub_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let tab = cx.entity();
        let picked = tab.clone();
        let views = Segmented::new("table-view")
            .dense()
            .item(strings.properties())
            .item(strings.data())
            .selected(if self.view == TableView::Properties {
                0
            } else {
                1
            })
            .on_select(move |index, window, cx| {
                let view = if index == 0 {
                    TableView::Properties
                } else {
                    TableView::Data
                };
                picked.update(cx, |tab, cx| tab.set_view(view, window, cx));
            });
        let hub = self.hub.read(cx);
        let profile = hub.profile(self.connection);
        let name = profile
            .map(|profile| profile.name.clone())
            .unwrap_or_default();
        let mut crumbs = Breadcrumb::new("table-path").item(Some(IconName::Server), name);
        let database = self.key(cx).database;
        if !database.is_empty() {
            crumbs = crumbs.item(Some(IconName::Database), database);
        }
        if !self.table.schema.is_empty() {
            crumbs = crumbs.item(Some(IconName::Folder), self.table.schema.clone());
        }
        let crumbs = crumbs.item(Some(IconName::Table), self.table.name.clone());
        let history =
            |id: &'static str, icon, forward: bool, enabled: bool, label: &'static str| {
                let tab = tab.clone();
                Button::new(id)
                    .ghost()
                    .square()
                    .surface(Surface::SubBar)
                    .icon(icon)
                    .tooltip(label)
                    .disabled(!enabled)
                    .on_click(move |_: &ClickEvent, window, cx| {
                        tab.update(cx, |tab, cx| tab.navigate(forward, window, cx))
                    })
            };
        Toolbar::new(Surface::SubBar)
            .child(history(
                "navigate-back",
                IconName::ChevronLeft,
                false,
                !self.back.is_empty(),
                strings.back(),
            ))
            .child(history(
                "navigate-forward",
                IconName::ChevronRight,
                true,
                !self.forward.is_empty(),
                strings.forward(),
            ))
            .child(views)
            .child(crumbs)
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.engine(cx).capabilities().language == QueryLanguage::Commands {
            return None;
        }
        let strings = tr(cx);
        let owner = cx.entity().downgrade();
        let clear = owner.clone();
        let history = self.filter_history.clone();
        let menu_owner = owner.clone();
        Some(
            Toolbar::new(Surface::SubBar)
                .child(
                    div().flex_1().min_w_0().child(
                        TextField::new(&self.filter)
                            .dense()
                            .prefix(IconName::Filter)
                            .code(),
                    ),
                )
                .child(
                    Button::new("clear-filter")
                        .dense()
                        .ghost()
                        .square()
                        .icon(IconName::Close)
                        .tooltip(strings.clear_filter())
                        .disabled(self.applied_filter.is_none() && self.sort.is_empty())
                        .on_click(move |_, window, cx| {
                            clear
                                .update(cx, |tab, cx| tab.clear_filter(window, cx))
                                .ok();
                        }),
                )
                .child(
                    Button::new("filter-history")
                        .dense()
                        .ghost()
                        .square()
                        .icon(IconName::History)
                        .tooltip(strings.filter_history())
                        .disabled(history.is_empty())
                        .menu(move |menu, _, _| {
                            history.iter().fold(menu, |menu, filter| {
                                menu.item(recall(&menu_owner, filter.clone()))
                            })
                        }),
                ),
        )
    }

    fn footer(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let grid = self.grid.read(cx);
        let pending = grid.pending(cx) as u64;
        let rows = grid.row_count(cx) as u64;
        let access = grid.access(cx);
        let read_only = access.read_only();
        let can_add = grid.row_lock(true, cx).is_none() && self.loaded;
        let can_modify = grid.row_lock(false, cx).is_none() && grid.cursor(cx).is_some();
        let loading = self.loading.is_some();
        let owner = cx.entity().downgrade();
        let button =
            |id: &'static str,
             icon: IconName,
             tooltip: &'static str,
             enabled: bool,
             action: fn(&mut TableTab, &mut Window, &mut Context<TableTab>)| {
                let owner = owner.clone();
                Button::new(id)
                    .ghost()
                    .square()
                    .surface(Surface::Footer)
                    .icon(icon)
                    .tooltip(tooltip)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        owner.update(cx, |tab, cx| action(tab, window, cx)).ok();
                    })
            };
        let worded =
            |id: &'static str,
             icon: IconName,
             label: &'static str,
             tooltip: &'static str,
             enabled: bool,
             action: fn(&mut TableTab, &mut Window, &mut Context<TableTab>)| {
                let owner = owner.clone();
                let button = Button::new(id)
                    .surface(Surface::Footer)
                    .icon(icon)
                    .tooltip(tooltip)
                    .disabled(!enabled)
                    .on_click(move |_, window, cx| {
                        owner.update(cx, |tab, cx| action(tab, window, cx)).ok();
                    });
                if compact { button } else { button.label(label) }
            };
        let separator = || Separator::new().surface(Surface::Footer);
        let export_owner = owner.clone();
        let save = {
            let owner = owner.clone();
            let button = Button::new("save").surface(Surface::Footer);
            let button = if pending > 0 {
                button.primary()
            } else {
                button
            };
            button
                .icon(IconName::Save)
                .label(if pending == 0 {
                    SharedString::from(strings.save())
                } else {
                    strings.save_count(pending).into()
                })
                .tooltip("Ctrl+S")
                .loading(self.saving)
                .disabled(pending == 0)
                .on_click(move |_, window, cx| {
                    owner.update(cx, |tab, cx| tab.save(window, cx)).ok();
                })
        };
        let total = self.total.map_or_else(
            || SharedString::from(strings.row_count()),
            |total| strings.total_rows(total).into(),
        );
        let count_owner = owner.clone();
        let status = if let Some(done) = &self.importing {
            strings.csv_importing(done.rows())
        } else if loading {
            strings.loading().to_string()
        } else {
            format!(
                "{} · {}",
                if self.has_more {
                    strings.fetched_more(rows)
                } else {
                    strings.fetched(rows)
                },
                strings.duration(Duration::from_millis(self.elapsed_ms))
            )
        };
        let stop = self.is_writing_stoppable().then(|| {
            worded(
                "stop-safe-run",
                IconName::Close,
                strings.stop(),
                strings.stop(),
                true,
                |tab, _, cx| tab.stop_writing(cx),
            )
        });
        let cancel_owner = owner.clone();
        Toolbar::new(Surface::Footer)
            .child(button(
                "refresh",
                IconName::Refresh,
                strings.refresh(),
                !loading,
                |tab, window, cx| tab.reload(window, cx),
            ))
            .when(!read_only, |this| {
                this.child(separator())
                    .child(save)
                    .children(stop)
                    .child(worded(
                        "discard",
                        IconName::Rollback,
                        strings.cancel(),
                        strings.discard_changes(),
                        pending > 0 && !self.saving,
                        |tab, window, cx| tab.discard(window, cx),
                    ))
                    .child(worded(
                        "script",
                        IconName::FileText,
                        strings.script(),
                        strings.view_sql(),
                        pending > 0,
                        |tab, window, cx| tab.preview(window, cx),
                    ))
                    .child(separator())
                    .when(self.kind == TableKind::Table, |this| {
                        this.child(worded(
                            "import-csv",
                            IconName::Upload,
                            strings.import_short(),
                            strings.csv_title(),
                            self.loaded && !self.saving,
                            |tab, window, cx| tab.import_csv(window, cx),
                        ))
                    })
                    .child(button(
                        "add-row",
                        IconName::Plus,
                        strings.add_row(),
                        can_add,
                        |tab, _, cx| tab.grid.update(cx, |grid, cx| grid.add_row(false, cx)),
                    ))
                    .child(button(
                        "duplicate-row",
                        IconName::Copy,
                        strings.duplicate_row(),
                        can_add && can_modify,
                        |tab, _, cx| tab.grid.update(cx, |grid, cx| grid.add_row(true, cx)),
                    ))
                    .child(button(
                        "delete-row",
                        IconName::Trash,
                        strings.delete_row(),
                        can_modify,
                        |tab, _, cx| tab.grid.update(cx, |grid, cx| grid.delete_rows(cx)),
                    ))
            })
            .child(separator())
            .child(button(
                "first-row",
                IconName::ChevronsLeft,
                strings.first_row(),
                rows > 0,
                |tab, _, cx| tab.grid.update(cx, |grid, cx| grid.select_first(cx)),
            ))
            .child(button(
                "next-page",
                IconName::ChevronRight,
                strings.next_page(),
                self.has_more && !loading,
                |tab, window, cx| tab.load_more(tab.fetch_limit(cx), window, cx),
            ))
            .child(button(
                "last-row",
                IconName::ChevronsRight,
                strings.last_row(),
                rows > 0 && !loading,
                |tab, window, cx| tab.fetch_last(window, cx),
            ))
            .child(separator())
            .child(
                Button::new("export")
                    .ghost()
                    .surface(Surface::Footer)
                    .icon(IconName::Download)
                    .tooltip(strings.export_data())
                    .when(!compact, |this| this.label(strings.export_data()))
                    .caret()
                    .disabled(!self.loaded)
                    .menu(move |menu, _, cx| {
                        let strings = tr(cx);
                        [
                            (strings.export_csv(), Format::Csv),
                            (strings.export_json(), Format::Json),
                            (strings.export_markdown(), Format::Markdown),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (label, format)| {
                            let owner = export_owner.clone();
                            menu.item(MenuItem::new(label).on_select(move |window, cx| {
                                owner
                                    .update(cx, |tab, cx| tab.export(format, window, cx))
                                    .ok();
                            }))
                        })
                    }),
            )
            .child(
                div().flex_none().w(size::gutter(cx) * 1.6).child(
                    TextField::new(&self.fetch_size)
                        .surface(Surface::Footer)
                        .compact()
                        .align_right(),
                ),
            )
            .child(
                Button::new("total-rows")
                    .ghost()
                    .surface(Surface::Footer)
                    .icon(IconName::Sigma)
                    .label(total)
                    .disabled(!self.loaded)
                    .on_click(move |_, _, cx| {
                        count_owner.update(cx, |tab, cx| tab.count_total(cx)).ok();
                    }),
            )
            .end(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap(size::GAP)
                    .when(loading, |this| {
                        this.child(Spinner::new()).child(
                            Button::new("cancel-load")
                                .compact()
                                .label(strings.cancel())
                                .tooltip("Esc")
                                .on_click(move |_, _, cx| {
                                    cancel_owner.update(cx, |tab, cx| tab.cancel(cx)).ok();
                                }),
                        )
                    })
                    .child(div().min_w_0().truncate().child(status)),
            )
    }
}

fn matching(values: &[(String, Cell)], from: &[String], to: &[String]) -> Vec<(String, Cell)> {
    from.iter()
        .zip(to)
        .filter_map(|(source, target)| {
            values
                .iter()
                .find(|(name, _)| name == source)
                .map(|(_, cell)| (target.clone(), cell.clone()))
        })
        .collect()
}

fn recall(owner: &WeakEntity<TableTab>, filter: String) -> MenuItem {
    let owner = owner.clone();
    MenuItem::new(filter.clone()).on_select(move |window, cx| {
        let filter = filter.clone();
        owner
            .update(cx, |tab, cx| {
                tab.filter
                    .update(cx, |input, cx| input.set_value(filter, window, cx));
                tab.reload(window, cx);
            })
            .ok();
    })
}

impl Render for TableTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < size::compact_window(cx);
        let theme = Theme::of(cx).clone();
        let strings = tr(cx);
        let messages = [
            self.error
                .as_ref()
                .map(|error| (Tone::Danger, error.render(cx))),
            self.notice
                .as_ref()
                .map(|notice| (Tone::Warning, notice.render(cx))),
        ];
        let locked = self
            .loaded
            .then(|| self.grid.read(cx).access(cx).row(false))
            .flatten()
            .map(|lock| strings.lock(&lock));
        let body = match self.view {
            TableView::Data => div()
                .flex()
                .flex_col()
                .size_full()
                .children(self.filter_bar(cx))
                .children(messages.into_iter().flatten().map(|(tone, message)| {
                    div()
                        .flex_none()
                        .px(size::PADDING)
                        .bg(theme.tone(tone).soft)
                        .text_color(theme.tone(tone).soft_text)
                        .child(message)
                }))
                .children(locked.map(|reason| {
                    div()
                        .flex_none()
                        .px(size::PADDING)
                        .text_color(theme.palette.hint)
                        .child(reason)
                }))
                .child(div().flex_1().min_h_0().child(self.grid.clone()))
                .children((!self.messages.is_empty()).then(|| {
                    div()
                        .flex_none()
                        .border_t_1()
                        .border_color(theme.palette.strong_border)
                        .px(size::PADDING)
                        .child(server_messages(&self.messages, cx))
                }))
                .child(self.footer(compact, cx)),
            TableView::Properties => {
                let key = self.key(cx);
                let estimated = self
                    .hub
                    .read(cx)
                    .catalog(&key)
                    .and_then(|catalog| {
                        catalog
                            .all_tables()
                            .find(|summary| summary.table == self.table)
                    })
                    .and_then(|summary| summary.estimated_rows);
                div()
                    .flex()
                    .flex_col()
                    .size_full()
                    .child(div().flex_none().p(size::PADDING).child(general(
                        &self.table,
                        self.kind,
                        estimated,
                        strings,
                    )))
                    .children(self.error.as_ref().map(|error| {
                        div()
                            .px(size::PADDING)
                            .text_color(theme.tone(Tone::Danger).soft_text)
                            .child(error.render(cx))
                    }))
                    .child(div().flex_1().min_h_0().child(self.properties.clone()))
            }
        };
        div()
            .id("table-tab")
            .flex()
            .flex_col()
            .size_full()
            .on_action(cx.listener(|tab, _: &keymap::NavigateBack, window, cx| {
                tab.navigate(false, window, cx)
            }))
            .on_action(cx.listener(|tab, _: &keymap::NavigateForward, window, cx| {
                tab.navigate(true, window, cx)
            }))
            .child(self.sub_bar(cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}
