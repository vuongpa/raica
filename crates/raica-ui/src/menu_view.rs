use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyBinding, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, actions, anchored, deferred, div, point,
    prelude::FluentBuilder as _, px,
};
use gpui_base::ElementExt as _;
use kiki_ui::action_shortcut;

use crate::{
    icon::{Icon, IconName},
    menu::{Menu, MenuEntry, MenuItem},
    theme::{ControlKind, Surface, Theme, Tone, size},
    window_ext::WindowExt as _,
};

actions!(
    raica_menu,
    [
        MenuUp,
        MenuDown,
        MenuLeft,
        MenuRight,
        MenuConfirm,
        MenuCancel
    ]
);

const CONTEXT: &str = "RaicaMenu";
pub(crate) const PRIORITY: usize = usize::MAX / 4;

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", MenuUp, Some(CONTEXT)),
        KeyBinding::new("down", MenuDown, Some(CONTEXT)),
        KeyBinding::new("left", MenuLeft, Some(CONTEXT)),
        KeyBinding::new("right", MenuRight, Some(CONTEXT)),
        KeyBinding::new("enter", MenuConfirm, Some(CONTEXT)),
        KeyBinding::new("space", MenuConfirm, Some(CONTEXT)),
        KeyBinding::new("escape", MenuCancel, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Copy)]
pub(crate) enum MenuOrigin {
    At(Point<Pixels>),
    Below(Bounds<Pixels>),
}

struct Level {
    menu: Rc<Menu>,
    highlighted: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    rows: Rc<RefCell<Vec<Bounds<Pixels>>>>,
}

impl Level {
    fn new(menu: Rc<Menu>) -> Self {
        let rows = vec![Bounds::default(); menu.entries.len()];
        Self {
            menu,
            highlighted: None,
            bounds: Rc::default(),
            rows: Rc::new(RefCell::new(rows)),
        }
    }
}

pub(crate) struct MenuView {
    levels: Vec<Level>,
    origin: MenuOrigin,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

impl MenuView {
    pub(crate) fn new(
        menu: Menu,
        origin: MenuOrigin,
        previous: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            levels: vec![Level::new(Rc::new(menu))],
            origin,
            focus: cx.focus_handle(),
            previous,
        }
    }

    pub(crate) fn previous(&self) -> Option<FocusHandle> {
        self.previous.clone()
    }

    fn depth(&self) -> usize {
        self.levels.len() - 1
    }

    fn highlight(&mut self, level: usize, index: usize, open: bool, cx: &mut Context<Self>) {
        let entry_menu = match &self.levels[level].menu.entries[index] {
            MenuEntry::Submenu {
                disabled: false,
                menu,
                ..
            } => Some(menu.clone()),
            _ => None,
        };
        let already_open = self.levels[level].highlighted == Some(index)
            && self.levels.len() > level + 1
            && entry_menu.is_some();
        if already_open {
            return;
        }
        self.levels.truncate(level + 1);
        self.levels[level].highlighted = Some(index);
        if let Some(menu) = entry_menu.filter(|_| open) {
            self.levels.push(Level::new(menu));
        }
        cx.notify();
    }

    fn move_highlight(&mut self, forward: bool, cx: &mut Context<Self>) {
        let depth = self.depth();
        let level = &mut self.levels[depth];
        level.highlighted = level.menu.step(level.highlighted, forward);
        cx.notify();
    }

    fn enter_submenu(&mut self, cx: &mut Context<Self>) -> bool {
        let depth = self.depth();
        let Some(index) = self.levels[depth].highlighted else {
            return false;
        };
        let MenuEntry::Submenu {
            disabled: false,
            menu,
            ..
        } = &self.levels[depth].menu.entries[index]
        else {
            return false;
        };
        let menu = menu.clone();
        let mut level = Level::new(menu);
        level.highlighted = level.menu.step(None, true);
        self.levels.push(level);
        cx.notify();
        true
    }

