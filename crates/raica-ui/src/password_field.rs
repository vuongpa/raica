use gpui::{App, Entity, IntoElement, Pixels, RenderOnce, Window};
use gpui_base::input::InputState;

use crate::{
    icon::IconName, icon_button::icon_button, labels::Labels, text_field::TextField, theme::Surface,
};

#[derive(IntoElement)]
pub struct PasswordField {
    state: Entity<InputState>,
    surface: Surface,
    width: Option<Pixels>,
    disabled: Option<bool>,
    revealable: bool,
}

impl PasswordField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            surface: Surface::Content,
            width: None,
            disabled: None,
            revealable: true,
        }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn revealable(mut self, revealable: bool) -> Self {
        self.revealable = revealable;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }
}

impl RenderOnce for PasswordField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let masked = self.state.read(cx).presentation().is_masked();
        let labels = Labels::of(cx);
        let (icon, label) = if masked {
            (IconName::Eye, labels.show_password.clone())
        } else {
            (IconName::EyeOff, labels.hide_password.clone())
        };
        let state = self.state.clone();
        let reveal = icon_button(("reveal", state.entity_id()), icon)
            .surface(self.surface)
            .monochrome()
            .compact()
            .tooltip(label)
            .on_click(move |_, window, cx| {
                state.update(cx, |state, cx| state.toggle_masked(window, cx));
            });
        let mut field = TextField::new(&self.state).surface(self.surface);
        if self.revealable {
            field = field.suffix(reveal);
        }
        if let Some(width) = self.width {
            field = field.width(width);
        }
        if let Some(disabled) = self.disabled {
            field = field.disabled(disabled);
        }
        field
    }
}
