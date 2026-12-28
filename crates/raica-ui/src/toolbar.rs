use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div,
    prelude::FluentBuilder as _,
};

use crate::theme::{Surface, Theme, size};

#[derive(IntoElement)]
pub struct Toolbar {
    surface: Surface,
    children: Vec<AnyElement>,
    end: Vec<AnyElement>,
}

impl Toolbar {
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            children: Vec::new(),
            end: Vec::new(),
        }
    }

    pub fn end(mut self, element: impl IntoElement) -> Self {
        self.end.push(element.into_any_element());
        self
    }
}

impl ParentElement for Toolbar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Toolbar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = Theme::of(cx).surface(self.surface);
        let height = match self.surface {
            Surface::Toolbar => size::toolbar(cx),
            _ => size::sub_bar(cx),
        };
        let above = matches!(self.surface, Surface::Footer | Surface::StatusBar);
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(size::BAR_GAP)
            .w_full()
            .min_h(height)
            .px(size::FIELD_PADDING)
            .overflow_hidden()
            .whitespace_nowrap()
            .bg(surface.background)
            .border_color(surface.field_border)
            .when(above, |this| this.border_t_1())
            .when(!above, |this| this.border_b_1())
            .text_color(surface.text)
            .children(self.children)
            .when(!self.end.is_empty(), |this| {
                this.child(div().flex_1().min_w_0())
            })
            .children(
                self.end
                    .into_iter()
                    .map(|element| div().flex().min_w_0().ml_auto().child(element)),
            )
    }
}
