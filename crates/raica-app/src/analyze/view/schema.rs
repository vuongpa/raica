use std::ops::Range;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, FocusHandle,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
    prelude::FluentBuilder as _, uniform_list,
};
use raica_domain::{ConnectionId, Error};
use raica_ui::{
    Badge, Button, Checkbox, Spinner, Toolbar,
    theme::{Surface, Theme, Tone, size},
};

use crate::{
    analyze::{
        schema::{Change, Difference, diff, read, script},
        text::tr,
    },
    dialogs,
    services::Services,
};

use super::{
    OpenScript, failure, message,
    side::{Changed, Depth, Role, Side},
};

struct Found {
    differences: Vec<Difference>,
    ticked: Vec<bool>,
    selected: Option<usize>,
}

enum State {
    Idle,
    Running,
    Failed(Error),
    Done(Found),
}

pub struct SchemaView {
    source: Entity<Side>,
    target: Entity<Side>,
    state: State,
    task: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenScript> for SchemaView {}

impl SchemaView {
    pub fn new(
        services: Services,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let source = cx.new(|cx| {
            Side::new(
                Role::Source,
                Depth::Schema,
                services.clone(),
                connection,
                window,
                cx,
            )
        });
        let target =
            cx.new(|cx| Side::new(Role::Target, Depth::Schema, services, None, window, cx));
        let subscriptions = [&source, &target]
            .map(|side| cx.subscribe(side, |view: &mut Self, _, _: &Changed, cx| view.reset(cx)))
            .into();
        SchemaView {
            source,
            target,
            state: State::Idle,
            task: None,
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
        matches!(self.state, State::Running)
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        for side in [&self.source, &self.target] {
            if let Some(session) = side.read(cx).session.clone() {
                cx.background_executor()
                    .spawn(async move { session.cancel().await.ok() })
                    .detach();
            }
        }
        self.reset(cx);
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.state = State::Idle;
        cx.notify();
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        let (Some((source, from)), Some((target, to))) =
            (self.source.read(cx).schema(), self.target.read(cx).schema())
        else {
            return;
        };
        self.state = State::Running;
        self.task = Some(cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let engine = target.engine();
                    let wanted = read(source, from).await?;
                    let current = read(target, to.clone()).await?;
                    Ok::<_, Error>(diff(engine.dialect(), &wanted, &current, &to))
                })
                .await;
            this.update(cx, |view, cx| {
                view.state = match outcome {
                    Ok(differences) => State::Done(Found {
                        ticked: differences
                            .iter()
                            .map(Difference::ticked_by_default)
                            .collect(),
                        differences,
                        selected: None,
                    }),
                    Err(error) => State::Failed(error),
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        let target = self.target.read(cx);
        let (State::Done(found), Some(connection)) = (&self.state, target.connection) else {
            return;
        };
        cx.emit(OpenScript {
            connection,
            content: script(&found.differences, &found.ticked),
        });
    }

    fn update_found(&mut self, change: impl FnOnce(&mut Found), cx: &mut Context<Self>) {
        if let State::Done(found) = &mut self.state {
            change(found);
            cx.notify();
        }
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let State::Done(found) = &self.state else {
            return None;
        };
        let difference = found.differences.get(index)?;
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let tick = cx.entity();
        let pick = cx.entity();
        let tone = match difference.change {
            Change::Missing => Tone::Success,
            Change::Extra => Tone::Danger,
            Change::Changed => Tone::Warning,
        };
        let name = if difference.table == difference.name {
            difference.name.clone()
        } else {
            format!("{}.{}", difference.table, difference.name)
        };
        Some(
            div()
                .id(("difference", index))
                .flex()
                .items_center()
                .gap(size::GAP)
                .w_full()
                .h(size::bar_control(cx))
                .px(size::PADDING)
                .border_b_1()
                .border_color(theme.palette.grid_line)
                .when(found.selected == Some(index), |this| {
                    this.bg(theme.palette.cell_range)
                })
                .child(
                    Checkbox::new(("tick", index))
                        .checked(found.ticked[index])
                        .disabled(difference.steps.is_empty())
                        .on_change(move |ticked, _, cx| {
                            tick.update(cx, |view, cx| {
                                view.update_found(|found| found.ticked[index] = ticked, cx)
                            })
                        }),
                )
                .child(
                    div()
                        .w(size::form_label(cx) * 0.5)
                        .flex_none()
                        .text_color(theme.ink(tone))
                        .child(strings.change(difference.change)),
                )
                .child(
                    div()
                        .w(size::form_label(cx) * 1.4)
                        .flex_none()
                        .child(strings.object(difference.object)),
                )
                .child(div().flex_none().max_w_1_2().truncate().child(name))
                .children(
                    difference
                        .destructive
                        .then(|| Badge::new(strings.destructive()).tone(Tone::Danger)),
                )
                .children(difference.reason.as_ref().map(|reason| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.palette.hint)
                        .child(strings.reason(reason))
                }))
                .on_click(move |_, _, cx| {
                    pick.update(cx, |view, cx| {
                        view.update_found(|found| found.selected = Some(index), cx)
                    })
                })
                .into_any_element(),
        )
    }

    fn detail(&self, found: &Found, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let Some(difference) = found
            .selected
            .and_then(|selected| found.differences.get(selected))
        else {
            return div()
                .p(size::PADDING)
                .text_color(theme.palette.hint)
                .child(strings.pick_difference())
                .into_any_element();
        };
        let side = |title: &'static str, definition: &Option<String>| {
            div()
                .flex_1()
                .min_w_0()
                .child(div().text_color(theme.palette.hint).child(title))
                .child(
                    div()
                        .font_family(theme.code_font.clone())
                        .child(definition.clone().unwrap_or_else(|| "—".to_string())),
                )
        };
        let statements: Vec<String> = difference
            .steps
            .iter()
            .map(|step| step.sql.clone())
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .p(size::PADDING)
            .children(
                difference
                    .reason
                    .as_ref()
                    .map(|reason| div().child(strings.reason(reason))),
            )
            .child(
                div()
                    .flex()
                    .gap(size::PANEL_PADDING)
                    .child(side(strings.in_source(), &difference.source))
                    .child(side(strings.in_target(), &difference.target)),
            )
            .when(!statements.is_empty(), |this| {
                this.child(
                    div()
                        .text_color(theme.palette.hint)
                        .child(strings.statements()),
                )
                .child(dialogs::preview(&statements, cx))
            })
            .into_any_element()
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let strings = tr(cx);
        match &self.state {
            State::Idle => message(strings.choose_both(), cx).into_any_element(),
            State::Running => div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(size::GAP)
                .child(Spinner::new())
                .child(strings.comparing())
                .into_any_element(),
            State::Failed(error) => failure(error, cx).into_any_element(),
            State::Done(found) if found.differences.is_empty() => {
                message(strings.no_differences(), cx).into_any_element()
            }
            State::Done(found) => {
                let count = found.differences.len();
                let border = Theme::of(cx).palette.strong_border;
                let detail = self.detail(found, cx);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "differences",
                            count,
                            cx.processor(|view, range: Range<usize>, _, cx| {
                                range
                                    .filter_map(|index| view.row(index, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .flex_1()
                        .min_h_0(),
                    )
                    .child(
                        div()
                            .id("difference-detail")
                            .h_2_5()
                            .flex_none()
                            .overflow_y_scroll()
                            .border_t_1()
                            .border_color(border)
                            .child(detail),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for SchemaView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let (source, target) = (self.source.read(cx), self.target.read(cx));
        let engines = source.engine().zip(target.engine());
        let mismatched = engines.is_some_and(|(source, target)| source != target);
        let ready = source.schema().is_some() && target.schema().is_some() && !mismatched;
        let running = self.is_busy();
        let entity = cx.entity();
        let compare = entity.clone();
        let stop = entity.clone();
        let mut bar = Toolbar::new(Surface::SubBar).child(
            Button::new("schema-compare")
                .dense()
                .primary()
                .label(strings.compare())
                .disabled(!ready || running)
                .on_click(move |_, _, cx| compare.update(cx, |view, cx| view.compare(cx))),
        );
        if running {
            bar = bar.child(
                Button::new("schema-stop")
                    .dense()
                    .label(strings.stop())
                    .on_click(move |_, _, cx| stop.update(cx, |view, cx| view.cancel(cx))),
            );
        }
        if mismatched {
            bar = bar.child(strings.different_engines());
        }
        if let State::Done(found) = &self.state
            && !found.differences.is_empty()
        {
            let ticked = found.ticked.iter().filter(|ticked| **ticked).count();
            bar = bar.end(
                div()
                    .flex()
                    .items_center()
                    .gap(size::GAP)
                    .child(strings.schema_summary(found.differences.len(), ticked))
                    .child(
                        Button::new("schema-script")
                            .dense()
                            .label(strings.open_script())
                            .disabled(ticked == 0)
                            .on_click(move |_, _, cx| entity.update(cx, |view, cx| view.open(cx))),
                    ),
            );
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
