use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Entity, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div,
};
use gpui_base::input::InputState;

use crate::{
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    text_field::TextField,
    theme::{Surface, Theme, size},
    toolbar::Toolbar,
};

type Press = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct FindBar {
    query: Entity<InputState>,
    options: Vec<AnyElement>,
    status: SharedString,
    previous: Press,
    next: Press,
    close: Press,
}

impl FindBar {
    pub fn new(
        query: &Entity<InputState>,
        previous: impl Fn(&mut Window, &mut App) + 'static,
        next: impl Fn(&mut Window, &mut App) + 'static,
        close: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            query: query.clone(),
            options: Vec::new(),
            status: SharedString::default(),
            previous: Rc::new(previous),
            next: Rc::new(next),
            close: Rc::new(close),
        }
    }

    pub fn option(mut self, element: impl IntoElement) -> Self {
        self.options.push(element.into_any_element());
        self
    }

    pub fn status(mut self, status: impl Into<SharedString>) -> Self {
        self.status = status.into();
        self
    }
}

fn click(press: Press) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| press(window, cx)
}

impl RenderOnce for FindBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let labels = Labels::of(cx).clone();
        let color = Theme::of(cx).surface(Surface::SubBar).text;
        Toolbar::new(Surface::SubBar)
            .child(
                TextField::new(&self.query)
                    .compact()
                    .code()
                    .width(size::menu_width(cx)),
            )
            .children(self.options)
            .child(
                icon_button("find-previous", IconName::ChevronUp)
                    .compact()
                    .tooltip(labels.previous_match.clone())
                    .on_click(click(self.previous)),
            )
            .child(
                icon_button("find-next", IconName::ChevronDown)
                    .compact()
                    .tooltip(labels.next_match.clone())
                    .on_click(click(self.next)),
            )
            .child(div().text_color(color).child(self.status))
            .end(
                icon_button("find-close", IconName::Close)
                    .compact()
                    .tooltip(labels.close.clone())
                    .on_click(click(self.close)),
            )
    }
}
