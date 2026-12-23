use gpui::App;
use raica_ui::{Button, IconName, MenuItem, theme::Surface};

use crate::i18n::tr;

const RELEASES: &str = "https://github.com/vuongpa/raica/releases";

pub(super) fn help_button(tooltip: &'static str) -> Button {
    Button::new("help")
        .surface(Surface::Toolbar)
        .icon(IconName::Info)
        .tooltip(tooltip)
        .menu(|menu, _, cx: &mut App| {
            menu.header(concat!("Raica ", env!("CARGO_PKG_VERSION")))
                .item(
                    MenuItem::new(tr(cx).check_for_updates())
                        .on_select(|_, cx| cx.open_url(RELEASES)),
                )
        })
}
