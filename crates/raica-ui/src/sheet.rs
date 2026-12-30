use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, Styled, div,
};

use crate::{
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    theme::{Surface, Theme, size},
    window_ext::WindowExt as _,
};

pub struct Sheet {
    title: SharedString,
    width: Option<Pixels>,
    body: Vec<AnyElement>,
}

impl Sheet {
    pub(crate) fn new() -> Self {
        Self {
            title: SharedString::default(),
            width: None,
            body: Vec::new(),
        }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub(crate) fn render_panel(self, cx: &App) -> AnyElement {
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Content);
        let header = theme.surface(Surface::Toolbar);
        div()
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(self.width.unwrap_or_else(|| size::sheet_width(cx)))
            .occlude()
            .flex()
            .flex_col()
            .bg(content.background)
            .border_l_1()
            .border_color(theme.palette.strong_border)
            .rounded_l(theme.shape.dialog_radius)
            .shadow(theme.shadows.dialog.clone())
            .font_family(theme.font.clone())
            .text_size(size::font(cx))
            .line_height(size::line(cx))
            .text_color(content.text)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .h(size::title_bar(cx))
                    .pl(size::TAB_PADDING)
                    .pr(size::TIGHT_GAP)
                    .rounded_tl(theme.shape.dialog_radius - size::BORDER)
                    .bg(header.background)
                    .border_b_1()
                    .border_color(header.border)
                    .text_color(header.text)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(self.title))
                    .child(
                        icon_button("sheet-close", IconName::Close)
                            .surface(Surface::Toolbar)
                            .tooltip(Labels::of(cx).close.clone())
                            .on_click(|_, window, cx| window.close_sheet(cx)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .children(self.body),
            )
            .into_any_element()
    }
}

impl ParentElement for Sheet {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}
