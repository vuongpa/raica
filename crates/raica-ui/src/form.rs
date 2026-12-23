use gpui::{
    AnyElement, App, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled, Window,
    div,
};

use crate::theme::{Surface, Theme, size};

#[derive(IntoElement)]
pub struct Form {
    label_width: Pixels,
    rows: Vec<(Option<SharedString>, AnyElement)>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            label_width: size::FORM_LABEL,
            rows: Vec::new(),
        }
    }
}

impl Form {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn label_width(mut self, width: Pixels) -> Self {
        self.label_width = width;
        self
    }

    pub fn row(mut self, label: impl Into<SharedString>, field: impl IntoElement) -> Self {
        self.rows
            .push((Some(label.into()), field.into_any_element()));
        self
    }

    pub fn unlabeled(mut self, field: impl IntoElement) -> Self {
        self.rows.push((None, field.into_any_element()));
        self
    }
}

impl RenderOnce for Form {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let secondary = Theme::of(cx).surface(Surface::Content).secondary;
        let width = self.label_width;
        let rows = self.rows.into_iter().map(move |(label, field)| {
            div()
                .flex()
                .items_center()
                .gap(size::TAB_PADDING + size::TIGHT_GAP)
                .min_h(size::CONTROL)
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
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(size::GAP)
            .children(rows)
    }
}
