use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    RenderOnce, Styled, TextAlign, Window, div, prelude::FluentBuilder as _,
};
use gpui_base::input::{InputBase, InputState};

use crate::{
    editor_style::editor_style,
    icon::{Icon, IconName},
    icon_button::icon_button,
    labels::Labels,
    text_menu::text_menu,
    theme::{Surface, Theme, size},
};

#[derive(IntoElement)]
pub struct TextField {
    state: Entity<InputState>,
    surface: Surface,
    prefix: Option<IconName>,
    suffix: Option<AnyElement>,
    width: Option<Pixels>,
    cleanable: bool,
    bare: bool,
    compact: bool,
    dense: bool,
    code: bool,
    grid: bool,
    align_right: bool,
    disabled: Option<bool>,
    readonly: Option<bool>,
}

impl TextField {
    pub fn new(state: &Entity<InputState>) -> Self {
        Self {
            state: state.clone(),
            surface: Surface::Content,
            prefix: None,
            suffix: None,
            width: None,
            cleanable: false,
            bare: false,
            compact: false,
            dense: false,
            code: false,
            grid: false,
            align_right: false,
            disabled: None,
            readonly: None,
        }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn prefix(mut self, icon: IconName) -> Self {
        self.prefix = Some(icon);
        self
    }

    pub fn suffix(mut self, element: impl IntoElement) -> Self {
        self.suffix = Some(element.into_any_element());
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn cleanable(mut self) -> Self {
        self.cleanable = true;
        self
    }

    pub fn bare(mut self) -> Self {
        self.bare = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    pub fn code(mut self) -> Self {
        self.code = true;
        self
    }

    pub(crate) fn grid(mut self) -> Self {
        self.grid = true;
        self
    }

    pub fn align_right(mut self) -> Self {
        self.align_right = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = Some(disabled);
        self
    }

    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = Some(readonly);
        self
    }
}

impl RenderOnce for TextField {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx).clone();
        let surface = theme.surface(self.surface);
        let style = editor_style(&theme, self.surface);
        let align = if self.align_right {
            TextAlign::Right
        } else {
            TextAlign::Left
        };
        self.state.update(cx, |state, cx| {
            state.set_editor_style(style);
            state.on_context_menu(text_menu());
            state.set_text_align(align, cx);
            if let Some(disabled) = self.disabled {
                state.set_disabled(disabled, cx);
            }
            if let Some(readonly) = self.readonly {
                state.set_readonly(readonly, cx);
            }
        });
        let state = self.state.read(cx);
        let presentation = state.presentation();
        let focus = presentation.focus_handle().clone();
        let focused = focus.is_focused(window);
        let disabled = presentation.is_disabled();
        let clear = self.cleanable && state.is_editable() && state.text().len() > 0;
        let target = self.state.clone();
        let cleared = self.state.clone();
        let dense = self.dense || self.compact || self.grid || self.surface.is_chrome();
        let height = if self.grid {
            size::grid_row(cx) - size::TIGHT_GAP
        } else if self.compact {
            size::compact(cx) + size::TIGHT_GAP
        } else if dense {
            size::bar_control(cx)
        } else {
            size::control(cx)
        };
        let padding = if dense {
            size::FIELD_PADDING
        } else {
            size::INPUT_PADDING
        };
        let (font, text, leading) = if self.grid {
            (theme.grid_font(), size::grid_font(cx), size::grid_line(cx))
        } else if self.code {
            (
                theme.code_font.clone(),
                size::code_font(cx),
                size::code_line(cx),
            )
        } else {
            (theme.font.clone(), size::font(cx), size::line(cx))
        };

        InputBase::new(("text-field", self.state.entity_id()))
            .focused(focused)
            .disabled(disabled)
            .flex()
            .items_center()
            .gap(size::ICON_GAP)
            .h(height)
            .min_w_0()
            .map(|this| match self.width {
                Some(width) => this.w(width).flex_none(),
                None => this.w_full(),
            })
            .when(!self.bare, |this| {
                this.px(padding)
                    .bg(surface.field)
                    .border_1()
                    .border_color(if focused {
                        theme.palette.accent
                    } else {
                        surface.field_border
                    })
                    .rounded(theme.shape.input_radius)
            })
            .font_family(font)
            .text_size(text)
            .line_height(leading)
            .text_color(if disabled {
                theme.palette.disabled_text
            } else {
                surface.text
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if !window.default_prevented() {
                    target.update(cx, |state, cx| state.focus(window, cx));
                    window.prevent_default();
                }
            })
            .children(
                self.prefix
                    .map(|icon| Icon::new(icon).color(theme.palette.hint)),
            )
            .child(div().flex_1().min_w_0().child(self.state.clone()))
            .when(clear, |this| {
                this.child(
                    icon_button(("clear", cleared.entity_id()), IconName::Close)
                        .surface(self.surface)
                        .monochrome()
                        .compact()
                        .tooltip(Labels::of(cx).clear.clone())
                        .on_click(move |_, window, cx| {
                            cleared.update(cx, |state, cx| {
                                state.clean(window, cx);
                                state.focus(window, cx);
                            });
                        }),
                )
            })
            .children(self.suffix)
    }
}
