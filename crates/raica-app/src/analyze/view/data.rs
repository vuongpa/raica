use std::{sync::Arc, time::Duration};

use futures::channel::oneshot;
use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
    prelude::FluentBuilder as _,
};
use raica_domain::{ConnectionId, Error, Session};
use raica_ui::{
    Button, Cell, Checkbox, Column, DataTable, DataTableEvent, Spinner, TableSource, Toolbar,
    theme::{Surface, Theme, Tone, settings, size},
};

use crate::{
    analyze::{
        data::{
            Comparison, LIMIT, Plan, Problem, Refused, RowDifference, Run, Skip, Ticks, Values,
            compare, prepare, script,
        },
        text::tr,
    },
    services::Services,
};

use super::{
    OpenScript, failure, message,
    side::{Changed, Depth, Role, Side},
};

const PROGRESS_REDRAW: Duration = Duration::from_millis(200);

#[derive(Default)]
struct Grid {
    titles: Vec<SharedString>,
    rows: Vec<(SharedString, Values)>,
}

impl TableSource for Grid {
    fn column_count(&self) -> usize {
        self.titles.len()
    }

    fn column(&self, column: usize) -> Column {
        Column::new(self.titles[column].clone())
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn cell(&self, row: usize, column: usize) -> Cell {
        let (kind, values) = &self.rows[row];
        match column.checked_sub(1) {
            None => Cell::text(kind.clone()),
            Some(index) => values[index]
                .as_ref()
                .map_or_else(Cell::null, |value| Cell::text(value.clone())),
        }
    }
}

struct Found {
    plan: Plan,
    comparison: Comparison,
    referenced: bool,
}

enum State {
    Idle,
    Running(Run),
    Refused(Refused),
    Failed(Problem),
    Done(Box<Found>),
}

pub struct DataView {
    source: Entity<Side>,
    target: Entity<Side>,
    state: State,
    ticks: Ticks,
    sessions: Vec<Arc<dyn Session>>,
    grid: Entity<DataTable<Grid>>,
    task: Option<Task<()>>,
    ticker: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenScript> for DataView {}

impl DataView {
    pub fn new(
        services: Services,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = cx.new(|cx| {
            Side::new(
                Role::Source,
                Depth::Table,
                services.clone(),
                connection,
                window,
                cx,
            )
        });
        let target = cx.new(|cx| Side::new(Role::Target, Depth::Table, services, None, window, cx));
        let grid = cx.new(|cx| DataTable::new(Grid::default(), cx));
        let mut subscriptions: Vec<Subscription> = [&source, &target]
            .map(|side| cx.subscribe(side, |view: &mut Self, _, _: &Changed, cx| view.reset(cx)))
            .into();
        subscriptions.push(cx.subscribe(&grid, |_, _, event: &DataTableEvent, cx| {
            if *event == DataTableEvent::SelectionChanged {
                cx.notify();
            }
        }));
        DataView {
            source,
            target,
            state: State::Idle,
            ticks: Ticks::default(),
            sessions: Vec::new(),
            grid,
            task: None,
            ticker: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn connection(&self, cx: &gpui::App) -> Option<ConnectionId> {
        let target = self.target.read(cx).connection;
        target.or(self.source.read(cx).connection)
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in [&self.source, &self.target] {
            side.update(cx, Side::refresh);
        }
        self.focus.focus(window, cx);
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        let State::Running(run) = &self.state else {
            return;
        };
        run.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        for session in self.sessions.clone() {
            cx.background_executor()
                .spawn(async move { session.cancel().await.ok() })
                .detach();
        }
        cx.notify();
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.task = None;
        self.ticker = None;
        self.state = State::Idle;
        cx.notify();
    }

    fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((source, from)), Some((target, to))) =
            (self.source.read(cx).table(), self.target.read(cx).table())
        else {
            return;
        };
        let run = Run::default();
        self.state = State::Running(run.clone());
        self.sessions = vec![source.clone(), target.clone()];
        self.ticks = Ticks::default();
        self.focus.focus(window, cx);
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_REDRAW).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        }));
        self.task = Some(cx.spawn(async move |this, cx| {
            let outcome = async {
                let (left, right) = (source.clone(), target.clone());
                let (prepared, referenced) = cx
                    .background_executor()
                    .spawn(async move {
                        let prepared = prepare(left.as_ref(), &from, right.as_ref(), &to).await?;
                        let referenced = !right.structure(&to).await?.references.is_empty();
                        Ok::<_, Error>((prepared, referenced))
                    })
                    .await
                    .map_err(|error| State::Failed(Problem::Server(error)))?;
                let plan = prepared.map_err(State::Refused)?;
                let (sender, receiver) = oneshot::channel();
                std::thread::spawn(move || {
                    let comparison = compare(&source, &target, &plan, &run);
                    sender.send((plan, comparison)).ok();
                });
                let (plan, comparison) = receiver
                    .await
                    .map_err(|_| State::Failed(Problem::Incomplete))?;
                let comparison = comparison.map_err(State::Failed)?;
                Ok::<_, State>(Found {
                    plan,
                    comparison,
                    referenced,
                })
            }
            .await;
            this.update(cx, |view, cx| view.finish(outcome, cx)).ok();
        }));
        cx.notify();
    }

    fn finish(&mut self, outcome: Result<Found, State>, cx: &mut Context<Self>) {
        self.ticker = None;
        self.state = match outcome {
            Ok(found) => {
                let strings = tr(cx);
                let mut titles = vec![SharedString::from(strings.difference_column())];
                titles.extend(
                    found
                        .plan
                        .columns
                        .iter()
                        .map(|column| column.name.clone().into()),
                );
                let rows = found
                    .comparison
                    .rows
                    .iter()
                    .map(|difference| {
                        let values = match difference {
                            RowDifference::Missing(values)
                            | RowDifference::Extra(values)
                            | RowDifference::Changed { source: values, .. } => values.clone(),
                        };
                        (strings.row_change(difference).into(), values)
                    })
                    .collect();
                self.grid
                    .update(cx, |grid, cx| grid.set_source(Grid { titles, rows }, cx));
                State::Done(Box::new(found))
            }
            Err(state) => state,
        };
        cx.notify();
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let target = self.target.read(cx);
        let (State::Done(found), Some(connection)) = (&self.state, target.connection) else {
            return;
        };
        let Some(content) = script(&found.plan, &found.comparison, self.ticks) else {
            return;
        };
        cx.emit(OpenScript {
            connection,
            content,
        });
    }

    fn tick(&mut self, change: impl FnOnce(&mut Ticks), cx: &mut Context<Self>) {
        change(&mut self.ticks);
        cx.notify();
    }

    fn summary(&self, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let comparison = &found.comparison;
        let entity = cx.entity();
        let [insert, update, delete, open] = std::array::from_fn(|_| entity.clone());
        let ticks = self.ticks;
        let ticked = [
            (ticks.insert, comparison.missing),
            (ticks.update, comparison.changed),
            (ticks.delete, comparison.extra),
        ]
        .into_iter()
        .any(|(ticked, count)| ticked && count > 0);
        let hint = |text: String| div().text_color(theme.palette.hint).child(text);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .px(size::PADDING)
            .py(size::TIGHT_GAP)
            .gap(size::TIGHT_GAP)
            .child(format!(
                "{} · {} · {} · {}",
                strings.row_totals(comparison.source_rows, comparison.target_rows),
                strings.missing_rows(comparison.missing),
                strings.changed_rows(comparison.changed),
                strings.extra_rows(comparison.extra),
            ))
            .children(
                found
                    .plan
                    .skipped
                    .iter()
                    .map(|(column, skip)| hint(strings.skipped(column, skip))),
            )
            .when(comparison.total() == 0, |this| {
                this.child(strings.same_data())
            })
            .when(comparison.too_many(), |this| {
                this.child(
                    div()
                        .text_color(theme.ink(Tone::Warning))
                        .child(strings.too_many(LIMIT)),
                )
            })
            .when(comparison.total() > 0 && !comparison.too_many(), |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(size::PANEL_PADDING)
                        .child(
                            Checkbox::new("tick-insert")
                                .label(strings.insert_rows(comparison.missing))
                                .checked(ticks.insert)
                                .on_change(move |ticked, _, cx| {
                                    insert.update(cx, |view, cx| {
                                        view.tick(|ticks| ticks.insert = ticked, cx)
                                    })
                                }),
                        )
                        .child(
                            Checkbox::new("tick-update")
                                .label(strings.update_rows(comparison.changed))
                                .checked(ticks.update)
                                .on_change(move |ticked, _, cx| {
                                    update.update(cx, |view, cx| {
                                        view.tick(|ticks| ticks.update = ticked, cx)
                                    })
                                }),
                        )
                        .child(
                            Checkbox::new("tick-delete")
                                .label(strings.delete_rows(comparison.extra))
                                .checked(ticks.delete)
                                .on_change(move |ticked, _, cx| {
                                    delete.update(cx, |view, cx| {
                                        view.tick(|ticks| ticks.delete = ticked, cx)
                                    })
                                }),
                        )
                        .child(
                            Button::new("data-script")
                                .dense()
                                .label(strings.open_script())
                                .disabled(!ticked)
                                .on_click(move |_, _, cx| {
                                    open.update(cx, |view, cx| view.open(cx))
                                }),
                        ),
                )
                .when(!ticked, |this| {
                    this.child(hint(strings.nothing_ticked().to_string()))
                })
                .when(ticks.delete && found.referenced, |this| {
                    this.child(
                        div()
                            .text_color(theme.ink(Tone::Warning))
                            .child(strings.referenced_warning()),
                    )
                })
                .when(
                    comparison.missing > 0
                        && found
                            .plan
                            .skipped
                            .iter()
                            .any(|(_, skip)| *skip != Skip::OnlyInSource),
                    |this| this.child(hint(strings.unfilled_note().to_string())),
                )
                .when(
                    found.plan.dialect == raica_domain::Dialect::Postgres && comparison.missing > 0,
                    |this| this.child(hint(strings.sequences_note().to_string())),
                )
            })
            .into_any_element()
    }

    fn detail(&self, found: &Found, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = self.grid.read(cx).selected_rows()?.next()?;
        let difference = found.comparison.rows.get(row)?;
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let (source, target) = match difference {
            RowDifference::Missing(source) => (Some(source), None),
            RowDifference::Extra(target) => (None, Some(target)),
            RowDifference::Changed { source, target } => (Some(source), Some(target)),
        };
        let missing = &settings(cx).grid.null_text;
        let shown = |row: Option<&Values>, index: usize| match row {
            Some(row) => row[index].clone().unwrap_or_else(|| missing.clone()),
            None => "—".to_string(),
        };
        let line = |name: String, source: String, target: String| {
            let cell = |text: String| {
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(theme.code_font.clone())
                    .child(text)
            };
            div()
                .flex()
                .gap(size::GAP)
                .px(size::PADDING)
                .child(
                    div()
                        .w(size::form_label(cx) * 1.4)
                        .flex_none()
                        .truncate()
                        .child(name),
                )
                .child(cell(source))
                .child(cell(target))
        };
        let header = line(
            strings.column().to_string(),
            strings.in_source().to_string(),
            strings.in_target().to_string(),
        )
        .text_color(theme.palette.hint);
        let border = theme.palette.strong_border;
        let marked = theme.palette.cell_range;
        let lines = found
            .plan
            .columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let differs = source
                    .zip(target)
                    .is_some_and(|(source, target)| source[index] != target[index]);
                line(
                    column.name.clone(),
                    shown(source, index),
                    shown(target, index),
                )
                .when(differs, |this| this.bg(marked))
            });
        Some(
            div()
                .id("row-detail")
                .h_1_3()
                .flex_none()
                .overflow_y_scroll()
                .border_t_1()
                .border_color(border)
                .child(header)
                .children(lines)
                .into_any_element(),
        )
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        match &self.state {
            State::Idle => message(strings.choose_both(), cx).into_any_element(),
            State::Running(run) => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(size::GAP)
                .child(Spinner::new())
                .child(strings.comparing())
                .child(strings.rows_read(run.read.load(std::sync::atomic::Ordering::Relaxed)))
                .into_any_element(),
            State::Refused(refused) => message(strings.refused(refused), cx).into_any_element(),
            State::Failed(Problem::Server(Error::Cancelled)) => {
                message(strings.stopped(), cx).into_any_element()
            }
            State::Failed(Problem::Server(error)) => failure(error, cx).into_any_element(),
            State::Failed(Problem::NullKey) => message(strings.null_key(), cx).into_any_element(),
            State::Failed(Problem::Unsorted) => message(strings.unsorted(), cx).into_any_element(),
            State::Failed(Problem::Incomplete) => {
                message(strings.incomplete(), cx).into_any_element()
            }
            State::Done(found) => {
                let summary = self.summary(found, cx);
                let detail = self.detail(found, cx);
                let border = Theme::of(cx).palette.strong_border;
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(summary)
                    .when(found.comparison.total() > 0, |this| {
                        this.child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .border_t_1()
                                .border_color(border)
                                .child(self.grid.clone()),
                        )
                        .children(detail)
                    })
                    .into_any_element()
            }
        }
    }
}

impl Render for DataView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let (source, target) = (self.source.read(cx), self.target.read(cx));
        let engines = source.engine().zip(target.engine());
        let mismatched = engines.is_some_and(|(source, target)| source != target);
        let ready = source.table().is_some() && target.table().is_some() && !mismatched;
        let running = self.is_busy();
        let entity = cx.entity();
        let stop = entity.clone();
        let mut bar = Toolbar::new(Surface::SubBar).child(
            Button::new("data-compare")
                .dense()
                .primary()
                .label(strings.compare())
                .disabled(!ready || running)
                .on_click(move |_, window, cx| {
                    entity.update(cx, |view, cx| view.compare(window, cx))
                }),
        );
        if running {
            bar = bar.child(
                Button::new("data-stop")
                    .dense()
                    .label(strings.stop())
                    .on_click(move |_, _, cx| stop.update(cx, |view, cx| view.cancel(cx))),
            );
        }
        if mismatched {
            bar = bar.child(strings.different_engines());
        }
        let body = self.body(cx);
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(self.source.clone())
            .child(self.target.clone())
            .child(bar)
            .child(body)
    }
}
