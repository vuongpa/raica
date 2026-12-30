use std::{cell::Cell, rc::Rc};

use gpui::{
    App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
    solid_background,
};
use gpui_base::ElementExt as _;
use kiki_style::rules;

use crate::{
    focus::tab_stop,
    icon::{Icon, IconName},
    menu::{Menu, MenuItem},
    theme::{Surface, Theme, size},
    window_ext::WindowExt as _,
};

type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Select {
    id: ElementId,
    surface: Surface,
    options: Vec<SharedString>,
    selected: Option<usize>,
    placeholder: SharedString,
    icon: Option<IconName>,
    width: Option<Pixels>,
    shrink_to: Option<Pixels>,
    fill: bool,
    dense: bool,
    disabled: bool,
    on_select: Option<Pick>,
}

impl Select {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            surface: Surface::Content,
            options: Vec::new(),
            selected: None,
            placeholder: SharedString::default(),
            icon: None,
            width: None,
            shrink_to: None,
            fill: false,
            dense: false,
            disabled: false,
            on_select: None,
        }
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn options<T: Into<SharedString>>(mut self, options: impl IntoIterator<Item = T>) -> Self {
        self.options = options.into_iter().map(Into::into).collect();
        self
    }

    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn shrink_to(mut self, min: Pixels) -> Self {
        self.shrink_to = Some(min);
        self
    }

    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    pub fn dense(mut self) -> Self {
        self.dense = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let anchor = window
            .use_keyed_state(self.id.clone(), cx, |_, _| {
                Rc::new(Cell::new(Bounds::<Pixels>::default()))
            })
            .read(cx)
            .clone();
        let measured = anchor.clone();
        let reachable = window.has_dialog(cx) && !self.disabled;
        let theme = Theme::of(cx);
        let surface = theme.surface(self.surface);
        let disabled = self.disabled;
        let chosen = self
            .selected
            .and_then(|selected| self.options.get(selected).cloned());
        let empty = chosen.is_none();
        let label = chosen.unwrap_or(self.placeholder);
        let (options, selected, on_select) = (self.options, self.selected, self.on_select);
        let chrome = self.surface.is_chrome();
        let (height, padding) = if self.dense || chrome {
            (size::bar_control(cx), size::FIELD_PADDING)
        } else {
            (size::control(cx), size::INPUT_PADDING)
        };
        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(size::ICON_GAP)
            .h(height)
            .px(padding)
            .map(|this| match self.width {
                Some(width) => this.w(width),
                None => this.min_w(size::select_wide(cx)),
            })
            .when(self.fill, |this| this.flex_1())
            .when_some(self.shrink_to, |this, min| this.flex_shrink_1().min_w(min))
            .when(!chrome, |this| {
                this.bg(surface.field)
                    .border_1()
                    .border_color(surface.field_border)
            })
            .when(chrome && !disabled, |this| {
                let hover = solid_background(surface.hover);
                this.hover(move |style| style.bg(hover))
            })
            .rounded(theme.shape.radius)
            .text_color(if empty {
                theme.palette.hint
            } else {
                surface.text
            })
            .when(disabled, |this| this.opacity(rules::DISABLED_OPACITY))
            .children(self.icon.map(Icon::new))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                Icon::new(IconName::ChevronDown)
                    .small()
                    .color(theme.palette.hint),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .on_prepaint(move |bounds, _, _| measured.set(bounds)),
            )
            .when(reachable, |this| tab_stop(this, false, cx))
            .when(!disabled, |this| {
                this.on_click(move |_, window, cx| {
                    let menu =
                        options
                            .iter()
                            .enumerate()
                            .fold(Menu::new(), |menu, (index, option)| {
                                let on_select = on_select.clone();
                                menu.item(
                                    MenuItem::new(option.clone())
                                        .checked(selected == Some(index))
                                        .on_select(move |window, cx| {
                                            if let Some(on_select) = &on_select {
                                                on_select(index, window, cx);
                                            }
                                        }),
                                )
                            });
                    window.show_menu_below(menu, anchor.get(), cx);
                })
            })
    }
}
