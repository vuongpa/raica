use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Hsla, IntoElement, Pixels, RenderOnce, Styled,
    Transformation, Window, percentage, svg,
};

use crate::{icon::IconName, theme::size};

const TURN: Duration = Duration::from_millis(900);

#[derive(Default, IntoElement)]
pub struct Spinner {
    color: Option<Hsla>,
    size: Option<Pixels>,
}

impl Spinner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    pub fn sized(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }
}

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        svg()
            .path(IconName::Spinner.path())
            .size(self.size.unwrap_or_else(|| size::icon(cx)))
            .flex_none()
            .text_color(color)
            .with_animation("spinner", Animation::new(TURN).repeat(), |icon, delta| {
                icon.with_transformation(Transformation::rotate(percentage(delta)))
            })
    }
}
