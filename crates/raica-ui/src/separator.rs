use gpui::{App, IntoElement, RenderOnce, Styled, Window, div};

use crate::theme::{Surface, Theme, size};

#[derive(Default, IntoElement)]
pub struct Separator {
    surface: Surface,
}

impl Separator {
    pub fn new() -> Self {
        Self {
            surface: Surface::Toolbar,
        }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }
}

impl RenderOnce for Separator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        div()
            .flex_none()
            .w(size::BORDER)
            .h(size::separator(cx))
            .mx(size::SEPARATOR_MARGIN)
            .bg(Theme::of(cx).surface(self.surface).field_border)
    }
}
