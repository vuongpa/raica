use std::rc::Rc;

use gpui::{
    AnyElement, App, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    theme::{Surface, Theme, size},
    window_ext::WindowExt as _,
};

pub(crate) type Confirm = Rc<dyn Fn(&mut Window, &mut App) -> bool>;
pub(crate) type Cancel = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct Dialog {
    title: SharedString,
    width: Option<Pixels>,
    body: Vec<AnyElement>,
    footer_start: Vec<AnyElement>,
    footer_end: Vec<AnyElement>,
    flush: bool,
    pub(crate) dismissable: bool,
    pub(crate) on_confirm: Option<Confirm>,
    pub(crate) on_cancel: Option<Cancel>,
}

impl Dialog {
    pub(crate) fn new() -> Self {
        Self {
            title: SharedString::default(),
            width: None,
            body: Vec::new(),
            footer_start: Vec::new(),
            footer_end: Vec::new(),
            flush: false,
            dismissable: true,
            on_confirm: None,
            on_cancel: None,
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

    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    pub fn footer(mut self, element: impl IntoElement) -> Self {
        self.footer_end.push(element.into_any_element());
        self
    }

    pub fn footer_start(mut self, element: impl IntoElement) -> Self {
        self.footer_start.push(element.into_any_element());
        self
    }

    pub fn dismissable(mut self, dismissable: bool) -> Self {
        self.dismissable = dismissable;
        self
    }

    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) -> bool + 'static) -> Self {
        self.on_confirm = Some(Rc::new(handler));
        self
    }

    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Rc::new(handler));
        self
    }

    pub(crate) fn render_panel(self, id: usize, window: &Window, cx: &App) -> AnyElement {
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Content);
        let header = theme.surface(Surface::Toolbar);
        let frame = theme.surface(Surface::Frame);
        let viewport = window.viewport_size();
        let on_cancel = self.on_cancel.clone();
        let has_footer = !self.footer_start.is_empty() || !self.footer_end.is_empty();
        let inner_radius = theme.shape.dialog_radius - size::BORDER;
        div()
            .id(("dialog-panel", id))
            .occlude()
            .flex()
            .flex_col()
            .w(self.width.unwrap_or_else(|| size::dialog_width(cx)))
            .max_w(viewport.width - size::PANEL_PADDING * 2.)
            .max_h(viewport.height - size::dialog_top(viewport.height) - size::toolbar(cx))
            .overflow_hidden()
            .bg(content.background)
            .border_1()
            .border_color(theme.palette.strong_border)
            .rounded(theme.shape.dialog_radius)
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
                    .h(size::dialog_header(cx))
                    .pl(size::DIALOG_PADDING)
                    .pr(size::GAP)
                    .rounded_t(inner_radius)
                    .bg(header.background)
                    .border_b_1()
                    .border_color(header.border)
                    .text_color(header.text)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(self.title))
                    .when(self.dismissable, |this| {
                        this.child(
                            icon_button(("dialog-close", id), IconName::Close)
                                .surface(Surface::Toolbar)
                                .tooltip(Labels::of(cx).close.clone())
                                .on_click(move |_, window, cx| {
                                    if let Some(cancel) = &on_cancel {
                                        cancel(window, cx);
                                    }
                                    window.close_dialog(cx);
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .id(("dialog-body", id))
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(!self.flush, |this| {
                        this.p(size::DIALOG_PADDING).gap(size::DIALOG_GAP)
                    })
                    .children(self.body),
            )
            .when(has_footer, |this| {
                this.child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(size::GAP)
                        .px(size::DIALOG_PADDING)
                        .py(size::PANEL_PADDING)
                        .rounded_b(inner_radius)
                        .bg(frame.background)
                        .border_t_1()
                        .border_color(frame.border)
                        .children(self.footer_start)
                        .child(div().flex_1())
                        .children(self.footer_end),
                )
            })
            .into_any_element()
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}
