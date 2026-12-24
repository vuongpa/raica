use gpui::{AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div};

use crate::theme::{Surface, Theme, size};

#[derive(Default, IntoElement)]
pub struct Rail {
    children: Vec<AnyElement>,
}

impl Rail {
    pub fn new() -> Self {
        Self::default()
    }
}

impl ParentElement for Rail {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Rail {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = Theme::of(cx).surface(Surface::Frame);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(size::TIGHT_GAP)
            .w(size::rail(cx))
            .h_full()
            .py(size::GHOST_PADDING)
            .bg(surface.background)
            .border_r_1()
            .border_color(surface.border)
            .text_color(surface.text)
            .children(self.children)
    }
}
