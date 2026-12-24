use gpui::{
    App, FontWeight, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder as _,
};

use crate::theme::{Surface, Theme, Tone, size};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BadgeStyle {
    #[default]
    Soft,
    Solid,
    Outline,
}

#[derive(IntoElement)]
pub struct Badge {
    text: SharedString,
    tone: Tone,
    style: BadgeStyle,
}

impl Badge {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            tone: Tone::Neutral,
            style: BadgeStyle::Soft,
        }
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    pub fn solid(mut self) -> Self {
        self.style = BadgeStyle::Solid;
        self
    }

    pub fn outline(mut self) -> Self {
        self.style = BadgeStyle::Outline;
        self
    }
}

impl RenderOnce for Badge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let tone = theme.tone(self.tone);
        let content = theme.surface(Surface::Content);
        let (background, text, border) = match self.style {
            BadgeStyle::Soft => (Some(tone.soft), tone.soft_text, tone.soft),
            BadgeStyle::Solid if self.tone == Tone::Warning => {
                (Some(tone.solid), tone.soft_text, tone.solid)
            }
            BadgeStyle::Solid => (Some(tone.solid), theme.palette.on_accent, tone.solid),
            BadgeStyle::Outline => (None, content.text, content.border),
        };
        div()
            .flex_none()
            .px(size::FIELD_PADDING)
            .rounded(theme.shape.radius)
            .border_1()
            .border_color(border)
            .when_some(background, |this, background| this.bg(background))
            .text_color(text)
            .text_size(size::small_font(cx))
            .line_height(size::line(cx))
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .child(self.text)
    }
}
