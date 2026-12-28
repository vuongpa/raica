use std::borrow::Cow;

use gpui::{App, SharedString, font, px};

pub(crate) const CODE_FONT: &str = "Meslo Wide 105";

#[cfg(target_os = "macos")]
pub(crate) fn ui_font(cx: &App) -> &'static str {
    let names = cx.text_system().all_font_names();
    if names
        .iter()
        .any(|name| name == "Lucida Grande" || name == "LucidaGrande")
    {
        "Lucida Grande"
    } else {
        ".SystemUIFont"
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn ui_font(_cx: &App) -> &'static str {
    "Ubuntu Sans derivative Raica"
}

const FILES: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/MesloWide105-Regular.ttf"),
    include_bytes!("../assets/fonts/MesloWide105-Bold.ttf"),
    include_bytes!("../assets/fonts/UbuntuSansDerivativeRaica-Regular.ttf"),
    include_bytes!("../assets/fonts/UbuntuSansDerivativeRaica-SemiBold.ttf"),
];

fn installed(cx: &App, bundled: &str) -> Vec<SharedString> {
    let mut names = cx.text_system().all_font_names();
    names.retain(|name| !name.starts_with('.') && name != bundled);
    names.sort();
    names.dedup();
    names.into_iter().map(Into::into).collect()
}

pub fn interface_families(cx: &App) -> Vec<SharedString> {
    installed(cx, ui_font(cx))
}

pub fn code_families(cx: &App) -> Vec<SharedString> {
    let text = cx.text_system();
    installed(cx, CODE_FONT)
        .into_iter()
        .filter(|name| {
            let id = text.resolve_font(&font(name.clone()));
            let advance = |character| text.advance(id, px(12.), character).ok();
            advance('i').is_some() && advance('i') == advance('W')
        })
        .collect()
}

pub(crate) fn install(cx: &App) -> gpui::Result<()> {
    cx.text_system()
        .add_fonts(FILES.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}
