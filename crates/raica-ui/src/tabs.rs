use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder as _, solid_background,
};

use crate::{
    button::Button,
    context_menu::ContextMenuExt as _,
    icon::{Icon, IconName},
    labels::Labels,
    menu::{Menu, MenuItem},
    theme::{Surface, Theme, Tone, size},
    tooltip::Tooltip,
};

type Handler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type TabMenu = Rc<dyn Fn(usize, Menu, &mut Window, &mut App) -> Menu>;

#[derive(Clone, Default)]
pub struct Tab {
    label: SharedString,
    icon: Option<IconName>,
    tone: Option<Tone>,
    tooltip: Option<SharedString>,
    dirty: bool,
    pinned: bool,
}

impl Tab {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: Option<Tone>) -> Self {
        self.tone = tone;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    pub fn pinned(mut self, pinned: bool) -> Self {
        self.pinned = pinned;
        self
    }
}

#[derive(Clone, Default)]
struct Handlers {
    select: Option<Handler>,
    close: Option<Handler>,
    pin: Option<Handler>,
    menu: Option<TabMenu>,
}

#[derive(IntoElement)]
pub struct TabStrip {
    id: ElementId,
    tabs: Vec<Tab>,
    selected: Option<usize>,
    end: Vec<AnyElement>,
    handlers: Handlers,
}

impl TabStrip {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            tabs: Vec::new(),
            selected: None,
            end: Vec::new(),
            handlers: Handlers::default(),
        }
    }

    pub fn tab(mut self, tab: Tab) -> Self {
        self.tabs.push(tab);
        self
    }

    pub fn tabs(mut self, tabs: impl IntoIterator<Item = Tab>) -> Self {
        self.tabs.extend(tabs);
        self
    }

    pub fn selected(mut self, selected: Option<usize>) -> Self {
        self.selected = selected;
        self
    }

    pub fn end(mut self, element: impl IntoElement) -> Self {
        self.end.push(element.into_any_element());
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.handlers.select = Some(Rc::new(handler));
        self
    }

    pub fn on_close(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.handlers.close = Some(Rc::new(handler));
        self
    }

    pub fn on_pin(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.handlers.pin = Some(Rc::new(handler));
        self
    }

    pub fn menu(
        mut self,
        build: impl Fn(usize, Menu, &mut Window, &mut App) -> Menu + 'static,
    ) -> Self {
        self.handlers.menu = Some(Rc::new(build));
        self
    }
}

fn tab_menu(
    handlers: &Handlers,
    index: usize,
    pinned: bool,
    window: &mut Window,
    cx: &mut App,
) -> Menu {
    let labels = Labels::of(cx).clone();
    let mut menu = Menu::new();
    if let Some(close) = handlers.close.clone() {
        menu = menu.item(
            MenuItem::new(labels.close)
                .icon(IconName::Close)
                .on_select(move |window, cx| close(index, window, cx)),
        );
    }
    if let Some(pin) = handlers.pin.clone() {
        let (label, icon) = if pinned {
            (labels.unpin, IconName::Unpin)
        } else {
            (labels.pin, IconName::Pin)
        };
        menu = menu.item(
            MenuItem::new(label)
                .icon(icon)
                .on_select(move |window, cx| pin(index, window, cx)),
        );
    }
    match &handlers.menu {
        Some(build) => build(index, menu, window, cx),
        None => menu,
    }
}

fn mark(
    icon: IconName,
    index: usize,
    handler: Handler,
    label: SharedString,
    cx: &App,
) -> impl IntoElement {
    let theme = Theme::of(cx);
    let hover = theme.surface(Surface::TabBar).hover;
    div()
        .id(("tab-mark", index))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size::icon(cx))
        .rounded(theme.shape.radius)
        .hover(|style| style.bg(hover))
        .tooltip(Tooltip::text(label))
        .child(
            Icon::new(icon)
                .sized(size::close_icon(cx))
                .color(theme.palette.hint),
        )
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            handler(index, window, cx);
        })
}

