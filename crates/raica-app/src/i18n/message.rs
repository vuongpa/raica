use std::rc::Rc;

use gpui::{App, SharedString};
use raica_domain::Error;

use super::{Strings, tr};

type Render = dyn Fn(&dyn Strings) -> String;

#[derive(Clone)]
pub struct Message(Rc<Render>);

impl Message {
    pub fn new(render: impl Fn(&dyn Strings) -> String + 'static) -> Self {
        Self(Rc::new(render))
    }

    pub fn text(pick: fn(&dyn Strings) -> &'static str) -> Self {
        Self::new(move |strings| pick(strings).to_string())
    }

    pub fn error(error: Error) -> Self {
        Self::new(move |strings| strings.error(&error))
    }

    pub fn render(&self, cx: &App) -> SharedString {
        (self.0)(tr(cx)).into()
    }
}