    fn leave_submenu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.levels.len() == 1 {
            return false;
        }
        self.levels.pop();
        cx.notify();
        true
    }

    fn activate(
        &mut self,
        level: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(MenuEntry::Item(item)) = self.levels[level].menu.entries.get(index) else {
            self.highlight(level, index, true, cx);
            return;
        };
        if item.disabled {
            return;
        }
        let handler = item.handler.clone();
        let action = item.action.as_ref().map(|action| action.boxed_clone());
        window.defer(cx, move |window, cx| {
            window.close_menu(cx);
            if let Some(handler) = handler {
                handler(window, cx);
            }
            if let Some(action) = action {
                window.dispatch_action(action, cx);
            }
        });
    }

    fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.enter_submenu(cx) {
            return;
        }
        let depth = self.depth();
        if let Some(index) = self.levels[depth].highlighted {
            self.activate(depth, index, window, cx);
        }
    }

    fn placement(
        &self,
        depth: usize,
        padding: Pixels,
        window: &Window,
        cx: &App,
    ) -> (Point<Pixels>, Anchor) {
        if depth == 0 {
            return match self.origin {
                MenuOrigin::At(position) => (position, Anchor::TopLeft),
                MenuOrigin::Below(bounds) => (bounds.bottom_left(), Anchor::TopLeft),
            };
        }
        let parent = &self.levels[depth - 1];
        let row = parent
            .highlighted
            .and_then(|index| parent.rows.borrow().get(index).copied())
            .unwrap_or_default();
        let panel = parent.bounds.get();
        let width = self.levels[depth]
            .bounds
            .get()
            .size
            .width
            .max(size::menu_width(cx));
        let top = row.top() - padding - size::BORDER;
        if panel.right() + width > window.viewport_size().width {
            (point(panel.left(), top), Anchor::TopRight)
        } else {
            (point(panel.right() - size::TIGHT_GAP, top), Anchor::TopLeft)
        }
    }

    fn render_item(
        &self,
        item: &MenuItem,
        highlighted: bool,
        window: &Window,
        cx: &App,
    ) -> (AnyElement, Option<SharedString>) {
        let shortcut = item.shortcut.clone().or_else(|| {
            item.action
                .as_ref()
                .and_then(|action| action_shortcut(action.as_ref(), self.previous.as_ref(), window))
        });
        let theme = Theme::of(cx);
        let menu = theme.surface(Surface::Menu);
        let text = if item.disabled {
            theme.palette.disabled_text
        } else if item.tone == Tone::Danger {
            theme.palette.control(ControlKind::Danger).text
        } else if highlighted {
            menu.selected_text
        } else {
            menu.text
        };
        (
            div()
                .text_color(text)
                .child(item.label.clone())
                .into_any_element(),
            shortcut,
        )
    }

    fn render_entry(
        &self,
        depth: usize,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let level = &self.levels[depth];
        let entry = &level.menu.entries[index];
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Menu);
        let (disabled_text, grid_line) = (theme.palette.disabled_text, theme.palette.grid_line);
        let shape = theme.shape;
        let highlighted = level.highlighted == Some(index) && entry.selectable();
        let danger = matches!(entry, MenuEntry::Item(item) if item.tone == Tone::Danger);
        let danger_style = theme.palette.control(ControlKind::Danger);
        let marked = if danger {
            danger_style.text
        } else {
            content.selected_text
        };
        let marks = level.menu.has_marks();
        let secondary = if highlighted {
            marked
        } else {
            content.secondary
        };
        let rows = level.rows.clone();
        let row = div()
            .id(("menu-entry", depth * 1000 + index))
            .flex()
            .flex_none()
            .items_center()
            .h(size::menu_item(cx))
            .px(size::MENU_ITEM_PADDING)
            .mx(shape.row_inset)
            .rounded(shape.row_radius)
            .when(highlighted, |this| {
                let tint = if danger {
                    danger_style.hover
                } else {
                    content.selected
                };
                this.bg(tint).text_color(marked)
            })
            .on_prepaint(move |bounds, _, _| {
                if let Some(slot) = rows.borrow_mut().get_mut(index) {
                    *slot = bounds;
                }
            })
            .on_mouse_move(
                cx.listener(move |view, _, _, cx| view.highlight(depth, index, true, cx)),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                view.activate(depth, index, window, cx);
            }));
        match entry {
            MenuEntry::Item(item) => {
                let (label, shortcut) = self.render_item(item, highlighted, window, cx);
                let mark = if item.checked {
                    Some(IconName::Check)
                } else {
                    item.icon
                };
                row.when(marks, |this| {
                    this.child(
                        div()
                            .w(size::menu_gutter(cx))
                            .flex_none()
                            .children(mark.map(|icon| {
                                let icon = Icon::new(icon);
                                if highlighted {
                                    icon.color(secondary)
                                } else {
                                    icon
                                }
                            })),
                    )
                })
                .child(label)
                .child(div().flex_1().min_w(size::PANEL_PADDING))
                .children(shortcut.map(|shortcut| {
                    div()
                        .text_size(size::small_font(cx))
                        .text_color(secondary)
                        .child(shortcut)
                }))
                .into_any_element()
            }
            MenuEntry::Submenu {
                label, disabled, ..
            } => row
                .when(*disabled, |this| this.text_color(disabled_text))
                .when(marks, |this| {
                    this.child(div().w(size::menu_gutter(cx)).flex_none())
                })
                .child(label.clone())
                .child(div().flex_1().min_w(size::PANEL_PADDING))
                .child(Icon::new(IconName::ChevronRight).small().color(secondary))
                .into_any_element(),
            MenuEntry::Separator => div()
                .flex_none()
                .h(size::BORDER)
                .my(shape.menu_padding)
                .bg(grid_line)
                .into_any_element(),
            MenuEntry::Header(text) => div()
                .flex_none()
                .mx(shape.row_inset)
                .px(size::MENU_ITEM_PADDING)
                .py(size::TIGHT_GAP)
                .text_size(size::small_font(cx))
                .text_color(content.secondary)
                .child(text.clone())
                .into_any_element(),
            MenuEntry::Note(text) => div()
                .flex_none()
                .w(size::menu_width(cx) - shape.row_inset * 2.)
                .mx(shape.row_inset)
                .px(size::MENU_ITEM_PADDING)
                .py(size::TIGHT_GAP)
                .text_color(content.secondary)
                .child(text.clone())
                .into_any_element(),
        }
    }

    fn render_panel(&self, depth: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let level = &self.levels[depth];
        let count = level.menu.entries.len();
        let bounds = level.bounds.clone();
        let entries: Vec<AnyElement> = (0..count)
            .map(|index| self.render_entry(depth, index, window, cx))
            .collect();
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Menu);
        let (position, anchor) = self.placement(depth, theme.shape.menu_padding, window, cx);
        let max_height = window.viewport_size().height - size::PANEL_PADDING;
        deferred(
            anchored()
                .position(position)
                .anchor(anchor)
                .snap_to_window_with_margin(size::SNAP_MARGIN)
                .child(
                    div()
                        .id(("menu-panel", depth))
                        .occlude()
                        .flex()
                        .flex_col()
                        .min_w(size::menu_width(cx))
                        .max_w(size::menu_max_width(cx))
                        .max_h(max_height)
                        .overflow_y_scroll()
                        .py(theme.shape.menu_padding)
                        .bg(content.background)
                        .border_1()
                        .border_color(content.border)
                        .rounded(theme.shape.menu_radius)
                        .shadow(theme.shadows.menu.clone())
                        .font_family(theme.font.clone())
                        .text_size(size::font(cx))
                        .line_height(size::line(cx))
                        .text_color(content.text)
                        .whitespace_nowrap()
                        .on_prepaint(move |measured, window, _| {
                            if bounds.replace(measured) != measured {
                                window.refresh();
                            }
                        })
                        .children(entries),
                ),
        )
        .with_priority(PRIORITY + depth + 1)
        .into_any_element()
    }
}

