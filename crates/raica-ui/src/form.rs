use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
    div, prelude::FluentBuilder as _,
};

use crate::theme::{Surface, Theme, size};

enum Row {
    Field(Option<SharedString>, AnyElement),
    Note(AnyElement),
}

#[derive(Default, IntoElement)]
pub struct Form {
    label_width: Option<Pixels>,
    dense: bool,
    rows: Vec<Row>,
}

impl Form {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn label_width(mut self, width: Pixels) -> Self {
        self.label_width = Some(width);
        self
    }

    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    pub fn row(mut self, label: impl Into<SharedString>, field: impl IntoElement) -> Self {
        self.rows
            .push(Row::Field(Some(label.into()), field.into_any_element()));
        self
    }

    pub fn unlabeled(mut self, field: impl IntoElement) -> Self {
        self.rows.push(Row::Field(None, field.into_any_element()));
        self
    }

    pub fn note(mut self, note: impl IntoElement) -> Self {
        self.rows.push(Row::Note(note.into_any_element()));
        self
    }
}

impl RenderOnce for Form {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = Theme::of(cx).surface(Surface::Content).secondary;
        let width = self.label_width.unwrap_or_else(|| size::form_label(cx));
        let (height, gap) = if self.dense {
            (size::bar_control(cx), size::GAP)
        } else {
            (size::control(cx), size::DIALOG_GAP)
        };
        let rows = self.rows.into_iter().map(move |row| {
            let (label, field, note) = match row {
                Row::Field(label, field) => (label, field, false),
                Row::Note(note) => (None, note, true),
            };
            div()
                .flex()
                .items_center()
                .gap(size::TAB_PADDING + size::TIGHT_GAP)
                .map(|this| {
                    if note {
                        this.mt(-gap)
                    } else {
                        this.min_h(height)
                    }
                })
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .justify_end()
                        .w(width)
                        .text_color(secondary)
                        .children(label),
                )
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(size::GAP)
                        .child(field),
                )
        });
        div().flex().flex_col().w_full().gap(gap).children(rows)
    }
}
