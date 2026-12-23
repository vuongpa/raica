use gpui::{App, InteractiveElement, MouseButton, Window};

use crate::{menu::Menu, window_ext::WindowExt as _};

pub trait ContextMenuExt: InteractiveElement + Sized {
    fn context_menu(self, build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static) -> Self {
        self.on_mouse_down(MouseButton::Right, move |event, window, cx| {
            cx.stop_propagation();
            window.prevent_default();
            let menu = build(Menu::new(), window, cx);
            window.show_menu(menu, event.position, cx);
        })
    }
}

impl<E: InteractiveElement> ContextMenuExt for E {}
