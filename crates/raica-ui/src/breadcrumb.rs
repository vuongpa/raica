use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    icon::{Icon, IconName},
    theme::{Surface, Theme, size},
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Breadcrumb {
    id: ElementId,
    items: Vec<(Option<IconName>, SharedString)>,
    on_select: Option<Select>,
}

impl Breadcrumb {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            items: Vec::new(),
            on_select: None,
        }
    }

    pub fn item(mut self, icon: Option<IconName>, label: impl Into<SharedString>) -> Self {
        self.items.push((icon, label.into()));
        self
    }

    pub fn on_select(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Breadcrumb {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let surface = theme.surface(Surface::Content);
        let chevron = theme.palette.hint;
        let current = self.items.len().saturating_sub(1);
        let on_select = self.on_select;
        let items = self
            .items
            .into_iter()
            .enumerate()
            .map(|(index, (icon, label))| {
                let on_select = on_select.clone();
                div()
                    .flex()
                    .items_center()
                    .gap(size::BAR_GAP)
                    .text_color(if index == current {
                        surface.text
                    } else {
                        surface.secondary
                    })
                    .when(index > 0, |this| {
                        this.child(Icon::new(IconName::ChevronRight).small().color(chevron))
                    })
                    .children(icon.map(Icon::new))
                    .child(
                        div()
                            .id(("crumb", index))
                            .hover(|style| style.underline())
                            .child(label)
                            .when_some(on_select, |this, on_select| {
                                this.on_click(move |_, window, cx| on_select(index, window, cx))
                            }),
                    )
            });
        div()
            .id(self.id)
            .flex()
            .items_center()
            .gap(size::BAR_GAP)
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .children(items)
    }
}
