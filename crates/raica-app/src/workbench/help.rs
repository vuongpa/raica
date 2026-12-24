use gpui::{App, ClipboardItem, Window};
use raica_ui::{Button, IconName, MenuItem, Toast, WindowExt as _, theme::Surface};

use crate::{diagnostics, i18n::tr, pro};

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
                .item(MenuItem::new(tr(cx).copy_diagnostics()).on_select(copy_diagnostics))
                .item(MenuItem::new(pro::tr(cx).free_and_pro()).on_select(pro::about))
        })
}

fn copy_diagnostics(window: &mut Window, cx: &mut App) {
    let report = diagnostics::report(cx.compositor_name(), window.gpu_specs().as_ref());
    cx.write_to_clipboard(ClipboardItem::new_string(report));
    window.toast(Toast::success(tr(cx).diagnostics_copied()), cx);
}
