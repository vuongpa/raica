use gpui::{
    App, Edges, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    RenderOnce, Styled, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::input::{InputBase, TextareaState};

use crate::{
    editor_style::editor_style,
    text_menu::text_menu,
    theme::{Surface, Theme, size},
};

#[derive(IntoElement)]
pub struct TextArea {
    state: Entity<TextareaState>,
    surface: Surface,
    height: Option<Pixels>,
    bare: bool,
    code: bool,
    readonly: Option<bool>,
}

impl TextArea {
    pub fn new(state: &Entity<TextareaState>) -> Self {
        Self {
            state: state.clone(),
            surface: Surface::Content,
            height: None,
            bare: false,
            code: false,
            readonly: None,
        }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = Some(readonly);
        self
    }
}

impl RenderOnce for TextArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx).clone();
        let surface = theme.surface(self.surface);
        let style = editor_style(&theme, self.surface);
        self.state.update(cx, |state, cx| {
            state.set_editor_style(style);
            state.set_editor_paddings(Edges {
                top: size::GHOST_PADDING,
                right: size::FIELD_PADDING,
                bottom: size::GHOST_PADDING,
                left: size::FIELD_PADDING,
            });
            state.on_context_menu(text_menu());
            if let Some(readonly) = self.readonly {
                state.set_readonly(readonly, cx);
            }
        });
        let focus = self.state.read(cx).presentation().focus_handle().clone();
        let focused = focus.is_focused(window);
        let target = self.state.clone();
        let (font, text, leading) = if self.code {
            (
                theme.code_font.clone(),
                size::editor_font(cx),
                size::editor_line(cx),
            )
        } else {
            (theme.font.clone(), size::font(cx), size::line(cx))
        };

        InputBase::new(("text-area", self.state.entity_id()))
            .focused(focused)
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .map(|this| match self.height {
                Some(height) => this.h(height),
                None => this.h_full(),
            })
            .when(!self.bare, |this| {
                this.bg(surface.field)
                    .border_1()
                    .border_color(if focused {
                        theme.palette.accent
                    } else {
                        surface.field_border
                    })
                    .rounded(theme.shape.radius)
                    .shadow(theme.shadows.field.clone())
            })
            .font_family(font)
            .text_size(text)
            .line_height(leading)
            .text_color(surface.text)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !window.default_prevented() {
                    target.update(cx, |state, cx| state.focus(window, cx));
                    window.prevent_default();
                }
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.state.clone()),
            )
    }
}
