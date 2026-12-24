use std::{ops::Range, rc::Rc};

use gpui::{
    App, ClickEvent, Context, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyBinding, MouseButton, ParentElement, Render, ScrollStrategy, SharedString,
    StatefulInteractiveElement, Styled, UniformListScrollHandle, Window, actions, div,
    prelude::FluentBuilder as _, transparent_black, uniform_list,
};

use crate::{
    badge::Badge,
    icon::{Icon, IconName},
    menu::Menu,
    scrollbar::scrollbar,
    spinner::Spinner,
    theme::{Surface, Theme, Tone, size},
    window_ext::WindowExt as _,
};

actions!(
    raica_tree,
    [
        TreeUp,
        TreeDown,
        TreeExpand,
        TreeCollapse,
        TreeActivate,
        TreeFirst,
        TreeLast
    ]
);

const CONTEXT: &str = "RaicaTree";

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", TreeUp, Some(CONTEXT)),
        KeyBinding::new("down", TreeDown, Some(CONTEXT)),
        KeyBinding::new("right", TreeExpand, Some(CONTEXT)),
        KeyBinding::new("left", TreeCollapse, Some(CONTEXT)),
        KeyBinding::new("enter", TreeActivate, Some(CONTEXT)),
        KeyBinding::new("home", TreeFirst, Some(CONTEXT)),
        KeyBinding::new("end", TreeLast, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Default)]
pub struct TreeNode {
    id: SharedString,
    label: SharedString,
    icon: Option<IconName>,
    icon_tone: Option<Tone>,
    tag: Option<(SharedString, Tone)>,
    detail: Option<SharedString>,
    status: Option<Tone>,
    tone: Option<Tone>,
    strong: bool,
    loading: bool,
    note: bool,
    expandable: bool,
    expanded: bool,
    opens: bool,
    children: Vec<TreeNode>,
}

impl TreeNode {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn icon_tone(mut self, tone: Option<Tone>) -> Self {
        self.icon_tone = tone;
        self
    }

    pub fn tag(mut self, text: impl Into<SharedString>, tone: Tone) -> Self {
        self.tag = Some((text.into(), tone));
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn status(mut self, tone: Option<Tone>) -> Self {
        self.status = tone;
        self
    }

    pub fn tone(mut self, tone: Option<Tone>) -> Self {
        self.tone = tone;
        self
    }

    pub fn strong(mut self, strong: bool) -> Self {
        self.strong = strong;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    pub fn note(mut self) -> Self {
        self.note = true;
        self
    }

    pub fn expandable(mut self, expanded: bool) -> Self {
        self.expandable = true;
        self.expanded = expanded;
        self
    }

    pub fn opens(mut self) -> Self {
        self.opens = true;
        self
    }

    pub fn children(mut self, children: impl IntoIterator<Item = TreeNode>) -> Self {
        self.children.extend(children);
        self
    }

    pub fn id(&self) -> &SharedString {
        &self.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeEvent {
    Selected(SharedString),
    Activated(SharedString),
    Expanded(SharedString),
    Collapsed(SharedString),
}

struct FlatRow {
    path: Vec<usize>,
    id: SharedString,
}

type NodeMenu = Rc<dyn Fn(&SharedString, Menu, &mut Window, &mut App) -> Menu>;

pub struct TreeView {
    nodes: Vec<TreeNode>,
    rows: Vec<FlatRow>,
    selected: Option<SharedString>,
    surface: Surface,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    menu: Option<NodeMenu>,
}

impl EventEmitter<TreeEvent> for TreeView {}

fn flatten(nodes: &[TreeNode], prefix: &mut Vec<usize>, rows: &mut Vec<FlatRow>) {
    for (index, node) in nodes.iter().enumerate() {
        prefix.push(index);
        rows.push(FlatRow {
            path: prefix.clone(),
            id: node.id.clone(),
        });
        if node.expanded {
            flatten(&node.children, prefix, rows);
        }
        prefix.pop();
    }
}

fn node_at<'a>(nodes: &'a [TreeNode], path: &[usize]) -> Option<&'a TreeNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_at(&node.children, rest)
    }
}

fn node_at_mut<'a>(nodes: &'a mut [TreeNode], path: &[usize]) -> Option<&'a mut TreeNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get_mut(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        node_at_mut(&mut node.children, rest)
    }
}

