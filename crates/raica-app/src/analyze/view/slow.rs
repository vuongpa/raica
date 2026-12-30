use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, Task, Window, div,
};
use raica_domain::{ConnectionId, Engine, Error};
use raica_ui::{
    Button, Cell, Column, DataTable, DataTableEvent, IconName, SortDirection, Spinner, TableSource,
    Toast, Toolbar, WindowExt as _,
    theme::{Surface, Theme, Tone, size},
};

use crate::{
    analyze::{
        slow::{Blocked, Measure, Report, Statement, read},
        text::{command, tr},
    },
    services::Services,
};

use super::{
    OpenScript, failure, message,
    side::{Changed, Depth, Role, Side},
};

const PREVIEW: usize = 200;
const MEASURES: [Measure; 4] = [Measure::Calls, Measure::Total, Measure::Mean, Measure::Rows];

#[derive(Default)]
struct Listing {
    titles: Vec<SharedString>,
    measure: Measure,
    statements: Vec<Statement>,
}

impl TableSource for Listing {
    fn column_count(&self) -> usize {
        self.titles.len()
    }

    fn column(&self, column: usize) -> Column {
        let sorted = column
            .checked_sub(1)
            .is_some_and(|index| MEASURES[index] == self.measure);
        Column::new(self.titles[column].clone())
            .numeric(column > 0)
            .sort(sorted.then_some(SortDirection::Descending))
    }

    fn row_count(&self) -> usize {
        self.statements.len()
    }

    fn cell(&self, row: usize, column: usize) -> Cell {
        let statement = &self.statements[row];
        let text = match column {
            0 => statement
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(PREVIEW)
                .collect(),
            1 => format!("{:.0}", statement.calls),
            2 => format!("{:.2}", statement.total_ms),
            3 => format!("{:.2}", statement.mean_ms),
            _ => format!("{:.0}", statement.rows),
        };
        Cell::text(text)
    }
}

enum State {
    Idle,
    Loading,
    Blocked(Blocked, Engine),
    Failed(Error),
    Listed { own_only: Option<String> },
}

