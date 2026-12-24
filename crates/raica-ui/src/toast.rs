use std::time::Duration;

use gpui::{
    AnyElement, App, ClickEvent, InteractiveElement, IntoElement, ParentElement, SharedString,
    Styled, Window, div,
};

use crate::{
    icon::{Icon, IconName},
    icon_button::icon_button,
    labels::Labels,
    theme::{Surface, Theme, Tone, size},
};

#[derive(Clone)]
pub struct Toast {
    tone: Tone,
    message: SharedString,
}

impl Toast {
    pub fn new(tone: Tone, message: impl Into<SharedString>) -> Self {
        Self {
            tone,
            message: message.into(),
        }
    }

    pub fn info(message: impl Into<SharedString>) -> Self {
        Self::new(Tone::Accent, message)
    }

    pub fn success(message: impl Into<SharedString>) -> Self {
        Self::new(Tone::Success, message)
    }

    pub fn warning(message: impl Into<SharedString>) -> Self {
        Self::new(Tone::Warning, message)
    }

    pub fn error(message: impl Into<SharedString>) -> Self {
        Self::new(Tone::Danger, message)
    }

    pub(crate) fn lifetime(&self) -> Duration {
        match self.tone {
            Tone::Warning | Tone::Danger => Duration::from_secs(8),
            Tone::Neutral | Tone::Accent | Tone::Success => Duration::from_secs(4),
        }
    }

    pub(crate) fn render_card(
        &self,
        id: usize,
        dismiss: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Content);
        let icon = match self.tone {
            Tone::Success => IconName::Commit,
            Tone::Warning => IconName::Warning,
            Tone::Danger => IconName::Error,
            Tone::Neutral | Tone::Accent => IconName::Info,
        };
        div()
            .id(("toast", id))
            .occlude()
            .flex()
            .items_start()
            .gap(size::GAP)
            .w(size::toast_width(cx))
            .p(size::TAB_PADDING)
            .bg(content.background)
            .border_1()
            .border_color(content.field_border)
            .rounded(theme.shape.menu_radius)
            .shadow(theme.shadows.menu.clone())
            .font_family(theme.font.clone())
            .text_size(size::font(cx))
            .line_height(size::line(cx))
            .text_color(content.text)
            .child(Icon::new(icon).color(theme.ink(self.tone)))
            .child(div().flex_1().min_w_0().child(self.message.clone()))
            .child(
                icon_button(("toast-close", id), IconName::Close)
                    .compact()
                    .tooltip(Labels::of(cx).close.clone())
                    .on_click(dismiss),
            )
            .into_any_element()
    }
}
