use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div, prelude::FluentBuilder as _,
};

use crate::{
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    segmented::Segmented,
    theme::{Surface, Theme, size},
};

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type Close = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct SidePanel {
    id: ElementId,
    width: Option<Pixels>,
    segments: Vec<SharedString>,
    selected: usize,
    on_select: Option<Select>,
    on_close: Option<Close>,
    children: Vec<AnyElement>,
}

impl SidePanel {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            width: None,
            segments: Vec::new(),
            selected: 0,
            on_select: None,
            on_close: None,
            children: Vec::new(),
        }
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn segment(mut self, label: impl Into<SharedString>) -> Self {
        self.segments.push(label.into());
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

    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for SidePanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SidePanel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let surface = Theme::of(cx).surface(Surface::Frame);
        let close_label = Labels::of(cx).close.clone();
        let on_select = self.on_select;
        let mut segmented = self
            .segments
            .into_iter()
            .fold(Segmented::new("side-segments").dense(), Segmented::item)
            .selected(self.selected);
        if let Some(on_select) = on_select {
            segmented = segmented.on_select(move |index, window, cx| on_select(index, window, cx));
        }
        div()
            .id(self.id)
            .flex()
            .flex_col()
            .gap(size::GAP)
            .h_full()
            .min_h_0()
            .p(size::GAP)
            .map(|this| match self.width {
                Some(width) => this.w(width).flex_none(),
                None => this.w_full(),
            })
            .bg(surface.background)
            .border_l_1()
            .border_color(surface.border)
            .text_color(surface.text)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .child(segmented)
                    .when_some(self.on_close, |this, on_close| {
                        this.child(
                            icon_button("side-close", IconName::Close)
                                .surface(Surface::Frame)
                                .dense()
                                .monochrome()
                                .tooltip(close_label)
                                .on_click(move |_, window, cx| on_close(window, cx)),
                        )
                    }),
            )
            .children(self.children)
    }
}
