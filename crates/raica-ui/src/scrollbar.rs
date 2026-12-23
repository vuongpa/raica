use gpui::{
    AnyElement, App, Axis, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, transparent_black,
};
use gpui_base::{Scrollbar, ScrollbarHandle, ScrollbarMode};

use crate::theme::{Theme, size};

pub fn scrollbar<H: ScrollbarHandle + Clone>(
    id: impl Into<ElementId>,
    handle: &H,
    axis: Axis,
    cx: &App,
) -> Scrollbar {
    let theme = Theme::of(cx);
    let thumb = theme.palette.scrollbar_thumb;
    let radius = theme.shape.radius;
    let bar = match axis {
        Axis::Vertical => Scrollbar::vertical(handle),
        Axis::Horizontal => Scrollbar::horizontal(handle),
    };
    bar.id(id).mode(ScrollbarMode::Always).styles(|styles| {
        styles
            .track(|track| track.bg(transparent_black()).width(size::SCROLLBAR))
            .thumb(|style| style.bg(thumb).width(size::SCROLLBAR_THUMB).radius(radius))
            .thumb_hover(|style| style.bg(thumb).width(size::SCROLLBAR_THUMB).radius(radius))
            .thumb_active(|style| style.bg(thumb).width(size::SCROLLBAR_THUMB).radius(radius))
    })
}

#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    children: Vec<AnyElement>,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            children: Vec::new(),
        }
    }
}

impl ParentElement for ScrollArea {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        div()
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .size_full()
            .child(
                div()
                    .id(self.id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .children(self.children),
            )
            .child(div().absolute().inset_0().child(
                scrollbar("scroll-area", &handle, Axis::Vertical, cx).viewport_from_layout(),
            ))
    }
}
