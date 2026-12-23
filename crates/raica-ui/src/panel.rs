use gpui::{AnyElement, App, IntoElement, ParentElement, RenderOnce, Styled, Window, div};

use crate::theme::{Surface, Theme};

#[derive(Default, IntoElement)]
pub struct Panel {
    surface: Surface,
    children: Vec<AnyElement>,
}

impl Panel {
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            children: Vec::new(),
        }
    }
}

impl ParentElement for Panel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Panel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let surface = theme.surface(self.surface);
        let shape = theme.shape;
        let mut body = div()
            .flex()
            .flex_col()
            .flex_1()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .rounded(shape.panel_radius)
            .bg(surface.background)
            .text_color(surface.text)
            .shadow(theme.shadows.panel.clone())
            .children(self.children);
        let border = gpui::AbsoluteLength::from(shape.panel_border);
        let widths = &mut body.style().border_widths;
        widths.top = Some(border);
        widths.bottom = Some(border);
        widths.left = Some(border);
        widths.right = Some(border);
        div()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .p(shape.panel_gap)
            .child(body.border_color(surface.border))
    }
}
