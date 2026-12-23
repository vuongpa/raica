use std::rc::Rc;

use gpui::{App, Bounds, Context, Entity, Pixels, Point, Window};
use gpui_base::Root;

use crate::{
    dialog::Dialog, layers::Layers, menu::Menu, menu_view::MenuOrigin, sheet::Sheet, toast::Toast,
};

fn layers(window: &Window, cx: &App) -> Option<Entity<Layers>> {
    window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<Layers>())
}

fn with_layers(
    window: &mut Window,
    cx: &mut App,
    run: impl FnOnce(&mut Layers, &mut Window, &mut Context<Layers>) + 'static,
) {
    match layers(window, cx) {
        Some(layers) => layers.update(cx, |layers, cx| run(layers, window, cx)),
        None => window.defer(cx, |window, cx| {
            if let Some(layers) = layers(window, cx) {
                layers.update(cx, |layers, cx| run(layers, window, cx));
            }
        }),
    }
}

pub(crate) fn has_menu(window: &Window, cx: &App) -> bool {
    layers(window, cx).is_some_and(|layers| layers.read(cx).has_menu())
}

pub trait WindowExt {
    fn show_menu(&mut self, menu: Menu, position: Point<Pixels>, cx: &mut App);
    fn show_menu_below(&mut self, menu: Menu, anchor: Bounds<Pixels>, cx: &mut App);
    fn close_menu(&mut self, cx: &mut App);
    fn open_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    );
    fn close_dialog(&mut self, cx: &mut App);
    fn close_all_dialogs(&mut self, cx: &mut App);
    fn has_dialog(&self, cx: &App) -> bool;
    fn open_sheet(
        &mut self,
        cx: &mut App,
        build: impl Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    );
    fn close_sheet(&mut self, cx: &mut App);
    fn has_sheet(&self, cx: &App) -> bool;
    fn toast(&mut self, toast: Toast, cx: &mut App);
    fn set_close_guard(
        &mut self,
        cx: &mut App,
        guard: impl Fn(&mut Window, &mut App) -> bool + 'static,
    );
    fn request_window_close(&mut self, cx: &mut App);
}

impl WindowExt for Window {
    fn show_menu(&mut self, menu: Menu, position: Point<Pixels>, cx: &mut App) {
        with_layers(self, cx, move |layers, window, cx| {
            layers.show_menu(menu, MenuOrigin::At(position), window, cx);
        });
    }

    fn show_menu_below(&mut self, menu: Menu, anchor: Bounds<Pixels>, cx: &mut App) {
        with_layers(self, cx, move |layers, window, cx| {
            layers.show_menu(menu, MenuOrigin::Below(anchor), window, cx);
        });
    }

    fn close_menu(&mut self, cx: &mut App) {
        with_layers(self, cx, |layers, window, cx| layers.close_menu(window, cx));
    }

    fn open_dialog(
        &mut self,
        cx: &mut App,
        build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
    ) {
        with_layers(self, cx, |layers, window, cx| {
            layers.open_dialog(Rc::new(build), window, cx);
        });
    }

    fn close_dialog(&mut self, cx: &mut App) {
        with_layers(self, cx, |layers, window, cx| {
            layers.close_dialog(window, cx);
        });
    }

    fn close_all_dialogs(&mut self, cx: &mut App) {
        with_layers(self, cx, |layers, window, cx| {
            layers.close_all_dialogs(window, cx);
        });
    }

    fn has_dialog(&self, cx: &App) -> bool {
        layers(self, cx).is_some_and(|layers| layers.read(cx).has_dialog())
    }

    fn open_sheet(
        &mut self,
        cx: &mut App,
        build: impl Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    ) {
        with_layers(self, cx, |layers, window, cx| {
            layers.open_sheet(Rc::new(build), window, cx);
        });
    }

    fn close_sheet(&mut self, cx: &mut App) {
        with_layers(self, cx, |layers, window, cx| {
            layers.close_sheet(window, cx)
        });
    }

    fn has_sheet(&self, cx: &App) -> bool {
        layers(self, cx).is_some_and(|layers| layers.read(cx).has_sheet())
    }

    fn toast(&mut self, toast: Toast, cx: &mut App) {
        with_layers(self, cx, |layers, _, cx| layers.push_toast(toast, cx));
    }

    fn set_close_guard(
        &mut self,
        cx: &mut App,
        guard: impl Fn(&mut Window, &mut App) -> bool + 'static,
    ) {
        let guard = Rc::new(guard);
        let platform_guard = guard.clone();
        self.on_window_should_close(cx, move |window, cx| platform_guard(window, cx));
        with_layers(self, cx, |layers, _, _| layers.set_guard(guard));
    }

    fn request_window_close(&mut self, cx: &mut App) {
        self.defer(cx, |window, cx| {
            let guard = layers(window, cx).and_then(|layers| layers.read(cx).guard());
            if guard.is_none_or(|guard| guard(window, cx)) {
                window.remove_window();
            }
        });
    }
}
