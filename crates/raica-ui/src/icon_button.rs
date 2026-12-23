use gpui::ElementId;

use crate::{button::Button, icon::IconName};

pub fn icon_button(id: impl Into<ElementId>, icon: IconName) -> Button {
    Button::new(id).ghost().square().icon(icon)
}
