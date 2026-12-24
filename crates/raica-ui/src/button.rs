use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    App, Background, Bounds, BoxShadow, ClickEvent, ElementId, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, solid_background,
    transparent_black,
};
use gpui_base::ElementExt as _;

use crate::{
    focus::{pressed_by_enter, ringed},
    icon::{Icon, IconName},
    menu::{Menu, MenuBuilder},
    spinner::Spinner,
    theme::{ControlKind, Surface, Theme, Tone, size},
    tooltip::Tooltip,
    window_ext::WindowExt as _,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonKind {
    #[default]
    Default,
    Primary,
    Ghost,
    Danger,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct Look {
    background: Background,
    hover: Background,
    text: Hsla,
    border: Hsla,
    shadow: Vec<BoxShadow>,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    kind: ButtonKind,
    surface: Surface,
    label: Option<SharedString>,
    icon: Option<IconName>,
    icon_tone: Option<Tone>,
    tooltip: Option<SharedString>,
    width: Option<Pixels>,
    disabled: bool,
    loading: bool,
    selected: bool,
    compact: bool,
    square: bool,
    leading: bool,
    caret: bool,
    monochrome: bool,
    on_click: Option<ClickHandler>,
    menu: Option<MenuBuilder>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            kind: ButtonKind::Default,
            surface: Surface::Content,
            label: None,
            icon: None,
            icon_tone: None,
            tooltip: None,
            width: None,
            disabled: false,
            loading: false,
            selected: false,
            compact: false,
            square: false,
            leading: false,
            caret: false,
            monochrome: false,
            on_click: None,
            menu: None,
        }
    }

    pub fn kind(mut self, kind: ButtonKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn primary(self) -> Self {
        self.kind(ButtonKind::Primary)
    }

    pub fn ghost(self) -> Self {
        self.kind(ButtonKind::Ghost)
    }

    pub fn danger(self) -> Self {
        self.kind(ButtonKind::Danger)
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_tone(mut self, tone: Tone) -> Self {
        self.icon_tone = Some(tone);
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn square(mut self) -> Self {
        self.square = true;
        self
    }

    pub fn leading(mut self) -> Self {
        self.leading = true;
        self
    }

    pub fn caret(mut self) -> Self {
        self.caret = true;
        self
    }

    pub fn monochrome(mut self) -> Self {
        self.monochrome = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn menu(mut self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> Self {
        self.menu = Some(Rc::new(build));
        self
    }

    fn look(&self, disabled: bool, cx: &App) -> Look {
        let theme = Theme::of(cx);
        let surface = theme.surface(self.surface);
        let kind = match self.kind {
            ButtonKind::Default => ControlKind::Default,
            ButtonKind::Primary => ControlKind::Primary,
            ButtonKind::Danger => ControlKind::Danger,
            ButtonKind::Ghost => {
                let held = solid_background(surface.hover);
                return Look {
                    background: if self.selected {
                        held
                    } else {
                        solid_background(transparent_black())
                    },
                    hover: held,
                    text: if disabled {
                        theme.palette.disabled_text
                    } else {
                        surface.text
                    },
                    border: if self.selected {
                        surface.field_border
                    } else {
                        transparent_black()
                    },
                    shadow: Vec::new(),
                };
            }
        };
        let control = theme.palette.control(kind);
        if disabled {
            return Look {
                background: solid_background(transparent_black()),
                hover: control.hover,
                text: theme.palette.disabled_text,
                border: theme.palette.disabled_border,
                shadow: Vec::new(),
            };
        }
        Look {
            background: control.background,
            hover: control.hover,
            text: control.text,
            border: control.border,
            shadow: theme.shadows.control.clone(),
        }
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let disabled = self.disabled || self.loading;
        let look = self.look(disabled, cx);
        let theme = Theme::of(cx);
        let radius = theme.shape.radius;
        let monochrome = disabled
            || self.monochrome
            || self.kind == ButtonKind::Primary
            || theme.surface(self.surface).monochrome_icons;
        let icon_tone = self.icon_tone;
        let themed = |icon: IconName| {
            let icon = Icon::new(icon);
            match icon_tone {
                _ if monochrome => icon.color(look.text),
                Some(tone) => icon.tone(tone),
                None => icon,
            }
        };
        let icon = self.icon.filter(|_| !self.loading).map(themed);
        let height = if self.compact {
            size::compact(cx)
        } else {
            size::control(cx)
        };
        let padding = if self.kind == ButtonKind::Ghost {
            size::GHOST_PADDING
        } else {
            size::PADDING
        };
        let anchor = window
            .use_keyed_state(
                ElementId::NamedChild(Arc::new(self.id.clone()), "anchor".into()),
                cx,
                |_, _| Rc::new(Cell::new(Bounds::<Pixels>::default())),
            )
            .read(cx)
            .clone();
        let click = self.on_click.clone();
        let menu = self.menu.clone();
        let measured = anchor.clone();
        let has_menu = menu.is_some();
        let square = self.square;
        let leading = self.leading;
        let reachable = window.has_dialog(cx);
        let enter_presses = self.kind != ButtonKind::Danger;
        let unfilled = self.kind == ButtonKind::Ghost;

        gpui_base::Button::new(self.id)
            .disabled(disabled)
            .focusable(reachable)
            .when(reachable, |this| ringed(this, unfilled, cx))
            .when(reachable && enter_presses, pressed_by_enter)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .map(|this| {
                if leading {
                    this.justify_start()
                } else {
                    this.justify_center()
                }
            })
            .gap(size::BAR_GAP)
            .h(height)
            .when(square, |this| this.w(height))
            .when(!square, |this| this.px(padding))
            .when_some(self.width, |this, width| this.w(width))
            .rounded(radius)
            .shadow(look.shadow)
            .border_1()
            .border_color(look.border)
            .bg(look.background)
            .text_color(look.text)
            .text_size(size::font(cx))
            .line_height(size::line(cx))
            .font_weight(FontWeight::NORMAL)
            .whitespace_nowrap()
            .when(!disabled, |this| this.hover(|style| style.bg(look.hover)))
            .when_some(self.tooltip.clone(), |this, tooltip| {
                this.accessibility_label(tooltip.clone())
                    .tooltip(Tooltip::text(tooltip))
            })
            .when(self.loading, |this| {
                this.child(Spinner::new().color(look.text))
            })
            .children(icon)
            .children(self.label)
            .when(self.caret, |this| {
                this.child(Icon::new(IconName::ChevronDown).color(look.text))
            })
            .when(has_menu, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .on_prepaint(move |bounds, _, _| measured.set(bounds)),
                )
            })
            .on_click(move |event, window, cx| {
                if let Some(click) = &click {
                    click(event, window, cx);
                }
                if let Some(build) = &menu {
                    let menu = build(Menu::new(), window, cx);
                    window.show_menu_below(menu, anchor.get(), cx);
                }
            })
    }
}
