use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Style, Window, relative, size,
};

pub struct Fit {
    wide: AnyElement,
    narrow: AnyElement,
    height: Pixels,
    give: Pixels,
}

impl Fit {
    pub fn new(
        wide: impl IntoElement,
        narrow: impl IntoElement,
        height: Pixels,
        give: Pixels,
    ) -> Self {
        Self {
            wide: wide.into_any_element(),
            narrow: narrow.into_any_element(),
            height,
            give,
        }
    }
}

impl Element for Fit {
    type RequestLayoutState = ();
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = self.height.into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let natural = self.wide.layout_as_root(
            size(
                AvailableSpace::MaxContent,
                AvailableSpace::Definite(bounds.size.height),
            ),
            window,
            cx,
        );
        let wide = natural.width - self.give <= bounds.size.width;
        let chosen = if wide {
            &mut self.wide
        } else {
            &mut self.narrow
        };
        chosen.prepaint_as_root(
            bounds.origin,
            bounds.size.map(AvailableSpace::Definite),
            window,
            cx,
        );
        wide
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        wide: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        if *wide {
            self.wide.paint(window, cx);
        } else {
            self.narrow.paint(window, cx);
        }
    }
}
