use std::{collections::HashMap, rc::Rc};

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Subscription, Window, div,
};
use raica_domain::{
    Engine, Refusal,
    sql::{ParameterValue, bind, parameters},
};
use raica_ui::{
    Button, Dialog, Form, InputEvent, InputState, Segmented, TextField, WindowExt as _,
    theme::{Theme, Tone, size},
};

use super::{Placement, SqlTab};
use crate::{
    connections::Target,
    dialogs::{preview, target_line},
    i18n::tr,
    sql::plan::Segment,
};

const TEXT: usize = 0;
const NULL: usize = 1;
const RAW: usize = 2;

#[derive(Clone, Copy)]
pub(super) enum Then {
    Run(Placement),
    Explain,
}

struct Field {
    name: String,
    kind: usize,
    input: Entity<InputState>,
}

struct ParameterForm {
    target: Target,
    engine: Engine,
    segments: Vec<Segment>,
    fields: Vec<Field>,
    _subscriptions: Vec<Subscription>,
}

impl ParameterForm {
    fn values(&self, cx: &App) -> HashMap<String, ParameterValue> {
        self.fields
            .iter()
            .map(|field| {
                let typed = field.input.read(cx).value().to_string();
                let value = match field.kind {
                    NULL => ParameterValue::Null,
                    RAW => ParameterValue::Raw(typed),
                    _ => ParameterValue::Text(typed),
                };
                (field.name.clone(), value)
            })
            .collect()
    }

    fn bound(&self, cx: &App) -> Result<Vec<Segment>, Refusal> {
        let values = self.values(cx);
        self.segments
            .iter()
            .map(|segment| {
                let text = bind(&segment.text, self.engine.dialect(), &values)?;
                let template = (text != segment.text).then(|| segment.text.clone());
                Ok(Segment {
                    text,
                    template,
                    ..segment.clone()
                })
            })
            .collect()
    }

    fn choose(&mut self, index: usize, kind: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.fields[index].kind = kind;
        if kind != NULL {
            self.fields[index]
                .input
                .update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }
}

impl Render for ParameterForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let danger = Theme::of(cx).ink(Tone::Danger);
        let form = cx.entity();
        let rows = self
            .fields
            .iter()
            .enumerate()
            .fold(Form::new(), |rows, (index, field)| {
                let form = form.clone();
                let kinds = Segmented::new(("parameter-kind", index))
                    .item(strings.parameter_text())
                    .item("NULL")
                    .item(strings.parameter_raw())
                    .selected(field.kind)
                    .on_select(move |kind, window, cx| {
                        form.update(cx, |form, cx| form.choose(index, kind, window, cx))
                    });
                rows.row(
                    format!(":{}", field.name),
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(size::GAP)
                        .child(kinds)
                        .child(
                            div().flex_1().min_w_0().child(
                                TextField::new(&field.input)
                                    .code()
                                    .disabled(field.kind == NULL),
                            ),
                        ),
                )
            });
        let body = div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .child(target_line(&self.target))
            .child(rows);
        let outcome = match self.bound(cx) {
            Ok(segments) => {
                let statements: Vec<String> =
                    segments.into_iter().map(|segment| segment.text).collect();
                preview(&statements, cx).into_any_element()
            }
            Err(refusal) => div()
                .text_color(danger)
                .child(strings.refusal(&refusal))
                .into_any_element(),
        };
        body.child(
            div()
                .flex()
                .flex_col()
                .h(size::dialog_rows(cx, 4.))
                .child(outcome),
        )
    }
}

impl SqlTab {
    pub(super) fn with_values(
        &mut self,
        segments: Vec<Segment>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine(cx);
        let mut names: Vec<String> = Vec::new();
        for segment in &segments {
            match parameters(&segment.text, engine.dialect()) {
                Ok(found) => {
                    for parameter in found {
                        if !names.contains(&parameter.name) {
                            names.push(parameter.name);
                        }
                    }
                }
                Err(refusal) => return self.refuse(refusal, cx),
            }
        }
        if names.is_empty() {
            return self.proceed(segments, then, window, cx);
        }
        let Some(target) = self.hub.read(cx).profile(self.connection).map(Target::from) else {
            return self.refuse(Refusal::UnknownConnection, cx);
        };
        self.ask_values(target, names, segments, then, window, cx);
    }

    fn proceed(
        &mut self,
        segments: Vec<Segment>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match then {
            Then::Run(placement) => self.run_segments(segments, placement, window, cx),
            Then::Explain => self.explain_segment(segments, window, cx),
        }
    }

    fn ask_values(
        &mut self,
        target: Target,
        names: Vec<String>,
        segments: Vec<Segment>,
        then: Then,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine(cx);
        let connection = self.connection;
        let remembered: Vec<Option<ParameterValue>> = names
            .iter()
            .map(|name| {
                self.hub
                    .read(cx)
                    .parameter_values
                    .get(&(connection, name.clone()))
                    .cloned()
            })
            .collect();
        let form = cx.new(|cx| {
            let mut subscriptions = Vec::new();
            let fields = names
                .into_iter()
                .zip(remembered)
                .map(|(name, last)| {
                    let (kind, typed) = match last {
                        Some(ParameterValue::Text(text)) => (TEXT, text),
                        Some(ParameterValue::Raw(raw)) => (RAW, raw),
                        Some(ParameterValue::Null) => (NULL, String::new()),
                        None => (TEXT, String::new()),
                    };
                    let input = cx.new(|cx| InputState::new(window, cx).default_value(typed));
                    subscriptions.push(cx.subscribe(&input, |_, _, event, cx| {
                        if matches!(event, InputEvent::Change) {
                            cx.notify();
                        }
                    }));
                    Field { name, kind, input }
                })
                .collect();
            ParameterForm {
                target,
                engine,
                segments,
                fields,
                _subscriptions: subscriptions,
            }
        });
        let tab = cx.entity();
        let entered = form.clone();
        let submit = Rc::new(move |window: &mut Window, cx: &mut App| {
            let Ok(segments) = entered.read(cx).bound(cx) else {
                return;
            };
            let values = entered.read(cx).values(cx);
            window.close_dialog(cx);
            tab.update(cx, |tab, cx| {
                tab.hub.update(cx, |hub, _| {
                    hub.parameter_values.extend(
                        values
                            .into_iter()
                            .map(|(name, value)| ((connection, name), value)),
                    )
                });
                tab.activate(window, cx);
                tab.proceed(segments, then, window, cx);
            });
        });
        let shown = form.clone();
        window.open_dialog(cx, move |dialog: Dialog, _, cx| {
            let strings = tr(cx);
            let entered = submit.clone();
            let clicked = submit.clone();
            dialog
                .title(strings.parameters_title())
                .width(size::dialog_width(cx) * 1.2)
                .on_confirm(move |window, cx| {
                    entered(window, cx);
                    false
                })
                .child(shown.clone())
                .footer(
                    div()
                        .flex()
                        .gap(size::BAR_GAP)
                        .child(
                            Button::new("parameters-cancel")
                                .label(strings.cancel())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("parameters-run")
                                .primary()
                                .label(match then {
                                    Then::Run(_) => strings.parameters_run(),
                                    Then::Explain => strings.parameters_explain(),
                                })
                                .on_click(move |_, window, cx| clicked(window, cx)),
                        ),
                )
        });
        if let Some(first) = form
            .read(cx)
            .fields
            .first()
            .map(|field| field.input.clone())
        {
            first.update(cx, |input, cx| input.focus(window, cx));
        }
    }
}
