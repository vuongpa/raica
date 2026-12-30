use std::rc::Rc;

use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _,
};
use raica_ui::{
    Badge, Button, Dialog, InputState, TextField, WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{connections::Target, i18n::tr, workbench::environment_tone};

const PREVIEW_LIMIT: usize = 200;

pub struct Confirmation {
    pub target: Option<Target>,
    pub title: SharedString,
    pub message: SharedString,
    pub statements: Vec<String>,
    pub ok_text: SharedString,
    pub danger: bool,
}

fn terminated(statement: &str) -> String {
    format!("{};", statement.trim_end().trim_end_matches(';'))
}

pub fn preview(statements: &[String], cx: &App) -> impl IntoElement + use<> {
    let theme = Theme::of(cx);
    let hidden = statements.len().saturating_sub(PREVIEW_LIMIT);
    let text = statements
        .iter()
        .take(PREVIEW_LIMIT)
        .map(|statement| terminated(statement))
        .collect::<Vec<_>>()
        .join("\n");
    div()
        .id("statement-preview")
        .max_h(size::dialog_width(cx) * 0.6)
        .overflow_y_scroll()
        .p(size::PADDING)
        .border_1()
        .border_color(theme.palette.strong_border)
        .rounded(theme.shape.radius)
        .bg(theme.palette.content_color)
        .font_family(theme.code_font.clone())
        .child(text)
        .when(hidden > 0, |this| {
            this.child(
                div()
                    .text_color(theme.palette.hint)
                    .child(tr(cx).more_statements(hidden as u64)),
            )
        })
}

pub fn target_line(target: &Target) -> impl IntoElement + use<> {
    div()
        .flex()
        .items_center()
        .gap(size::GAP)
        .children(environment_tone(target.environment).map(|tone| {
            Badge::new(target.environment.label().to_uppercase())
                .tone(tone)
                .solid()
        }))
        .child(div().child(target.name.clone()))
        .child(div().min_w_0().truncate().child(target.endpoint.clone()))
}

pub fn confirm(
    confirmation: Confirmation,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
) {
    let confirmation = Rc::new(confirmation);
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let ok = Button::new("confirm-ok")
            .label(confirmation.ok_text.clone())
            .on_click({
                let on_ok = on_ok.clone();
                move |_, window, cx| {
                    window.close_dialog(cx);
                    on_ok(window, cx);
                }
            });
        let ok = if confirmation.danger {
            ok.danger()
        } else {
            ok.primary()
        };
        let entered = on_ok.clone();
        dialog
            .title(confirmation.title.clone())
            .width(size::dialog_width(cx))
            .on_confirm({
                let danger = confirmation.danger;
                move |window, cx| {
                    if danger {
                        return false;
                    }
                    entered(window, cx);
                    true
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(size::GAP)
                    .children(confirmation.target.as_ref().map(target_line))
                    .child(div().child(confirmation.message.clone()))
                    .when(!confirmation.statements.is_empty(), |this| {
                        this.child(preview(&confirmation.statements, cx))
                    }),
            )
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("confirm-cancel")
                            .label(strings.cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(ok),
            )
    });
}

pub fn show_sql(
    title: impl Into<SharedString>,
    statements: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    let statements = Rc::new(statements);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let copied = statements.clone();
        dialog
            .title(title.clone())
            .width(size::dialog_width(cx) * 1.4)
            .child(preview(&statements, cx))
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(Button::new("sql-copy").label(strings.copy_sql()).on_click(
                        move |_, _, cx| {
                            let text = copied
                                .iter()
                                .map(|statement| terminated(statement))
                                .collect::<Vec<_>>()
                                .join("\n");
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        },
                    ))
                    .child(
                        Button::new("sql-close")
                            .primary()
                            .label(strings.close())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

pub fn inform(
    title: impl Into<SharedString>,
    lines: Vec<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    let title = title.into();
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        dialog
            .title(title.clone())
            .width(size::dialog_width(cx))
            .on_confirm(|_, _| true)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(size::GAP)
                    .children(lines.iter().map(|line| div().child(line.clone()))),
            )
            .footer(
                Button::new("inform-close")
                    .primary()
                    .label(tr(cx).close())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
    });
}

struct Prompt {
    input: Entity<InputState>,
    problem: Option<SharedString>,
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let danger = Theme::of(cx).ink(Tone::Danger);
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .child(TextField::new(&self.input))
            .child(
                div()
                    .min_h(size::line(cx))
                    .text_color(danger)
                    .children(self.problem.clone()),
            )
    }
}

pub fn prompt(
    title: impl Into<SharedString>,
    value: String,
    ok_text: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    accept: impl Fn(&str, &mut Window, &mut App) -> Result<(), SharedString> + 'static,
) {
    let title = title.into();
    let ok_text = ok_text.into();
    let end = value.len();
    let start = if value.ends_with(std::path::MAIN_SEPARATOR) {
        end
    } else {
        0
    };
    let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
    let form = cx.new(|_| Prompt {
        input: input.clone(),
        problem: None,
    });
    let accept = Rc::new(accept);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let accept = accept.clone();
        let target = form.clone();
        let submit = Rc::new(move |window: &mut Window, cx: &mut App| {
            let value = target.read(cx).input.read(cx).value().to_string();
            match accept(&value, window, cx) {
                Ok(()) => true,
                Err(problem) => {
                    target.update(cx, |form, cx| {
                        form.problem = Some(problem);
                        cx.notify();
                    });
                    false
                }
            }
        });
        let entered = submit.clone();
        dialog
            .title(title.clone())
            .width(size::dialog_width(cx))
            .on_confirm(move |window, cx| entered(window, cx))
            .child(form.clone())
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("prompt-cancel")
                            .label(tr(cx).cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("prompt-ok")
                            .primary()
                            .label(ok_text.clone())
                            .on_click(move |_, window, cx| {
                                if submit(window, cx) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.set_selected_range(start..end, cx);
    });
}
