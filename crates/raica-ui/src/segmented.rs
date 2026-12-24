use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    focus::tab_stop,
    theme::{Theme, size},
    window_ext::WindowExt as _,
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    items: Vec<SharedString>,
    selected: usize,
    on_select: Option<Select>,
}

impl Segmented {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected: 0,
            on_select: None,
        }
    }

    pub fn item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push(label.into());
        self
    }

    pub fn selected(mut self, selected: usize) -> Self {
        self.selected = selected;
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reachable = window.has_dialog(cx);
        let theme = Theme::of(cx);
        let normal = theme.palette.segment;
        let active = theme.palette.segment_selected;
        let radius = theme.shape.radius;
        let inner = radius - size::BORDER;
        let count = self.items.len();
        let selected = self.selected;
        let on_select = self.on_select;
        let items = self.items.into_iter().enumerate().map(|(index, label)| {
            let style = if index == selected { active } else { normal };
            let on_select = on_select.clone();
            div()
                .id(("segment", index))
                .flex()
                .items_center()
                .h_full()
                .px(size::TAB_PADDING)
                .bg(style.background)
                .text_color(style.text)
                .when(index == 0, |this| this.rounded_l(inner))
                .when(index + 1 == count, |this| this.rounded_r(inner))
                .when(index > 0, |this| {
                    this.border_l_1().border_color(normal.border)
                })
                .when(index != selected, |this| {
                    this.hover(|hover| hover.bg(normal.hover))
                })
                .child(label)
                .when(reachable, |this| tab_stop(this, false, cx))
                .when_some(on_select, |this, on_select| {
                    this.on_click(move |_, window, cx| on_select(index, window, cx))
                })
        });
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .h(size::SEGMENT)
            .border_1()
            .border_color(normal.border)
            .rounded(radius)
            .whitespace_nowrap()
            .children(items)
    }
}
