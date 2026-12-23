use std::{cell::Cell, rc::Rc};

use gpui::{Bounds, Pixels, Point, Size, point, px, size};
use gpui_base::ScrollbarHandle;

#[derive(Clone, Default)]
pub(super) struct HorizontalScroll {
    state: Rc<Cell<State>>,
}

#[derive(Clone, Copy, Default)]
struct State {
    scrolled: Pixels,
    viewport: Bounds<Pixels>,
    content: Pixels,
}

impl HorizontalScroll {
    pub(super) fn scrolled(&self) -> Pixels {
        self.state.get().scrolled
    }

    pub(super) fn viewport_width(&self) -> Pixels {
        self.state.get().viewport.size.width
    }

    pub(super) fn overflows(&self) -> bool {
        let state = self.state.get();
        state.content > state.viewport.size.width
    }

    pub(super) fn set_viewport(&self, viewport: Bounds<Pixels>) -> bool {
        let mut state = self.state.get();
        if state.viewport == viewport {
            return false;
        }
        state.viewport = viewport;
        self.state.set(state);
        self.scroll_to(state.scrolled);
        true
    }

    pub(super) fn set_content(&self, content: Pixels) {
        let mut state = self.state.get();
        state.content = content;
        self.state.set(state);
        self.scroll_to(state.scrolled);
    }

    pub(super) fn scroll_to(&self, scrolled: Pixels) -> bool {
        let mut state = self.state.get();
        let furthest = if state.viewport.size.width > px(0.) {
            (state.content - state.viewport.size.width).max(px(0.))
        } else {
            state.content
        };
        let next = scrolled.max(px(0.)).min(furthest);
        let moved = next != state.scrolled;
        state.scrolled = next;
        self.state.set(state);
        moved
    }

    pub(super) fn reveal(&self, left: Pixels, width: Pixels) {
        let viewport = self.viewport_width();
        let scrolled = self.scrolled();
        if left < scrolled {
            self.scroll_to(left);
        } else if left + width > scrolled + viewport {
            self.scroll_to((left + width - viewport).min(left));
        }
    }
}

impl ScrollbarHandle for HorizontalScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.state.get().viewport
    }

    fn offset(&self) -> Point<Pixels> {
        point(-self.scrolled(), px(0.))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.scroll_to(-offset.x);
    }

    fn content_size(&self) -> Size<Pixels> {
        let state = self.state.get();
        size(state.content, state.viewport.size.height)
    }
}
