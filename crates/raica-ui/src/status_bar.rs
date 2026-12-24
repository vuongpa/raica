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
            .flex_wrap()
            .items_center()
            .gap_x(size::PANEL_PADDING)
            .w_full()
            .min_h(size::status_bar(cx))
            .px(size::TAB_PADDING)
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(surface.background)
            .border_t_1()
            .border_color(surface.border)
            .text_color(surface.text)
            .text_size(size::small_font(cx))
            .children(self.children)
            .child(div().flex_1().min_w_0())
            .children(
                self.end
                    .into_iter()
                    .map(|element| div().flex().min_w_0().ml_auto().child(element)),
            )
    }
}
