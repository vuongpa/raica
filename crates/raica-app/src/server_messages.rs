use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, prelude::FluentBuilder as _,
};
use raica_domain::{ServerMessages, Severity};
use raica_ui::theme::{Theme, Tone, size};

use crate::i18n::tr;

const LINES_SHOWN: f32 = 6.;

fn level(severity: Severity) -> (&'static str, Option<Tone>) {
    match severity {
        Severity::Info => ("INFO", None),
        Severity::Notice => ("NOTICE", None),
        Severity::Warning => ("WARNING", Some(Tone::Warning)),
        Severity::Error => ("ERROR", Some(Tone::Danger)),
    }
}

pub fn server_messages(messages: &ServerMessages, cx: &App) -> impl IntoElement + use<> {
    let theme = Theme::of(cx);
    let lines = messages.kept.iter().map(|message| {
        let (word, tone) = level(message.severity);
        let head = match message.code.as_str() {
            "" => format!("{word}:"),
            code => format!("{word} {code}:"),
        };
        div()
            .flex()
            .items_start()
            .gap(size::GAP)
            .child(
                div()
                    .flex_none()
                    .text_color(tone.map_or(theme.palette.hint, |tone| theme.ink(tone)))
                    .child(head),
            )
            .child(div().flex_1().min_w_0().child(message.text.clone()))
    });
    div()
        .id("server-messages")
        .flex_none()
        .max_h(size::LINE * LINES_SHOWN)
        .overflow_y_scroll()
        .px(size::PADDING)
        .py(size::TIGHT_GAP)
        .font_family(theme.code_font.clone())
        .children(lines)
        .when(messages.dropped > 0, |this| {
            this.child(
                div()
                    .text_color(theme.palette.hint)
                    .child(tr(cx).more_messages(messages.dropped)),
            )
        })
}