impl TreeView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            nodes: Vec::new(),
            rows: Vec::new(),
            selected: None,
            surface: Surface::Navigator,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            menu: None,
        }
    }

    pub fn set_surface(&mut self, surface: Surface) {
        self.surface = surface;
    }

    pub fn set_menu(
        &mut self,
        build: impl Fn(&SharedString, Menu, &mut Window, &mut App) -> Menu + 'static,
    ) {
        self.menu = Some(Rc::new(build));
    }

    pub fn set_nodes(&mut self, nodes: Vec<TreeNode>, cx: &mut Context<Self>) {
        self.nodes = nodes;
        self.rebuild(cx);
    }

    pub fn selected(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }

    pub fn set_selected(&mut self, id: Option<SharedString>, cx: &mut Context<Self>) {
        self.selected = id;
        if let Some(index) = self.selected_index() {
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let mut rows = Vec::new();
        flatten(&self.nodes, &mut Vec::new(), &mut rows);
        self.rows = rows;
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| &row.id == selected)
    }

    fn select_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let id = row.id.clone();
        self.set_selected(Some(id.clone()), cx);
        cx.emit(TreeEvent::Selected(id));
    }

    fn set_expanded(&mut self, index: usize, expanded: bool, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let id = row.id.clone();
        let Some(node) = node_at_mut(&mut self.nodes, &row.path) else {
            return;
        };
        if !node.expandable || node.expanded == expanded {
            return;
        }
        node.expanded = expanded;
        self.rebuild(cx);
        cx.emit(if expanded {
            TreeEvent::Expanded(id)
        } else {
            TreeEvent::Collapsed(id)
        });
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index) else {
            return;
        };
        let id = row.id.clone();
        let Some(node) = node_at(&self.nodes, &row.path) else {
            return;
        };
        if node.expandable && !node.opens {
            let expanded = node.expanded;
            self.set_expanded(index, !expanded, cx);
        }
        cx.emit(TreeEvent::Activated(id));
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let last = self.rows.len().saturating_sub(1);
        let next = match self.selected_index() {
            Some(index) if forward => (index + 1).min(last),
            Some(index) => index.saturating_sub(1),
            None => 0,
        };
        self.select_index(next, cx);
    }

    fn collapse_or_parent(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let path = self.rows[index].path.clone();
        if node_at(&self.nodes, &path).is_some_and(|node| node.expandable && node.expanded) {
            self.set_expanded(index, false, cx);
        } else if path.len() > 1
            && let Some(parent) = self
                .rows
                .iter()
                .position(|row| row.path == path[..path.len() - 1])
        {
            self.select_index(parent, cx);
        }
    }

    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let theme = Theme::of(cx).clone();
        let surface = theme.surface(self.surface);
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                let node = node_at(&self.nodes, &row.path)?;
                let depth = row.path.len() - 1;
                let selected = self.selected.as_ref() == Some(&node.id);
                let tone = node.tone.map(|tone| theme.tone(tone));
                let twist = node.expandable.then(|| {
                    let icon = if node.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    };
                    Icon::new(icon)
                        .sized(size::tree_twist(cx))
                        .color(theme.palette.null_text)
                });
                let element = div()
                    .id(("tree-row", index))
                    .flex()
                    .items_center()
                    .gap(size::ICON_GAP)
                    .h(size::tree_row(cx))
                    .w_full()
                    .pl(size::TREE_PADDING + size::INDENT * depth)
                    .pr(size::TREE_PADDING)
                    .border_1()
                    .border_color(transparent_black())
                    .rounded(theme.shape.row_radius)
                    .whitespace_nowrap()
                    .when_some(tone.filter(|_| !selected), |this, tone| this.bg(tone.tint))
                    .map(|this| {
                        if selected {
                            this.bg(surface.selected)
                                .border_color(surface.selected_border)
                                .text_color(surface.selected_text)
                        } else {
                            this.hover(|style| style.bg(surface.hover))
                        }
                    })
                    .child(
                        div()
                            .id(("tree-twist", index))
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .w(size::tree_twist(cx))
                            .h_full()
                            .children(twist)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |tree, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                let expanded = tree
                                    .rows
                                    .get(index)
                                    .and_then(|row| node_at(&tree.nodes, &row.path))
                                    .is_some_and(|node| node.expanded);
                                tree.set_expanded(index, !expanded, cx);
                            })),
                    )
                    .when(node.loading, |this| {
                        this.child(Spinner::new().sized(size::tree_icon(cx)))
                    })
                    .when_some(node.icon.filter(|_| !node.loading), |this, icon| {
                        let icon = Icon::new(icon).sized(size::tree_icon(cx));
                        this.child(match node.icon_tone {
                            Some(tone) => icon.tone(tone),
                            None => icon,
                        })
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .when(node.strong, |this| this.font_weight(FontWeight::SEMIBOLD))
                            .when(node.note && !selected, |this| {
                                this.text_color(surface.secondary)
                            })
                            .child(node.label.clone()),
                    )
                    .when_some(node.tag.clone(), |this, (text, tone)| {
                        this.child(Badge::new(text).tone(tone))
                    })
                    .child(div().flex().flex_1().min_w_0().justify_end().when_some(
                        node.detail.clone(),
                        |this, detail| {
                            this.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(size::tree_small_font(cx))
                                    .text_color(surface.secondary)
                                    .child(detail),
                            )
                        },
                    ))
                    .when_some(node.status, |this, tone| {
                        this.child(
                            div()
                                .flex_none()
                                .size(size::DOT)
                                .rounded_full()
                                .bg(theme.ink(tone)),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |tree, event: &gpui::MouseDownEvent, window, cx| {
                            tree.focus.focus(window, cx);
                            window.prevent_default();
                            tree.select_index(index, cx);
                            if event.click_count == 2 {
                                tree.activate(index, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |tree, event: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            tree.focus.focus(window, cx);
                            tree.select_index(index, cx);
                            tree.open_menu(event.position, window, cx);
                        }),
                    );
                Some(
                    div()
                        .w_full()
                        .pl(theme.shape.row_inset)
                        .pr(theme.shape.row_inset + size::SCROLLBAR)
                        .child(element)
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn open_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(build), Some(id)) = (self.menu.clone(), self.selected.clone()) else {
            return;
        };
        window.defer(cx, move |window, cx| {
            let menu = build(&id, Menu::new(), window, cx);
            window.show_menu(menu, position, cx);
        });
    }
}

impl Focusable for TreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let surface = Theme::of(cx).surface(self.surface);
        div()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(surface.background)
            .text_color(surface.text)
            .text_size(size::tree_font(cx))
            .line_height(size::tree_line(cx))
            .on_action(cx.listener(|tree, _: &TreeUp, _, cx| tree.step(false, cx)))
            .on_action(cx.listener(|tree, _: &TreeDown, _, cx| tree.step(true, cx)))
            .on_action(cx.listener(|tree, _: &TreeExpand, _, cx| {
                if let Some(index) = tree.selected_index() {
                    tree.set_expanded(index, true, cx);
                }
            }))
            .on_action(cx.listener(|tree, _: &TreeCollapse, _, cx| tree.collapse_or_parent(cx)))
            .on_action(cx.listener(|tree, _: &TreeActivate, _, cx| {
                if let Some(index) = tree.selected_index() {
                    tree.activate(index, cx);
                }
            }))
            .on_action(cx.listener(|tree, _: &TreeFirst, _, cx| tree.select_index(0, cx)))
            .on_action(cx.listener(|tree, _: &TreeLast, _, cx| {
                tree.select_index(tree.rows.len().saturating_sub(1), cx);
            }))
            .child(
                uniform_list(
                    "tree-rows",
                    self.rows.len(),
                    cx.processor(|tree, range, _, cx| tree.render_rows(range, cx)),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .size_full(),
            )
            .child(
                div().absolute().inset_0().child(
                    scrollbar("tree-scroll", &self.scroll, gpui::Axis::Vertical, cx)
                        .viewport_from_layout(),
                ),
            )
    }
}