fn render_tab(
    index: usize,
    tab: Tab,
    selected: bool,
    handlers: &Handlers,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = Theme::of(cx);
    let style = if selected {
        theme.palette.tab_active
    } else {
        theme.palette.tab
    };
    let marked = tab.tone.map(|tone| theme.tone(tone));
    let background = marked
        .filter(|_| selected)
        .map_or(style.background, |tone| solid_background(tone.tint));
    let line = marked.map(|tone| tone.solid).or(style.line);
    let title = if tab.dirty {
        SharedString::from(format!("*{}", tab.label))
    } else {
        tab.label.clone()
    };
    let labels = Labels::of(cx);
    let pin = handlers.pin.clone().filter(|_| tab.pinned);
    let close = handlers.close.clone().filter(|_| !tab.pinned);
    let pinned = tab.pinned;
    let select = handlers.select.clone();
    let middle = handlers.close.clone();
    let menu = handlers.clone();
    div()
        .id(SharedString::from(format!("tab-{index}-{}", tab.label)))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(size::ICON_GAP)
        .px(size::TAB_PADDING)
        .h(if selected {
            size::tab_active(cx)
        } else {
            size::tab(cx)
        })
        .when(!selected, |this| this.mb(size::BORDER).border_b_1())
        .bg(background)
        .border_t_1()
        .border_l_1()
        .border_r_1()
        .border_color(style.border)
        .rounded_t(theme.shape.tab_radius)
        .text_color(style.text)
        .when(selected, |this| this.font_weight(FontWeight::SEMIBOLD))
        .when_some(line, |this, line| {
            this.child(
                div()
                    .absolute()
                    .top(-size::BORDER)
                    .left(-size::BORDER)
                    .right(-size::BORDER)
                    .h(size::MARKER)
                    .rounded_t(theme.shape.tab_radius)
                    .bg(line),
            )
        })
        .children(tab.icon.map(Icon::new))
        .child(div().max_w(size::tab_max_width(cx)).truncate().child(title))
        .when_some(pin, |this, pin| {
            this.child(mark(IconName::Pin, index, pin, labels.unpin.clone(), cx))
        })
        .when_some(close, |this, close| {
            this.child(mark(
                IconName::Close,
                index,
                close,
                labels.close.clone(),
                cx,
            ))
        })
        .when_some(tab.tooltip, |this, tooltip| {
            this.tooltip(Tooltip::text(tooltip))
        })
        .when_some(select, |this, select| {
            this.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                select(index, window, cx);
            })
        })
        .when_some(middle, |this, close| {
            this.on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                close(index, window, cx);
            })
        })
        .context_menu(move |_, window, cx| tab_menu(&menu, index, pinned, window, cx))
}

impl RenderOnce for TabStrip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            (ScrollHandle::new(), None::<(Option<usize>, bool)>)
        });
        let (scroll, last) = state.read(cx).clone();
        let overflowing = scroll.max_offset().x > gpui::px(0.);
        let shown = (self.selected, overflowing);
        if last != Some(shown) {
            if let Some(selected) = self.selected {
                scroll.scroll_to_item(selected);
            }
            state.update(cx, |state, _| state.1 = Some(shown));
            window.request_animation_frame();
        }
        let bar = Theme::of(cx).surface(Surface::TabBar);
        let labels = Labels::of(cx).clone();
        let titles: Vec<SharedString> = self.tabs.iter().map(|tab| tab.label.clone()).collect();
        let selected = self.selected;
        let select = self.handlers.select.clone();
        let handlers = self.handlers;
        let tabs: Vec<_> = self
            .tabs
            .into_iter()
            .enumerate()
            .map(|(index, tab)| render_tab(index, tab, selected == Some(index), &handlers, cx))
            .collect();

        div()
            .id(self.id)
            .relative()
            .flex()
            .flex_none()
            .items_end()
            .w_full()
            .min_w_0()
            .h(size::tab_bar(cx))
            .bg(bar.background)
            .text_color(bar.text)
            .whitespace_nowrap()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(size::BORDER)
                    .bg(bar.border),
            )
            .child(
                div()
                    .id("tab-scroll")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_end()
                    .gap(size::TIGHT_GAP)
                    .px(size::GHOST_PADDING)
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll)
                    .children(tabs),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(size::TIGHT_GAP)
                    .h_full()
                    .pr(size::GHOST_PADDING)
                    .when(overflowing, |this| {
                        this.child(
                            Button::new("tab-overflow")
                                .ghost()
                                .square()
                                .surface(Surface::TabBar)
                                .icon(IconName::ChevronDown)
                                .tooltip(labels.open_tabs)
                                .menu(move |menu, _, _| {
                                    titles
                                        .iter()
                                        .enumerate()
                                        .fold(menu, |menu, (index, title)| {
                                            let select = select.clone();
                                            menu.item(
                                                MenuItem::new(title.clone())
                                                    .checked(selected == Some(index))
                                                    .on_select(move |window, cx| {
                                                        if let Some(select) = &select {
                                                            select(index, window, cx);
                                                        }
                                                    }),
                                            )
                                        })
                                }),
                        )
                    })
                    .children(self.end),
            )
    }
}
