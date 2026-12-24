use std::{ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, Axis, ElementId, IntoElement, ParentElement, Pixels, RenderOnce, Styled,
    Window, div, prelude::FluentBuilder as _,
};
use gpui_base::{h_resizable, resizable_panel, v_resizable};

use crate::theme::{Surface, Theme, size};

#[derive(Default)]
pub struct Pane {
    size: Option<Pixels>,
    range: Option<Range<Pixels>>,
    hidden: bool,
    fixed: bool,
    children: Vec<AnyElement>,
}

impl Pane {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    pub fn size_range(mut self, range: Range<Pixels>) -> Self {
        self.range = Some(range);
        self
    }

    pub fn fixed(mut self) -> Self {
        self.fixed = true;
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.hidden = !visible;
        self
    }
}

impl ParentElement for Pane {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

type Resized = Rc<dyn Fn(&[Pixels], &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Split {
    id: ElementId,
    axis: Axis,
    panes: Vec<Pane>,
    on_resize: Option<Resized>,
}

impl Split {
    pub fn horizontal(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: Axis::Horizontal,
            panes: Vec::new(),
            on_resize: None,
        }
    }

    pub fn vertical(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            axis: Axis::Vertical,
            panes: Vec::new(),
            on_resize: None,
        }
    }

    pub fn on_resize(
        mut self,
        handler: impl Fn(&[Pixels], &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_resize = Some(Rc::new(handler));
        self
    }

    pub fn pane(mut self, pane: Pane) -> Self {
        self.panes.push(pane);
        self
    }
}

impl RenderOnce for Split {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = Theme::of(cx);
        let background = theme.palette.split;
        let border = theme.surface(Surface::Frame).border;
        let accent = theme.palette.accent;
        let axis = self.axis;
        let group = match axis {
            Axis::Horizontal => h_resizable(self.id),
            Axis::Vertical => v_resizable(self.id),
        };
        let group = group.with_handle_appearance(Rc::new(move |handle, _, _| {
            let color = if handle.is_active() { accent } else { border };
            let offset = -(size::SPLIT - size::BORDER) / 2.;
            Some(
                div()
                    .absolute()
                    .bg(background)
                    .border_color(color)
                    .map(|this| match axis {
                        Axis::Horizontal => this
                            .top_0()
                            .bottom_0()
                            .w(size::SPLIT)
                            .ml(offset)
                            .border_l_1()
                            .border_r_1(),
                        Axis::Vertical => this
                            .left_0()
                            .right_0()
                            .h(size::SPLIT)
                            .mt(offset)
                            .border_t_1()
                            .border_b_1(),
                    })
                    .into_any_element(),
            )
        }));
        let group = match self.on_resize {
            Some(handler) => group.on_resize(move |state, window, cx| {
                let sizes = state.read(cx).sizes().clone();
                handler(&sizes, window, cx);
            }),
            None => group,
        };
        self.panes.into_iter().fold(group, |group, pane| {
            let panel = resizable_panel()
                .visible(!pane.hidden)
                .when_some(pane.size, |panel, size| panel.size(size))
                .when_some(pane.range, |panel, range| panel.size_range(range))
                .when(pane.fixed, |panel| panel.fixed())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .children(pane.children),
                );
            group.child(panel)
        })
    }
}
