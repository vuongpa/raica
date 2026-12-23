use std::borrow::Cow;

use gpui::App;

pub(crate) const CODE_FONT: &str = "Meslo Wide 105";

#[cfg(not(target_os = "macos"))]
pub(crate) const UI_FONT: &str = "Ubuntu Sans derivative Raica";
#[cfg(target_os = "macos")]
pub(crate) const UI_FONT: &str = ".SystemUIFont";

const FILES: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/MesloWide105-Regular.ttf"),
    include_bytes!("../assets/fonts/MesloWide105-Bold.ttf"),
    include_bytes!("../assets/fonts/UbuntuSansDerivativeRaica-Regular.ttf"),
    include_bytes!("../assets/fonts/UbuntuSansDerivativeRaica-SemiBold.ttf"),
];

pub(crate) fn install(cx: &App) -> gpui::Result<()> {
    cx.text_system()
        .add_fonts(FILES.iter().map(|bytes| Cow::Borrowed(*bytes)).collect())
}
