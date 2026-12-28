use std::rc::Rc;

use gpui::{
    App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
    transparent_black,
};

use crate::{
    focus::tab_stop,
    theme::{Surface, Theme, size},
    window_ext::WindowExt as _,
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct UnderlineTabs {
    id: ElementId,
    items: Vec<SharedString>,
    selected: usize,
    on_select: Option<Select>,
}

impl UnderlineTabs {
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

impl RenderOnce for UnderlineTabs {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reachable = window.has_dialog(cx);
        let theme = Theme::of(cx);
        let content = theme.surface(Surface::Content);
        let accent = theme.palette.accent;
        let selected = self.selected;
        let on_select = self.on_select;
        let items = self.items.into_iter().enumerate().map(|(index, label)| {
            let on_select = on_select.clone();
            let active = index == selected;
            div()
                .id(("underline-tab", index))
                .flex()
                .items_center()
                .h_full()
                .border_b_2()
                .border_color(if active { accent } else { transparent_black() })
                .when(!active, |this| this.text_color(content.secondary))
                .when(active, |this| this.font_weight(FontWeight::SEMIBOLD))
                .child(label)
                .when(reachable, |this| tab_stop(this, true, cx))
                .when_some(on_select, |this, on_select| {
                    this.on_click(move |_, window, cx| on_select(index, window, cx))
                })
        });
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .w_full()
            .h(size::dialog_header(cx))
            .px(size::PANEL_PADDING)
            .gap(size::PANEL_PADDING + size::GHOST_PADDING)
            .border_b_1()
            .border_color(content.border)
            .whitespace_nowrap()
            .children(items)
    }
}
