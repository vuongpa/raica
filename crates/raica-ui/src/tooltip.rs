use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div,
};

use crate::{
    theme::{Theme, size},
    window_ext::has_menu,
};

type Content = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub struct Tooltip {
    content: Content,
}

impl Tooltip {
    pub fn text(
        text: impl Into<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let text = text.into();
        Self::element(move |_, _| text.clone().into_any_element())
    }

    pub fn element(
        content: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        let content: Content = Rc::new(content);
        move |_, cx| {
            let content = content.clone();
            cx.new(|_| Tooltip { content }).into()
        }
    }
}

impl Render for Tooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if has_menu(window, cx) {
            return div();
        }
        let content = (self.content)(window, cx);
        let theme = Theme::of(cx);
        div().pt(size::GAP).pl(size::GAP).child(
            div()
                .max_w(size::menu_max_width(cx))
                .px(size::FIELD_PADDING)
                .py(size::TIGHT_GAP)
                .rounded(theme.shape.radius)
                .bg(theme.palette.tooltip_background)
                .text_color(theme.palette.tooltip_text)
                .font_family(theme.font.clone())
                .text_size(size::font(cx))
                .line_height(size::line(cx))
                .child(content),
        )
    }
}
