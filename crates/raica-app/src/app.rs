use std::{
    cell::Cell,
    env,
    panic::{self, AssertUnwindSafe},
    rc::Rc,
};

use gpui::{App, AppContext as _, Bounds, Menu, MenuItem, px, size};
use raica_domain::Language;
use raica_ui::{Assets, theme::Appearance};

use crate::{
    i18n, keymap,
    services::Services,
    startup::{self, Failure},
    workbench::Workbench,
};

pub fn run(services: Services) {
    if cfg!(target_os = "linux")
        && !startup::has_display(env::var_os("WAYLAND_DISPLAY"), env::var_os("DISPLAY"))
    {
        Failure::NoDisplay.exit();
    }
    let launched = Rc::new(Cell::new(false));
    let reached = launched.clone();
    let application = gpui_platform::application().with_assets(Assets);
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        application.run(move |cx: &mut App| {
            reached.set(true);
            if let Err(error) = raica_ui::init(Appearance::Light, cx) {
                eprintln!("Could not load fonts: {error}");
            }
            i18n::apply(Language::default(), cx);
            keymap::bind(cx);
            cx.set_menus(vec![Menu {
                name: i18n::tr(cx).app_name().into(),
                items: vec![MenuItem::action("Quit", keymap::Quit)],
                disabled: false,
            }]);
            cx.on_app_quit(|_| {
                raica_drivers::close_own_tunnels();
                std::future::ready(())
            })
            .detach();
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            let options = raica_ui::window_options("raica", i18n::tr(cx).app_name(), bounds);
            let opening = raica_ui::open_window(options, cx, move |window, cx| {
                cx.new(|cx| Workbench::new(services, window, cx))
            });
            cx.spawn(async move |_| {
                if let Err(error) = opening.await {
                    Failure::Window(format!("{error:#}")).exit();
                }
            })
            .detach();
            cx.activate(true);
        });
    }));
    if let Err(panic) = outcome {
        if launched.get() {
            panic::resume_unwind(panic);
        }
        Failure::Display(startup::panic_text(panic.as_ref())).exit();
    }
}
