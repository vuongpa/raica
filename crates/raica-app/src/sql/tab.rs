use std::{
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext as _, AsyncWindowContext, ClickEvent, Context, Entity, EventEmitter,
    Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render,
    SharedString, Styled as _, Subscription, Task, WeakEntity, Window, div,
    prelude::FluentBuilder as _, px,
};
use raica_domain::{
    CommitMode, ConnectionId, Dialect, Engine, Error, Execution, Failure, Outcome, QueryLanguage,
    Refusal, Result, SAFE_RUN_HOLD, ScriptFile, ScriptId, ScriptInfo, ServerMessages, Session,
    Sort, TableSummary, Totals, UndoId, Verdict, Work,
    sql::{
        Risk, Route, Safety, can_filter, can_rerun, left_changed, mongo_large_skip, narrow_filter,
        repeated_column, result_query, risk_of, route, safety_of, script_statements, value_filter,
    },
};
use raica_ui::{
    Button, CodeEditor, CompletionSource, IconName, InputEvent, InputState, LinkClicked, MenuItem,
    Pane, Rail, Spinner, Split, Tab, TabStrip, TextField, Toolbar,
    theme::{Surface, Theme, Tone, size},
};

mod explain;
mod file;
mod format;
mod parameters;

pub use file::read_script;
use parameters::Then;

use crate::{
    connections::{ConnectionHub, SessionKey, Target},
    dialogs::{self, Confirmation},
    export::{self, Format},
    grid::{DataGrid, GridEvent, Lock, Narrowing, Shown},
    i18n::{self, Message, tr},
    keymap, safe_run,
    safety::{self, How, Warning},
    server_messages::server_messages,
    sql::{
        completion::SqlCompletion,
        highlighter,
        mongo::MongoCompletion,
        object::object_at,
        plan::{RunScope, Segment, plan},
        results::{ResultTab, is_drop_or_alter, replaceable, title_of},
        spot::spot,
    },
    table::rows_per_load,
};

const MAX_ROWS: usize = 100_000;
const SAVE_DELAY: Duration = Duration::from_millis(600);
const EDITOR_HEIGHT: f32 = 172.;

fn completes(language: QueryLanguage) -> bool {
    matches!(language, QueryLanguage::Sql | QueryLanguage::Json)
}

pub enum SqlTabEvent {
    Retargeted,
    OpenTable(TableSummary),
    Resized(Pixels),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Reuse,
    NewTab,
    Script,
}

fn joined(segments: &[Segment]) -> Option<Segment> {
    let first = segments.first()?;
    let text = segments
        .iter()
        .map(|segment| segment.text.trim_end().trim_end_matches(';'))
        .collect::<Vec<_>>()
        .join(";\n");
    Some(Segment {
        start: first.start,
        text: if segments.len() == 1 {
            first.text.clone()
        } else {
            text
        },
        cut_before: None,
        template: None,
    })
}

fn writes(segments: &[Segment], engine: Engine) -> usize {
    segments
        .iter()
        .flat_map(|segment| {
            script_statements(&segment.text, engine.dialect())
                .into_iter()
                .map(|range| &segment.text[range])
        })
        .filter(|statement| {
            let rollback = engine.capabilities().rollback();
            safety_of(statement, engine.dialect(), rollback) != Safety::Read
        })
        .count()
}

async fn restore_settings(
    this: &WeakEntity<SqlTab>,
    session: Arc<dyn Session>,
    engine: Engine,
    statements: Vec<String>,
    succeeded: usize,
    cx: &mut AsyncWindowContext,
) {
    let written: Vec<&str> = statements.iter().map(String::as_str).collect();
    let left = left_changed(engine.dialect(), &written, succeeded);
    let Ok(database) = this.read_with(cx, |tab, _| tab.database.clone()) else {
        return;
    };
    for restore in left {
        let worker = session.clone();
        let database = database.clone();
        let restored = cx
            .background_executor()
            .spawn(async move { worker.execute(Some(&database), restore, 0).await })
            .await;
        let reported = match engine.dialect() {
            Dialect::Mysql => true,
            Dialect::Postgres
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => false,
        };
        if let Err(error) = restored
            && reported
        {
            this.update(cx, |tab, cx| {
                tab.notice = Some(Message::error(error));
                cx.notify();
            })
            .ok();
        }
    }
}

async fn rehearse(
    this: &WeakEntity<SqlTab>,
    session: Arc<dyn Session>,
    segments: Vec<Segment>,
    placement: Placement,
    slot: Option<u64>,
    cx: &mut AsyncWindowContext,
) {
    let Ok((database, engine, target, limit)) = this.read_with(cx, |tab, cx| {
        let target = tab.hub.read(cx).profile(tab.connection).map(Target::from);
        let limit = rows_per_load(cx);
        (tab.database.clone(), tab.engine(cx), target, limit)
    }) else {
        return;
    };
    let Some(target) = target else {
        return;
    };
    let statements: Vec<String> = segments
        .iter()
        .map(|segment| segment.text.clone())
        .collect();
    let script = statements.clone();
    let Ok(journal) = this.read_with(cx, |tab, cx| safe_run::Journal {
        store: tab.hub.read(cx).services().undo.clone(),
        connection: tab.connection,
        database: database.clone(),
        statement: statements.join(";\n"),
    }) else {
        return;
    };
    let started = Instant::now();
    let opened = cx
        .background_executor()
        .spawn(async move {
            session
                .safe_run_reporting(Some(&database), Work::Script(script), limit, SAFE_RUN_HOLD)
                .await
        })
        .await;
    match opened {
        Ok(run) => {
            let executions = run.report().executions.clone();
            let decision =
                safe_run::decide(target, engine, statements, run, Some(journal), cx).await;
            this.update_in(cx, |tab, window, cx| {
                tab.settle(segments, slot, executions, decision, window, cx)
            })
            .ok();
        }
        Err(Failure {
            error: Error::Refused(Refusal::NotTransactional(table)),
            ..
        }) if writes(&segments, engine) == 1 => {
            this.update_in(cx, |tab, window, cx| {
                if let Some(mut warning) =
                    safety::review(target.environment, engine, &segments, How::Irreversible)
                {
                    warning.not_transactional = Some(table);
                    tab.confirm_run(
                        target,
                        warning,
                        segments,
                        placement,
                        How::Irreversible,
                        window,
                        cx,
                    );
                }
            })
            .ok();
        }
        Err(failure) => {
            this.update_in(cx, |tab, window, cx| {
                if let Some(script) = joined(&segments) {
                    tab.finish(script, slot, started.elapsed(), Err(failure), window, cx);
                }
            })
            .ok();
        }
    }
}

