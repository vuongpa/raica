use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _,
};
use kiki_style::rules;

use crate::{focus::tab_stop, theme::size, window_ext::WindowExt as _};

type Change = Rc<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Checkbox {
    id: ElementId,
    label: Option<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: Option<Change>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            label: None,
            checked: false,
            disabled: false,
            on_change: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reachable = window.has_dialog(cx) && !self.disabled;
        let checked = self.checked;
        let change = self.on_change.filter(|_| !self.disabled);
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .gap(size::GAP)
            .h(size::bar_control(cx))
            .when(self.disabled, |this| this.opacity(rules::DISABLED_OPACITY))
            .child(kiki_ui::checkbox(checked))
            .children(self.label)
            .when(reachable, |this| tab_stop(this, true, cx))
            .when_some(change, |this, change| {
                this.on_click(move |_, window, cx| change(!checked, window, cx))
            })
    }
}
