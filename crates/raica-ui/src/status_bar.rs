use gpui::{AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div};

use crate::theme::{Surface, Theme, size};

#[derive(Default, IntoElement)]
pub struct StatusBar {
    children: Vec<AnyElement>,
    end: Vec<AnyElement>,
}

impl StatusBar {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn end(mut self, element: impl IntoElement) -> Self {
        self.end.push(element.into_any_element());
        self
    }
}

impl ParentElement for StatusBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for StatusBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = Theme::of(cx).surface(Surface::StatusBar);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::PANEL_PADDING)
            .w_full()
            .h(size::STATUS_BAR)
            .px(size::TAB_PADDING)
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(surface.background)
            .border_t_1()
            .border_color(surface.border)
            .text_color(surface.text)
            .text_size(size::SMALL_FONT)
            .children(self.children)
            .child(div().flex_1().min_w_0())
            .children(self.end)
    }
}