struct Running {
    started: Instant,
    _ticker: Task<()>,
    session: Option<Arc<dyn Session>>,
    cancelled: Arc<AtomicBool>,
    _task: Task<()>,
}

pub struct SqlTab {
    hub: Entity<ConnectionHub>,
    pub connection: ConnectionId,
    pub database: String,
    pub script: ScriptId,
    pub name: SharedString,
    file: Option<ScriptFile>,
    editor: Entity<CodeEditor>,
    results: Vec<ResultTab>,
    produced: u64,
    shown: usize,
    show_results: bool,
    editor_height: Option<Pixels>,
    running: Option<Running>,
    notice: Option<Message>,
    unsaved: bool,
    save_task: Option<Task<()>>,
    caret: (usize, usize, usize, usize),
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<SqlTabEvent> for SqlTab {}

impl SqlTab {
    pub fn new(
        hub: Entity<ConnectionHub>,
        database: String,
        script: ScriptInfo,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let connection = script.connection;
        let engine = hub.read(cx).engine(connection);
        let completion = completes(engine.capabilities().language);
        let editor = cx.new(|cx| CodeEditor::new(highlighter(engine), window, cx));
        let state = editor.read(cx).state().clone();
        state.update(cx, |state, cx| state.set_value(content, window, cx));
        let subscriptions = vec![
            cx.subscribe(&state, |tab, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    tab.edited(cx);
                }
            }),
            cx.observe(&state, |tab, _, cx| tab.follow_caret(cx)),
            cx.subscribe(&editor, |tab, _, event: &LinkClicked, cx| {
                tab.open_object(event.offset, cx);
            }),
            i18n::follow(window, cx, |_, _, cx| cx.notify()),
        ];
        let mut tab = Self {
            hub,
            connection,
            database,
            script: script.id,
            name: script.name.into(),
            file: script.file,
            editor,
            results: Vec::new(),
            produced: 0,
            shown: 0,
            show_results: true,
            editor_height: None,
            running: None,
            notice: None,
            unsaved: false,
            save_task: None,
            caret: (1, 1, 0, 0),
            _subscriptions: subscriptions,
        };
        if completion {
            tab.install_completion(cx);
        }
        tab.follow_caret(cx);
        tab
    }

    fn install_completion(&mut self, cx: &mut Context<Self>) {
        let source: Rc<dyn CompletionSource> = match self.engine(cx).capabilities().language {
            QueryLanguage::Json => Rc::new(MongoCompletion {
                hub: self.hub.clone(),
                key: self.key(cx),
            }),
            _ => Rc::new(SqlCompletion {
                hub: self.hub.clone(),
                key: self.key(cx),
            }),
        };
        self.editor
            .update(cx, |editor, _| editor.set_completion_source(source));
    }

    pub fn key(&self, cx: &App) -> SessionKey {
        self.hub.read(cx).key(self.connection, &self.database)
    }

    fn engine(&self, cx: &App) -> Engine {
        self.hub.read(cx).engine(self.connection)
    }

    pub fn content(&self, cx: &App) -> String {
        self.editor.read(cx).state().read(cx).value().to_string()
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        self.unsaved = true;
        self.notice = None;
        self.editor
            .update(cx, |editor, cx| editor.set_error(None, None, cx));
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            this.update(cx, |tab, cx| tab.save_script(cx)).ok();
        }));
        cx.notify();
    }

    pub fn save_script(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.unsaved) {
            return;
        }
        let store = self.hub.read(cx).services().scripts.clone();
        if let Err(error) = store.save_script(self.script, &self.content(cx)) {
            self.unsaved = true;
            self.notice = Some(Message::error(error));
            cx.notify();
        }
    }

    pub fn discard_if_empty(&mut self, cx: &mut Context<Self>) {
        self.save_script(cx);
        if self.content(cx).trim().is_empty() {
            let store = self.hub.read(cx).services().scripts.clone();
            if let Err(error) = store.delete_script(self.script) {
                eprintln!("Could not delete the empty script: {error}");
            }
        }
    }

    pub fn open_object_at_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.focus_handle(cx).contains_focused(window, cx) {
            return;
        }
        let caret = self.editor.read(cx).state().read(cx).cursor();
        self.open_object(caret, cx);
    }

    fn open_object(&mut self, offset: usize, cx: &mut Context<Self>) {
        let key = self.key(cx);
        let engine = self.engine(cx);
        if engine.capabilities().language != QueryLanguage::Sql {
            return;
        }
        let content = self.content(cx);
        let hub = self.hub.read(cx);
        let schema = hub.current_schema(&key);
        let Some(catalog) = hub.catalog(&key) else {
            return;
        };
        if let Some(named) = object_at(&content, engine, offset, catalog, schema.as_deref()) {
            let table = named.table.clone();
            cx.emit(SqlTabEvent::OpenTable(table));
        }
    }

    fn follow_caret(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine(cx);
        let state = self.editor.read(cx).state().read(cx);
        let text = state.value().to_string();
        let cursor = state.cursor().min(text.len());
        let before = text.get(..cursor).unwrap_or(&text);
        let line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count()
            + 1;
        let statements = script_statements(&text, engine.dialect());
        let current = statements
            .iter()
            .position(|range| cursor >= range.start && cursor <= range.end)
            .or_else(|| statements.iter().rposition(|range| range.end <= cursor));
        let lines = current.map(|index| {
            let range = &statements[index];
            let first = text[..range.start].matches('\n').count();
            let last = first + text[range.clone()].trim_end().matches('\n').count();
            first..last + 1
        });
        self.editor
            .update(cx, |editor, cx| editor.set_current_lines(lines, cx));
        let caret = (
            line,
            column,
            current.map_or(0, |index| index + 1),
            statements.len(),
        );
        if caret != self.caret {
            self.caret = caret;
            cx.notify();
        }
    }

    pub fn totals<'a>(&self, cx: &'a App) -> Option<&'a Totals> {
        if !self.show_results {
            return None;
        }
        self.results
            .get(self.shown)?
            .grid
            .as_ref()?
            .read(cx)
            .totals()
    }

    pub fn caret(&self) -> (usize, usize, usize, usize) {
        self.caret
    }

    pub fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        let key = self.key(cx);
        self.hub
            .update(cx, |hub, cx| hub.session(&key, cx))
            .detach();
        self.editor.focus_handle(cx).focus(window, cx);
    }

    pub fn retarget(
        &mut self,
        connection: ConnectionId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() || (self.connection == connection && self.database == database) {
            return;
        }
        if self.connection != connection {
            let store = self.hub.read(cx).services().scripts.clone();
            match store.move_script(self.script, connection) {
                Ok(moved) => self.name = moved.name.into(),
                Err(error) => {
                    self.notice = Some(Message::error(error));
                    return cx.notify();
                }
            }
        }
        self.connection = connection;
        self.database = database;
        self.results.retain(|result| result.pinned);
        self.shown = 0;
        self.notice = None;
        self.editor
            .update(cx, |editor, cx| editor.set_error(None, None, cx));
        if completes(self.engine(cx).capabilities().language) {
            self.install_completion(cx);
        }
        self.activate(window, cx);
        cx.emit(SqlTabEvent::Retargeted);
        cx.notify();
    }

    fn ran_here(&self, result: &ResultTab) -> bool {
        result.origin.0 == self.connection && result.origin.1 == self.database
    }

    pub fn is_busy(&self) -> bool {
        self.running.is_some()
    }

    pub fn run(
        &mut self,
        scope: RunScope,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            self.notice = Some(Message::text(|strings| strings.previous_still_running()));
            return cx.notify();
        }
        self.editor.update(cx, |editor, cx| {
            editor.dismiss_completion(cx);
        });
        let engine = self.engine(cx);
        let segments = {
            let state = self.editor.read(cx).state().read(cx);
            plan(
                &state.value(),
                engine,
                state.selected_range(),
                state.cursor(),
                scope,
            )
        };
        if segments.is_empty() {
            self.notice = Some(Message::text(|strings| strings.nothing_to_run()));
            return cx.notify();
        }
        self.with_values(segments, Then::Run(placement), window, cx);
    }

    fn run_segments(
        &mut self,
        segments: Vec<Segment>,
        placement: Placement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            self.notice = Some(Message::text(|strings| strings.previous_still_running()));
            return cx.notify();
        }
        let engine = self.engine(cx);
        let Some(target) = self.hub.read(cx).profile(self.connection).map(Target::from) else {
            self.notice = Some(Message::error(Error::Refused(Refusal::UnknownConnection)));
            return cx.notify();
        };
        let key = self.key(cx);
        let how = if self.hub.read(cx).commit_mode(&key) == CommitMode::Safe {
            match route(
                segments.iter().map(|segment| segment.text.as_str()),
                engine.dialect(),
                engine.capabilities().rollback(),
            ) {
                Route::Direct => How::Direct,
                Route::SafeRun => How::SafeRun,
                Route::Irreversible => How::Irreversible,
                Route::Control => return self.refuse(Refusal::OwnTransaction, cx),
                Route::Mixed => return self.refuse(Refusal::MixedRollback, cx),
            }
        } else {
            How::Direct
        };
        match safety::review(target.environment, engine, &segments, how) {
            None => self.execute(segments, placement, how, window, cx),
            Some(warning) => {
                self.confirm_run(target, warning, segments, placement, how, window, cx)
            }
        }
    }

    fn refuse(&mut self, refusal: Refusal, cx: &mut Context<Self>) {
        self.notice = Some(Message::error(Error::Refused(refusal)));
        cx.notify();
    }

    #[allow(clippy::too_many_arguments)]
    fn confirm_run(
        &mut self,
        target: Target,
        warning: Warning,
        segments: Vec<Segment>,
        placement: Placement,
        how: How,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = cx.entity();
        dialogs::confirm(
            Confirmation {
                target: Some(target),
                title: warning.title(tr(cx)).into(),
                message: warning.message(tr(cx)).into(),
                statements: warning.statements.clone(),
                ok_text: warning.ok_text(tr(cx)).into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.execute(segments.clone(), placement, how, window, cx);
                    tab.activate(window, cx);
                })
            },
        );
    }

    fn slot(&mut self, placement: Placement) -> Option<u64> {
        match placement {
            Placement::Reuse => {
                let current = self.results.get(self.shown).filter(|result| !result.pinned);
                current
                    .or_else(|| self.results.iter().find(|result| !result.pinned))
                    .map(|result| result.id)
            }
            Placement::NewTab => None,
            Placement::Script => {
                self.results.retain(|result| result.pinned);
                self.shown = 0;
                None
            }
        }
    }

    fn execute(
        &mut self,
        segments: Vec<Segment>,
        placement: Placement,
        how: How,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.key(cx);
        let engine = self.engine(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        self.notice = None;
        self.show_results = true;
        self.editor
            .update(cx, |editor, cx| editor.set_error(None, None, cx));
        let mut slot = self.slot(placement);
        let task = cx.spawn_in(window, async move |this, cx| {
            let session = match session.await {
                Ok(session) => session,
                Err(error) => {
                    this.update_in(cx, |tab, window, cx| {
                        if let Some(segment) = segments.into_iter().next() {
                            let failure = Err(error.into());
                            tab.finish(segment, slot, Duration::ZERO, failure, window, cx);
                        }
                        tab.running = None;
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            this.update(cx, |tab, _| {
                if let Some(running) = &mut tab.running {
                    running.session = Some(session.clone());
                }
            })
            .ok();
            if how == How::SafeRun {
                rehearse(&this, session, segments, placement, slot, cx).await;
                this.update(cx, |tab, cx| {
                    tab.running = None;
                    cx.notify();
                })
                .ok();
                return;
            }
            let statements: Vec<String> = segments
                .iter()
                .map(|segment| segment.text.clone())
                .collect();
            let mut succeeded = 0;
            for segment in segments {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let Ok((database, limit)) =
                    this.read_with(cx, |tab, cx| (tab.database.clone(), rows_per_load(cx)))
                else {
                    break;
                };
                let worker = session.clone();
                let text = segment.text.clone();
                let started = Instant::now();
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let confirmed = how == How::Irreversible;
                        worker
                            .execute_reporting(Some(&database), &text, limit, confirmed)
                            .await
                    })
                    .await;
                let failed = result.is_err();
                succeeded += usize::from(!failed);
                let delivered = this.update_in(cx, |tab, window, cx| {
                    tab.finish(segment, slot.take(), started.elapsed(), result, window, cx)
                });
                if delivered.is_err() || failed {
                    break;
                }
            }
            restore_settings(&this, session, engine, statements, succeeded, cx).await;
            this.update(cx, |tab, cx| {
                tab.running = None;
                cx.notify();
            })
            .ok();
        });
        let ticker = self.ticker(cx);
        self.running = Some(Running {
            started: Instant::now(),
            _ticker: ticker,
            session: None,
            cancelled,
            _task: task,
        });
        cx.notify();
    }

    fn ticker(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
    }

    fn make_grid(
        &mut self,
        statement: &str,
        execution: &Result<Execution>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Entity<DataGrid>>, Vec<Subscription>) {
        let Ok(Execution {
            outcome: Outcome::Rows(rows),
            ..
        }) = execution
        else {
            return (None, Vec::new());
        };
        let rows = rows.clone();
        let engine = self.engine(cx);
        let language = engine.capabilities().language;
        let key = self.key(cx);
        let table = (language == QueryLanguage::Sql)
            .then(|| {
                self.hub.read(cx).catalog(&key).and_then(|catalog| {
                    let references = crate::sql::suggest::references(statement, catalog);
                    (references.len() == 1).then(|| references[0].table.clone())
                })
            })
            .flatten();
        let narrowing = if !can_filter(engine.dialect(), statement) {
            Narrowing::Off
        } else {
            match repeated_column(engine.dialect(), &rows.columns) {
                Some(name) => Narrowing::Repeated(name.to_string()),
                None => Narrowing::Result,
            }
        };
        let grid = cx.new(|cx| DataGrid::new(window, cx));
        grid.update(cx, |grid, cx| {
            grid.language = language;
            grid.narrowing = narrowing;
            grid.insert_target = table.map(|table| (engine, table));
            grid.show(Shown::locked(rows, Lock::QueryResult), cx);
            grid.select_first(cx);
        });
        let events = cx.subscribe_in(&grid, window, |tab, grid, event, window, cx| match event {
            GridEvent::Notice(notice) => {
                tab.notice = Some(notice.clone());
                cx.notify();
            }
            GridEvent::ReachedEnd => tab.load_more(grid, cx),
            GridEvent::Selected => cx.notify(),
            GridEvent::Export(format) => tab.export(*format, window, cx),
            GridEvent::SortRequested(sort) => tab.sort_result(grid, sort.clone(), cx),
            GridEvent::FilterRequested {
                column,
                cell,
                operator,
            } => {
                if tab.engine(cx).capabilities().language != QueryLanguage::Sql {
                    return;
                }
                let Some(clause) = value_filter(tab.engine(cx).dialect(), column, cell, *operator)
                else {
                    return;
                };
                tab.filter_by_value(grid, &clause, window, cx);
            }
            _ => {}
        });
        (Some(grid), vec![events])
    }

    fn make_filter(
        &mut self,
        grid: &Entity<DataGrid>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx).where_placeholder()));
        let grid = grid.clone();
        let events = cx.subscribe(&input, move |tab, input, event, cx| {
            let cleared =
                matches!(event, InputEvent::Change) && input.read(cx).value().trim().is_empty();
            if cleared || matches!(event, InputEvent::PressEnter { .. }) {
                let filter = input.read(cx).value().trim().to_string();
                tab.filter_result(&grid, filter, cx);
            }
        });
        (input, events)
    }

    fn filter_result(&mut self, grid: &Entity<DataGrid>, filter: String, cx: &mut Context<Self>) {
        let Some(index) = self.result_at(grid) else {
            return;
        };
        let result = &self.results[index];
        if result.applied == filter && filter.is_empty() {
            return;
        }
        if !self.ran_here(result) || self.running.is_some() {
            return;
        }
        let sort = result.sort.clone();
        self.notice = None;
        self.refetch(index, rows_per_load(cx), filter, sort, cx);
    }

    fn result_at(&self, grid: &Entity<DataGrid>) -> Option<usize> {
        self.results
            .iter()
            .position(|result| result.grid.as_ref() == Some(grid))
    }

    fn filter_by_value(
        &mut self,
        grid: &Entity<DataGrid>,
        clause: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(input) = self
            .result_at(grid)
            .and_then(|index| self.results[index].filter.clone())
        else {
            return;
        };
        let filter = narrow_filter(&input.read(cx).value(), clause);
        input.update(cx, |input, cx| input.set_value(filter.clone(), window, cx));
        self.filter_result(grid, filter, cx);
    }

    fn sort_result(&mut self, grid: &Entity<DataGrid>, sort: Vec<Sort>, cx: &mut Context<Self>) {
        let Some(index) = self.result_at(grid) else {
            return;
        };
        let result = &self.results[index];
        if !self.ran_here(result) || self.running.is_some() {
            return;
        }
        let filter = result.applied.clone();
        self.refetch(index, rows_per_load(cx), filter, sort, cx);
    }

    fn finish(
        &mut self,
        segment: Segment,
        slot: Option<u64>,
        waited: Duration,
        result: std::result::Result<Execution, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.log(&segment, waited, &result, None, cx);
        self.present(segment, slot, result, window, cx);
    }

    fn log(
        &mut self,
        segment: &Segment,
        waited: Duration,
        result: &std::result::Result<Execution, Failure>,
        undo: Option<UndoId>,
        cx: &mut Context<Self>,
    ) {
        let elapsed = result
            .as_ref()
            .map_or(waited, |execution| execution.elapsed);
        let error = result
            .as_ref()
            .err()
            .map(|failure| failure.error.to_string());
        self.record(segment.text.clone(), elapsed, error, undo, cx);
    }

    fn present(
        &mut self,
        segment: Segment,
        slot: Option<u64>,
        result: std::result::Result<Execution, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (result, messages) = match result {
            Ok(mut execution) => {
                let messages = std::mem::take(&mut execution.messages);
                (Ok(execution), messages)
            }
            Err(failure) => (Err(failure.error), failure.messages),
        };
        let engine = self.engine(cx);
        let key = self.key(cx);
        if result.is_ok()
            && risk_of(&segment.text, engine.dialect()) != Risk::Read
            && is_drop_or_alter(&segment.text, engine)
        {
            self.hub.update(cx, |hub, cx| hub.refresh_catalog(&key, cx));
        }
        if let Err(failure) = &result
            && let Some(spot) = spot(&self.content(cx), engine, &segment, failure)
        {
            self.editor.update(cx, |editor, cx| {
                editor.set_error(Some(spot.line), spot.underline, cx)
            });
        }
        if let Some(switched) = result
            .as_ref()
            .ok()
            .and_then(|execution| execution.switched.clone())
        {
            self.database = switched;
            self.install_completion(cx);
            cx.emit(SqlTabEvent::Retargeted);
        }
        let title = title_of(&segment.text, self.hub.read(cx).catalog(&key));
        let (grid, mut events) = self.make_grid(&segment.text, &result, window, cx);
        let sql = engine.capabilities().language == QueryLanguage::Sql;
        let repeated = match &result {
            Ok(Execution {
                outcome: Outcome::Rows(rows),
                ..
            }) if sql && can_filter(engine.dialect(), &segment.text) => {
                repeated_column(engine.dialect(), &rows.columns).map(str::to_string)
            }
            _ => None,
        };
        let filter = grid
            .as_ref()
            .filter(|_| sql && can_filter(engine.dialect(), &segment.text) && repeated.is_none())
            .map(|grid| {
                let (input, subscription) = self.make_filter(grid, window, cx);
                events.push(subscription);
                input
            });
        self.produced += 1;
        let tab = ResultTab {
            id: self.produced,
            title,
            statement: segment.text,
            origin: (self.connection, self.database.clone()),
            limit: rows_per_load(cx),
            pinned: false,
            plan: false,
            execution: result,
            messages,
            grid,
            filter,
            applied: String::new(),
            sort: Vec::new(),
            repeated,
            _events: events,
        };
        self.place(tab, slot, cx);
    }

    fn place(&mut self, tab: ResultTab, slot: Option<u64>, cx: &mut Context<Self>) {
        let tabs = self.results.iter().map(|tab| (tab.id, tab.pinned));
        match replaceable(tabs, slot) {
            Some(slot) => {
                self.results[slot] = tab;
                self.shown = slot;
            }
            None => {
                self.results.push(tab);
                self.shown = self.results.len() - 1;
            }
        }
        cx.notify();
    }

    fn settle(
        &mut self,
        segments: Vec<Segment>,
        mut slot: Option<u64>,
        executions: Vec<Execution>,
        decision: safe_run::Decision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut undo = decision.undo;
        match decision.verdict {
            Ok(Verdict::Committed) => {
                for (segment, execution) in segments.into_iter().zip(executions) {
                    let result = Ok(execution);
                    self.log(&segment, Duration::ZERO, &result, undo.take(), cx);
                    self.present(segment, slot.take(), result, window, cx);
                }
                safe_run::announce(Verdict::Committed, window, cx);
            }
            Ok(verdict) => {
                let elapsed = executions.iter().map(|execution| execution.elapsed).sum();
                if let Some(script) = joined(&segments) {
                    let rolled_back = Some(Error::RolledBack.to_string());
                    self.record(script.text, elapsed, rolled_back, None, cx);
                }
                self.notice = Some(safe_run::announce(verdict, window, cx));
                cx.notify();
            }
            Err(error) => {
                if let Some(script) = joined(&segments) {
                    let mut messages = ServerMessages::default();
                    for execution in executions {
                        messages.append(execution.messages);
                    }
                    let result = Err(Failure { error, messages });
                    self.log(&script, Duration::ZERO, &result, undo, cx);
                    self.present(script, slot, result, window, cx);
                }
            }
        }
    }

    fn record(
        &mut self,
        statement: String,
        elapsed: Duration,
        error: Option<String>,
        undo: Option<UndoId>,
        cx: &mut Context<Self>,
    ) {
        let connection = self.connection;
        self.hub.update(cx, |hub, cx| {
            let millis = elapsed.as_millis() as u64;
            hub.record(connection, statement, millis, error, undo, cx);
            cx.notify();
        });
    }

    fn load_more(&mut self, grid: &Entity<DataGrid>, cx: &mut Context<Self>) {
        let Some(index) = self.result_at(grid) else {
            return;
        };
        let result = &self.results[index];
        let truncated = matches!(
            &result.execution,
            Ok(Execution { outcome: Outcome::Rows(rows), .. }) if rows.truncated
        );
        if !truncated
            || !self.ran_here(result)
            || self.running.is_some()
            || result.limit >= MAX_ROWS
        {
            return;
        }
        if risk_of(&result.statement, self.engine(cx).dialect()) != Risk::Read {
            self.notice = Some(Message::text(|strings| strings.only_reads_load_more()));
            return cx.notify();
        }
        let limit = result.limit + rows_per_load(cx);
        let (applied, sort) = (result.applied.clone(), result.sort.clone());
        self.refetch(index, limit, applied, sort, cx);
    }

    fn refetch(
        &mut self,
        index: usize,
        limit: usize,
        filter: String,
        sort: Vec<Sort>,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            return;
        }
        let Some((statement, grid, planned)) = self
            .results
            .get(index)
            .and_then(|result| Some((result.statement.clone(), result.grid.clone()?, result.plan)))
        else {
            return;
        };
        let engine = self.engine(cx);
        let query = if engine.capabilities().language == QueryLanguage::Sql {
            match result_query(engine.dialect(), &statement, &filter, &sort) {
                Ok(query) => query,
                Err(error) => {
                    self.notice = Some(Message::error(error));
                    return cx.notify();
                }
            }
        } else {
            statement.clone()
        };
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let cancelled = Arc::new(AtomicBool::new(false));
        let database = self.database.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = async {
                let session = session.await.map_err(Failure::from)?;
                this.update(cx, |tab, _| {
                    if let Some(running) = &mut tab.running {
                        running.session = Some(session.clone());
                    }
                })
                .ok();
                cx.background_executor()
                    .spawn(async move {
                        session
                            .execute_reporting(Some(&database), &query, limit, false)
                            .await
                    })
                    .await
            }
            .await;
            let result = match planned {
                true => result.and_then(|execution| Ok(explain::as_plan(engine, execution)?)),
                false => result,
            };
            this.update(cx, |tab, cx| {
                tab.running = None;
                tab.replace_rows(&grid, limit, filter, sort, result, cx);
                tab.hub.update(cx, |_, cx| cx.notify());
                cx.notify();
            })
            .ok();
        });
        self.running = Some(Running {
            started: Instant::now(),
            _ticker: Task::ready(()),
            session: None,
            cancelled,
            _task: task,
        });
        cx.notify();
    }

    fn replace_rows(
        &mut self,
        grid: &Entity<DataGrid>,
        limit: usize,
        filter: String,
        sort: Vec<Sort>,
        result: std::result::Result<Execution, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self
            .results
            .iter_mut()
            .find(|tab| tab.grid.as_ref() == Some(grid))
        else {
            return;
        };
        match result {
            Ok(Execution {
                outcome: Outcome::Rows(rows),
                elapsed,
                switched,
                messages,
            }) => {
                tab.messages = messages;
                let mut shown = Shown::locked(rows.clone(), Lock::QueryResult);
                shown.sort = sort.clone();
                grid.update(cx, |grid, cx| grid.refresh(shown, cx));
                tab.limit = limit;
                tab.applied = filter;
                tab.sort = sort;
                tab.execution = Ok(Execution {
                    outcome: Outcome::Rows(rows),
                    elapsed,
                    switched,
                    messages: ServerMessages::default(),
                });
            }
            Ok(_) => {}
            Err(failure) => {
                tab.messages = failure.messages;
                self.notice = Some(Message::error(failure.error));
            }
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(running) = &self.running else {
            return cx.propagate();
        };
        running.cancelled.store(true, Ordering::SeqCst);
        match running.session.clone() {
            Some(session) => {
                cx.background_executor()
                    .spawn(async move { session.cancel().await.ok() })
                    .detach();
            }
            None => {
                self.running = None;
                let key = self.key(cx);
                self.hub
                    .update(cx, |hub, cx| hub.cancel_connecting(&key, cx));
                self.notice = Some(Message::text(|strings| strings.cancelled()));
            }
        }
        cx.notify();
    }

    pub fn set_editor_height(&mut self, height: Option<u32>) {
        self.editor_height = height.map(|height| px(height as f32));
    }

    pub fn toggle_results(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_results = !self.show_results;
        if !self.show_results {
            self.editor.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub fn toggle_pin(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(result) = self.results.get_mut(index) else {
            return;
        };
        result.pinned = !result.pinned;
        let result = self.results.remove(index);
        let at = self.results.iter().take_while(|tab| tab.pinned).count();
        self.results.insert(at, result);
        self.shown = at;
        cx.notify();
    }

    fn close_result(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.results.len() {
            return;
        }
        self.results.remove(index);
        if index < self.shown || self.shown >= self.results.len() {
            self.shown = self.shown.saturating_sub(1);
        }
        cx.notify();
    }

    fn export(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let Some(grid) = self
            .results
            .get(self.shown)
            .and_then(|result| result.grid.clone())
        else {
            return;
        };
        let result = grid.read(cx).snapshot(cx);
        let rerun = self.rerun(cx);
        export::export(
            result,
            format,
            tr(cx).result_file_stem(),
            0,
            rerun,
            window,
            cx,
        );
    }

    fn rerun(&self, cx: &App) -> Option<export::Rerun> {
        let result = self.results.get(self.shown)?;
        let engine = self.engine(cx);
        if !self.ran_here(result) || !can_rerun(engine.dialect(), &result.statement) {
            return None;
        }
        Some(export::Rerun {
            hub: self.hub.clone(),
            key: self.key(cx),
            database: self.database.clone(),
            statement: result_query(
                engine.dialect(),
                &result.statement,
                &result.applied,
                &result.sort,
            )
            .ok()?,
            target: self
                .hub
                .read(cx)
                .profile(self.connection)
                .map(Target::from)?,
        })
    }

    fn rail(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let busy = self.running.is_some();
        let tab = cx.entity();
        let button = |id: &'static str,
                      icon: IconName,
                      tooltip: &'static str,
                      scope: RunScope,
                      placement: Placement| {
            let tab = tab.clone();
            Button::new(id)
                .ghost()
                .square()
                .surface(Surface::Frame)
                .dense()
                .icon(icon)
                .tooltip(tooltip)
                .disabled(busy)
                .on_click(move |_: &ClickEvent, window, cx| {
                    tab.update(cx, |tab, cx| tab.run(scope, placement, window, cx))
                })
        };
        Rail::new()
            .child(button(
                "run-statement",
                IconName::Play,
                strings.run_hint(),
                RunScope::Current,
                Placement::Reuse,
            ))
            .child(button(
                "run-new-tab",
                IconName::Plus,
                strings.run_new_tab_hint(),
                RunScope::Current,
                Placement::NewTab,
            ))
            .child(button(
                "run-script",
                IconName::PlayScript,
                strings.run_script_hint(),
                RunScope::Script,
                Placement::Script,
            ))
            .children(self.engine(cx).capabilities().explain.then(|| {
                let tab = cx.entity();
                Button::new("explain")
                    .dense()
                    .ghost()
                    .square()
                    .icon(IconName::Tree)
                    .tooltip(strings.explain_hint())
                    .on_click(move |_, window, cx| {
                        tab.update(cx, |tab, cx| tab.explain(window, cx))
                    })
            }))
    }

    fn message(&self, tone: Option<Tone>, text: String, cx: &App) -> gpui::AnyElement {
        let theme = Theme::of(cx);
        div()
            .id("sql-message")
            .size_full()
            .p(size::PADDING)
            .font_family(theme.code_font.clone())
            .when_some(tone, |this, tone| this.text_color(theme.ink(tone)))
            .child(text)
            .into_any_element()
    }

    fn result_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let strings = tr(cx);
        let Some(result) = self.results.get(self.shown) else {
            return div().size_full().into_any_element();
        };
        match &result.execution {
            Err(Error::Cancelled) => self.message(None, strings.error(&Error::Cancelled), cx),
            Err(error) => self.message(Some(Tone::Danger), strings.error(error), cx),
            Ok(Execution {
                outcome: Outcome::Affected(count),
                elapsed,
                ..
            }) => self.message(
                Some(Tone::Success),
                format!(
                    "{} · {}",
                    strings.rows_affected(*count),
                    strings.duration(*elapsed)
                ),
                cx,
            ),
            Ok(_) => result
                .grid
                .clone()
                .map_or_else(|| div().into_any_element(), IntoElement::into_any_element),
        }
    }

    fn result_strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let tab = cx.entity();
        let tabs = self.results.iter().enumerate().map(|(index, result)| {
            let title = result
                .title
                .clone()
                .unwrap_or_else(|| SharedString::from(strings.result_title(index as u64 + 1)));
            let icon = match &result.execution {
                Err(_) => IconName::Error,
                Ok(Execution {
                    outcome: Outcome::Rows(_),
                    ..
                }) => IconName::Table,
                Ok(_) => IconName::Info,
            };
            Tab::new(title)
                .icon(icon)
                .tooltip(result.statement.chars().take(300).collect::<String>())
                .pinned(result.pinned)
        });
        let select = tab.clone();
        let close = tab.clone();
        let pin = tab.clone();
        TabStrip::new("result-tabs")
            .tabs(tabs)
            .selected(Some(self.shown))
            .on_select(move |index, _, cx| {
                select.update(cx, |tab, cx| {
                    tab.shown = index;
                    cx.notify();
                })
            })
            .on_close(move |index, _, cx| close.update(cx, |tab, cx| tab.close_result(index, cx)))
            .on_pin(move |index, _, cx| pin.update(cx, |tab, cx| tab.toggle_pin(index, cx)))
    }

    fn skip_warning(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.engine(cx).capabilities().language != QueryLanguage::Json {
            return None;
        }
        let text = self.editor.read(cx).state().read(cx).value().to_string();
        let skip = mongo_large_skip(&text)?;
        let theme = Theme::of(cx);
        Some(
            Toolbar::new(Surface::SubBar).child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.ink(Tone::Warning))
                    .child(tr(cx).deep_skip(skip)),
            ),
        )
    }

    fn filter_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let result = self.results.get(self.shown)?;
        if let Some(name) = &result.repeated {
            let theme = Theme::of(cx);
            return Some(
                Toolbar::new(Surface::SubBar).child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.palette.hint)
                        .child(tr(cx).repeated_column(name)),
                ),
            );
        }
        let input = result.filter.clone()?;
        let cleared = input.clone();
        let grid = result.grid.clone()?;
        let tab = cx.entity();
        let live = self.ran_here(result);
        Some(
            Toolbar::new(Surface::SubBar)
                .child(
                    div().flex_1().min_w_0().child(
                        TextField::new(&input)
                            .dense()
                            .prefix(IconName::Filter)
                            .code()
                            .disabled(!live),
                    ),
                )
                .child(
                    Button::new("clear-result-filter")
                        .dense()
                        .ghost()
                        .square()
                        .icon(IconName::Close)
                        .tooltip(tr(cx).remove_filter())
                        .disabled(!live || result.applied.is_empty())
                        .on_click(move |_, window, cx| {
                            cleared.update(cx, |input, cx| input.set_value("", window, cx));
                            tab.update(cx, |tab, cx| tab.filter_result(&grid, String::new(), cx));
                        }),
                ),
        )
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let tab = cx.entity();
        let result = self.results.get(self.shown);
        let grid = result.and_then(|result| result.grid.clone());
        let rows = result.and_then(|result| match &result.execution {
            Ok(Execution {
                outcome: Outcome::Rows(rows),
                elapsed,
                ..
            }) => Some((rows.rows.len() as u64, rows.truncated, *elapsed)),
            _ => None,
        });
        let index = self.shown;
        let running = self.running.is_some();
        let live = result.is_some_and(|result| self.ran_here(result));
        let reads = result.is_some_and(|result| {
            risk_of(&result.statement, self.engine(cx).dialect()) == Risk::Read
        });
        let again = tab.clone();
        let first = grid.clone();
        let next = grid.clone();
        let last = grid.clone();
        let more = tab.clone();
        let export_tab = tab.clone();
        let cancel = tab.clone();
        let elapsed_running = self
            .running
            .as_ref()
            .map(|running| running.started.elapsed());
        let status = match (elapsed_running, rows) {
            (Some(elapsed), _) => format!("{} {}", strings.running(), strings.duration(elapsed)),
            (None, Some((count, truncated, elapsed))) => format!(
                "{} · {}",
                if truncated {
                    strings.fetched_more(count)
                } else {
                    strings.fetched(count)
                },
                strings.duration(elapsed)
            ),
            _ => String::new(),
        };
        let button = |id: &'static str, icon: IconName, tooltip: &'static str| {
            Button::new(id)
                .ghost()
                .square()
                .surface(Surface::Footer)
                .icon(icon)
                .tooltip(tooltip)
        };
        Toolbar::new(Surface::Footer)
            .child(
                button("result-refresh", IconName::Refresh, strings.refresh())
                    .disabled(running || rows.is_none() || !live || !reads)
                    .on_click(move |_, _, cx| {
                        again.update(cx, |tab, cx| {
                            if let Some(result) = tab.results.get(index) {
                                let (limit, applied) = (result.limit, result.applied.clone());
                                let sort = result.sort.clone();
                                tab.refetch(index, limit, applied, sort, cx);
                            }
                        })
                    }),
            )
            .child(
                button("result-first", IconName::ChevronsLeft, strings.first_row())
                    .disabled(rows.is_none())
                    .on_click(move |_, _, cx| {
                        if let Some(grid) = &first {
                            grid.update(cx, |grid, cx| grid.select_first(cx));
                        }
                    }),
            )
            .child(
                button("result-next", IconName::ChevronRight, strings.next_page())
                    .disabled(
                        running
                            || !live
                            || !reads
                            || !rows.is_some_and(|(_, truncated, _)| truncated),
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(grid) = &next {
                            more.update(cx, |tab, cx| tab.load_more(grid, cx));
                        }
                    }),
            )
            .child(
                button(
                    "result-last",
                    IconName::ChevronsRight,
                    strings.last_loaded_row(),
                )
                .disabled(rows.is_none())
                .on_click(move |_, _, cx| {
                    if let Some(grid) = &last {
                        grid.update(cx, |grid, cx| grid.select_last(cx));
                    }
                }),
            )
            .child(
                Button::new("result-export")
                    .ghost()
                    .surface(Surface::Footer)
                    .icon(IconName::Download)
                    .label(strings.export_data())
                    .caret()
                    .disabled(rows.is_none())
                    .menu(move |menu, _, cx| {
                        let strings = tr(cx);
                        [
                            (strings.export_csv(), Format::Csv),
                            (strings.export_json(), Format::Json),
                            (strings.export_markdown(), Format::Markdown),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (label, format)| {
                            let tab = export_tab.clone();
                            menu.item(MenuItem::new(label).on_select(move |window, cx| {
                                tab.update(cx, |tab, cx| tab.export(format, window, cx))
                            }))
                        })
                    }),
            )
            .children(self.notice.as_ref().map(|notice| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(Theme::of(cx).ink(Tone::Warning))
                    .child(notice.render(cx))
            }))
            .end(
                div()
                    .flex()
                    .items_center()
                    .gap(size::GAP)
                    .when(running, |this| {
                        this.child(Spinner::new()).child(
                            Button::new("cancel-run")
                                .compact()
                                .label(strings.cancel())
                                .tooltip("Esc")
                                .on_click(move |_, _, cx| {
                                    cancel.update(cx, |tab, cx| tab.cancel(cx))
                                }),
                        )
                    })
                    .child(div().whitespace_nowrap().child(status)),
            )
    }
}

