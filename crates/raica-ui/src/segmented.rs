use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{
    focus::tab_stop,
    theme::{Theme, size},
    window_ext::WindowExt as _,
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

enum Item {
    Label(SharedString),
    Swatch(Hsla),
}

#[derive(IntoElement)]
pub struct Segmented {
    id: ElementId,
    items: Vec<Item>,
    selected: usize,
    dense: bool,
    on_select: Option<Select>,
}

impl Segmented {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            selected: 0,
            dense: false,
            on_select: None,
        }
    }

    pub fn item(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push(Item::Label(label.into()));
        self
    }

    pub fn swatch(mut self, color: Hsla) -> Self {
        self.items.push(Item::Swatch(color));
        self
    }

    pub fn dense(mut self) -> Self {
        self.dense = true;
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
        let inner = (radius - size::BORDER).max(px(0.));
        let count = self.items.len();
        let selected = self.selected;
        let (height, padding) = if self.dense {
            (size::segment(cx), size::TAB_PADDING)
        } else {
            (size::control(cx), size::BUTTON_PADDING)
        };
        let on_select = self.on_select;
        let items = self.items.into_iter().enumerate().map(|(index, item)| {
            let style = if index == selected { active } else { normal };
            let on_select = on_select.clone();
            div()
                .id(("segment", index))
                .flex()
                .items_center()
                .h_full()
                .px(padding)
                .bg(style.background)
                .text_color(style.text)
                .when(index == selected, |this| {
                    this.font_weight(FontWeight::SEMIBOLD)
                })
                .when(index == 0, |this| this.rounded_l(inner))
                .when(index + 1 == count, |this| this.rounded_r(inner))
                .when(index > 0, |this| {
                    this.border_l_1().border_color(normal.border)
                })
                .when(index != selected, |this| {
                    this.hover(|hover| hover.bg(normal.hover))
                        .active(|pressed| pressed.bg(normal.press))
                })
                .map(|this| match item {
                    Item::Label(label) => this.child(label),
                    Item::Swatch(color) => this.child(
                        div()
                            .size(size::icon(cx))
                            .bg(color)
                            .border_1()
                            .border_color(if index == selected {
                                style.text
                            } else {
                                normal.border
                            })
                            .rounded(inner),
                    ),
                })
                .when(reachable, |this| tab_stop(this, false, cx))
                .when_some(on_select, |this, on_select| {
                    this.on_click(move |_, window, cx| on_select(index, window, cx))
                })
        });
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .h(height)
            .border_1()
            .border_color(normal.border)
            .rounded(radius)
            .whitespace_nowrap()
            .children(items)
    }
}