pub struct SlowView {
    side: Entity<Side>,
    state: State,
    measure: Measure,
    grid: Entity<DataTable<Listing>>,
    task: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenScript> for SlowView {}

impl SlowView {
    pub fn new(
        services: Services,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let side = cx.new(|cx| {
            Side::new(
                Role::Only,
                Depth::Connection,
                services,
                connection,
                window,
                cx,
            )
        });
        let grid = cx.new(|cx| DataTable::new(Listing::default(), cx));
        let subscriptions = vec![
            cx.subscribe(&side, |view: &mut Self, _, _: &Changed, cx| view.load(cx)),
            cx.subscribe(
                &grid,
                |view: &mut Self, _, event: &DataTableEvent, cx| match event {
                    DataTableEvent::HeaderClicked(column) => {
                        if let Some(measure) = column.checked_sub(1).and_then(|i| MEASURES.get(i)) {
                            view.measure = *measure;
                            view.load(cx);
                        }
                    }
                    DataTableEvent::Activated(cell) => view.open(cell.row, cx),
                    DataTableEvent::SelectionChanged => cx.notify(),
                    _ => {}
                },
            ),
        ];
        SlowView {
            side,
            state: State::Idle,
            measure: Measure::default(),
            grid,
            task: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn connection(&self, cx: &gpui::App) -> Option<ConnectionId> {
        self.side.read(cx).connection
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.side.update(cx, Side::refresh);
        self.focus.focus(window, cx);
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.state, State::Loading)
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.side.read(cx).session.clone() {
            cx.background_executor()
                .spawn(async move { session.cancel().await.ok() })
                .detach();
        }
        self.task = None;
        self.state = State::Idle;
        cx.notify();
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.side.read(cx).session.clone() else {
            self.task = None;
            self.state = State::Idle;
            return cx.notify();
        };
        let measure = self.measure;
        let engine = session.engine();
        self.state = State::Loading;
        self.task = Some(cx.spawn(async move |this, cx| {
            let report = cx
                .background_executor()
                .spawn(async move { read(session.as_ref(), measure).await })
                .await;
            this.update(cx, |view, cx| {
                view.state = match report {
                    Ok(Report::Listed {
                        statements,
                        own_only,
                    }) => {
                        let strings = tr(cx);
                        let titles = [
                            strings.statement(),
                            strings.calls(),
                            strings.total_time(),
                            strings.mean_time(),
                            strings.rows(),
                        ]
                        .map(SharedString::from)
                        .into();
                        view.grid.update(cx, |grid, cx| {
                            grid.set_source(
                                Listing {
                                    titles,
                                    measure,
                                    statements,
                                },
                                cx,
                            )
                        });
                        State::Listed { own_only }
                    }
                    Ok(Report::Blocked(blocked)) => State::Blocked(blocked, engine),
                    Err(error) => State::Failed(error),
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn open(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(connection) = self.side.read(cx).connection else {
            return;
        };
        let Some(statement) = self.grid.read(cx).source().statements.get(row) else {
            return;
        };
        let content = statement.open.clone();
        cx.emit(OpenScript {
            connection,
            content,
        });
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        match &self.state {
            State::Idle => message(strings.connection(), cx).into_any_element(),
            State::Loading => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .child(Spinner::new())
                .into_any_element(),
            State::Failed(error) => failure(error, cx).into_any_element(),
            State::Blocked(blocked, engine) => {
                let fix = command(blocked, *engine);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(size::PANEL_PADDING)
                    .p(size::PANEL_PADDING)
                    .child(
                        div()
                            .max_w(size::dialog_width(cx))
                            .child(strings.blocked(blocked)),
                    )
                    .children(fix.map(|fix| {
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(size::GAP)
                            .child(div().font_family(theme.code_font.clone()).child(fix))
                            .child(
                                Button::new("copy-fix")
                                    .icon(IconName::Copy)
                                    .label(strings.copy_command())
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            fix.to_string(),
                                        ));
                                        window.toast(Toast::success(tr(cx).copied()), cx);
                                    }),
                            )
                    }))
                    .into_any_element()
            }
            State::Listed { own_only } => {
                let empty = self.grid.read(cx).source().statements.is_empty();
                let notice = own_only.as_ref().map(|user| {
                    div()
                        .flex_none()
                        .px(size::PADDING)
                        .py(size::TIGHT_GAP)
                        .text_color(theme.ink(Tone::Warning))
                        .child(strings.own_only(user))
                });
                let content = if empty {
                    message(strings.no_statements(), cx)
                } else {
                    div().flex_1().min_h_0().child(self.grid.clone())
                };
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .children(notice)
                    .child(content)
                    .into_any_element()
            }
        }
    }
}

impl Render for SlowView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let entity = cx.entity();
        let reload = entity.clone();
        let selected = self
            .grid
            .read(cx)
            .selected_rows()
            .and_then(|mut rows| rows.next());
        let listed = matches!(self.state, State::Listed { .. });
        let connected = self.side.read(cx).session.is_some();
        let bar = Toolbar::new(Surface::SubBar)
            .child(
                Button::new("slow-reload")
                    .dense()
                    .icon(IconName::Refresh)
                    .label(strings.reload())
                    .disabled(!connected || self.is_busy())
                    .on_click(move |_, _, cx| reload.update(cx, |view, cx| view.load(cx))),
            )
            .child(
                Button::new("slow-open")
                    .dense()
                    .icon(IconName::Terminal)
                    .label(strings.open_in_editor())
                    .disabled(!listed || selected.is_none())
                    .on_click(move |_, _, cx| {
                        entity.update(cx, |view, cx| {
                            if let Some(row) = selected {
                                view.open(row, cx)
                            }
                        })
                    }),
            );
        let body = self.body(cx);
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(self.side.clone())
            .child(bar)
            .child(body)
    }
}