impl Render for SqlTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let results = div()
            .flex()
            .flex_col()
            .size_full()
            .children((!self.results.is_empty()).then(|| self.result_strip(cx)))
            .children(self.filter_bar(cx))
            .child(div().flex_1().min_h_0().child(self.result_body(cx)))
            .children(
                self.results
                    .get(self.shown)
                    .filter(|result| !result.messages.is_empty())
                    .map(|result| {
                        div()
                            .flex_none()
                            .border_t_1()
                            .border_color(Theme::of(cx).palette.strong_border)
                            .px(size::PADDING)
                            .child(server_messages(&result.messages, cx))
                    }),
            )
            .child(self.footer(cx));
        let editor = div().flex().size_full().child(self.rail(cx)).child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .children(self.skip_warning(cx))
                .child(div().flex_1().min_h_0().child(self.editor.clone())),
        );
        let answered = !self.results.is_empty() || self.running.is_some() || self.notice.is_some();
        let body = if self.show_results && answered {
            let resized = cx.entity();
            Split::vertical(("sql-split", cx.entity_id()))
                .on_resize(move |sizes, _, cx| {
                    if let Some(height) = sizes.first().copied() {
                        resized.update(cx, |_, cx| cx.emit(SqlTabEvent::Resized(height)));
                    }
                })
                .pane(
                    Pane::new()
                        .size(self.editor_height.unwrap_or(px(EDITOR_HEIGHT)))
                        .child(editor),
                )
                .pane(Pane::new().child(results))
                .into_any_element()
        } else {
            editor.into_any_element()
        };
        div()
            .size_full()
            .on_action(
                cx.listener(|tab, _: &keymap::PinResult, _, cx| tab.toggle_pin(tab.shown, cx)),
            )
            .on_action(
                cx.listener(|tab, _: &keymap::FormatScript, window, cx| tab.format(window, cx)),
            )
            .child(body)
    }
}
