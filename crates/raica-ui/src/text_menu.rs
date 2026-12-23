use std::rc::Rc;

use gpui::{App, Pixels, Point, SharedString, Window};
use gpui_base::input::{Copy, Cut, InputContextMenuCapabilities, NativeMenu, Paste, SelectAll};

use crate::{
    labels::Labels,
    menu::{Menu, MenuItem},
    shortcut::primary_shortcut,
    window_ext::WindowExt as _,
};

type TextMenu =
    Rc<dyn Fn(NativeMenu, InputContextMenuCapabilities, Point<Pixels>, &mut Window, &mut App)>;

pub(crate) fn text_menu() -> TextMenu {
    Rc::new(|_, capabilities, position, window, cx| {
        let menu = build(&capabilities, cx);
        window.show_menu(menu, position, cx);
    })
}

fn build(capabilities: &InputContextMenuCapabilities, cx: &App) -> Menu {
    let labels = Labels::of(cx);
    let editable = capabilities.is_editable();
    let copyable = capabilities.is_copyable();
    let item = |label: &SharedString, mac, other| {
        let item = MenuItem::new(label.clone());
        match primary_shortcut(mac, other) {
            Some(shortcut) => item.shortcut(shortcut),
            None => item,
        }
    };
    Menu::new()
        .item(
            item(&labels.cut, "cmd-x", "ctrl-x")
                .dispatch(Box::new(Cut))
                .disabled(!editable || !copyable),
        )
        .item(
            item(&labels.copy, "cmd-c", "ctrl-c")
                .dispatch(Box::new(Copy))
                .disabled(!copyable),
        )
        .item(
            item(&labels.paste, "cmd-v", "ctrl-v")
                .dispatch(Box::new(Paste))
                .disabled(!editable),
        )
        .separator()
        .item(item(&labels.select_all, "cmd-a", "ctrl-a").dispatch(Box::new(SelectAll)))
}