impl Focusable for MenuView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panels: Vec<AnyElement> = (0..self.levels.len())
            .map(|depth| self.render_panel(depth, window, cx))
            .collect();
        let viewport = window.viewport_size();
        let backdrop = deferred(
            anchored().position(point(px(0.), px(0.))).child(
                div()
                    .id("menu-backdrop")
                    .occlude()
                    .w(viewport.width)
                    .h(viewport.height)
                    .on_any_mouse_down(|_, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        window.defer(cx, |window, cx| window.close_menu(cx));
                    }),
            ),
        )
        .with_priority(PRIORITY);
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|view, _: &MenuUp, _, cx| view.move_highlight(false, cx)))
            .on_action(cx.listener(|view, _: &MenuDown, _, cx| view.move_highlight(true, cx)))
            .on_action(cx.listener(|view, _: &MenuRight, _, cx| {
                view.enter_submenu(cx);
            }))
            .on_action(cx.listener(|view, _: &MenuLeft, _, cx| {
                view.leave_submenu(cx);
            }))
            .on_action(cx.listener(|view, _: &MenuConfirm, window, cx| view.confirm(window, cx)))
            .on_action(cx.listener(|view, _: &MenuCancel, window, cx| {
                if !view.leave_submenu(cx) {
                    window.defer(cx, |window, cx| window.close_menu(cx));
                }
            }))
            .child(backdrop)
            .children(panels)
    }
}
