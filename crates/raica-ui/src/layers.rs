use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _,
    InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, deferred, div,
};
use gpui_base::RootPlugin;

use crate::{
    dialog::Dialog,
    menu::Menu,
    menu_view::{MenuOrigin, MenuView},
    sheet::Sheet,
    theme::{Theme, size},
    toast::Toast,
};

const TOASTS_SHOWN: usize = 4;

pub(crate) type DialogBuilder = Rc<dyn Fn(Dialog, &mut Window, &mut App) -> Dialog>;
pub(crate) type SheetBuilder = Rc<dyn Fn(Sheet, &mut Window, &mut App) -> Sheet>;
pub(crate) type CloseGuard = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

struct DialogLayer {
    id: usize,
    build: DialogBuilder,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

struct SheetLayer {
    build: SheetBuilder,
    focus: FocusHandle,
    previous: Option<FocusHandle>,
}

#[derive(Default)]
pub(crate) struct Layers {
    menu: Option<Entity<MenuView>>,
    dialogs: Vec<DialogLayer>,
    sheet: Option<SheetLayer>,
    toasts: Vec<(usize, Toast)>,
    guard: Option<CloseGuard>,
    next_id: usize,
}

impl Layers {
    pub(crate) fn new(_: &mut Window, _: &mut Context<Self>) -> Self {
        Self::default()
    }

    fn take_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id
    }

    pub(crate) fn guard(&self) -> Option<CloseGuard> {
        self.guard.clone()
    }

    pub(crate) fn set_guard(&mut self, guard: CloseGuard) {
        self.guard = Some(guard);
    }

    pub(crate) fn show_menu(
        &mut self,
        menu: Menu,
        origin: MenuOrigin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = match self.menu.take() {
            Some(open) => open.read(cx).previous(),
            None => window.focused(cx),
        };
        if menu.is_empty() {
            return;
        }
        let view = cx.new(|cx| MenuView::new(menu, origin, previous, cx));
        view.focus_handle(cx).focus(window, cx);
        self.menu = Some(view);
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(view) = self.menu.take() {
            if let Some(previous) = view.read(cx).previous() {
                previous.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn open_dialog(
        &mut self,
        build: DialogBuilder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.take_id();
        let focus = cx.focus_handle();
        let previous = window.focused(cx);
        focus.focus(window, cx);
        self.dialogs.push(DialogLayer {
            id,
            build,
            focus,
            previous,
        });
        cx.notify();
    }

    pub(crate) fn close_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog) = self.dialogs.pop() {
            if let Some(previous) = dialog.previous {
                previous.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn close_dialog_id(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.dialogs.iter().position(|dialog| dialog.id == id) else {
            return;
        };
        if at + 1 == self.dialogs.len() {
            return self.close_dialog(window, cx);
        }
        let closed = self.dialogs.remove(at);
        self.dialogs[at].previous = closed.previous;
        cx.notify();
    }

    pub(crate) fn close_all_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.dialogs.is_empty() {
            self.close_dialog(window, cx);
        }
    }

    pub(crate) fn has_menu(&self) -> bool {
        self.menu.is_some()
    }

    pub(crate) fn has_dialog(&self) -> bool {
        !self.dialogs.is_empty()
    }

    pub(crate) fn open_sheet(
        &mut self,
        build: SheetBuilder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let previous = match self.sheet.take() {
            Some(sheet) => sheet.previous,
            None => window.focused(cx),
        };
        focus.focus(window, cx);
        self.sheet = Some(SheetLayer {
            build,
            focus,
            previous,
        });
        cx.notify();
    }

    pub(crate) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.take() {
            if let Some(previous) = sheet.previous {
                previous.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn has_sheet(&self) -> bool {
        self.sheet.is_some()
    }

    pub(crate) fn push_toast(&mut self, toast: Toast, cx: &mut Context<Self>) {
        let id = self.take_id();
        let lifetime = toast.lifetime();
        self.toasts.push((id, toast));
        if self.toasts.len() > TOASTS_SHOWN {
            self.toasts.remove(0);
        }
        cx.spawn(async move |layers, cx| {
            cx.background_executor().timer(lifetime).await;
            let _ = layers.update(cx, |layers, cx| layers.dismiss_toast(id, cx));
        })
        .detach();
        cx.notify();
    }

    fn dismiss_toast(&mut self, id: usize, cx: &mut Context<Self>) {
        self.toasts.retain(|(toast, _)| *toast != id);
        cx.notify();
    }

    fn render_dialogs(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = self.dialogs.len();
        let entries: Vec<(usize, DialogBuilder, FocusHandle)> = self
            .dialogs
            .iter()
            .map(|dialog| (dialog.id, dialog.build.clone(), dialog.focus.clone()))
            .collect();
        let layers = cx.entity().downgrade();
        entries
            .into_iter()
            .enumerate()
            .map(|(index, (id, build, focus))| {
                let dialog = build(Dialog::new(), window, cx);
                let confirm = dialog.on_confirm.clone();
                let cancel = dialog.on_cancel.clone();
                let dismissable = dialog.dismissable;
                let panel = dialog.render_panel(id, window, cx);
                let backdrop = Theme::of(cx).palette.backdrop;
                let layers = layers.clone();
                gpui_base::Dialog::new(cx)
                    .focus_handle(focus)
                    .layer(index, index + 1 == count)
                    .items_start()
                    .pt(size::dialog_top(window.viewport_size().height))
                    .close_on_backdrop_press(false)
                    .close_on_escape(true)
                    .backdrop(div().size_full().bg(backdrop))
                    .popup(panel)
                    .on_ok(move |_, window, cx| {
                        confirm.as_ref().is_some_and(|confirm| confirm(window, cx))
                    })
                    .on_cancel(move |_, window, cx| {
                        if dismissable && let Some(cancel) = &cancel {
                            cancel(window, cx);
                        }
                        dismissable
                    })
                    .request_close(move |_, window, cx| {
                        let layers = layers.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = layers.update(cx, |layers, cx| {
                                layers.close_dialog_id(id, window, cx);
                            });
                        });
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn render_sheet(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?;
        let (build, focus) = (sheet.build.clone(), sheet.focus.clone());
        let panel = build(Sheet::new(), window, cx).render_panel(cx);
        let backdrop = Theme::of(cx).palette.backdrop;
        let layers = cx.entity().downgrade();
        Some(
            deferred(
                gpui_base::Sheet::new(cx)
                    .focus_handle(focus)
                    .overlay(div().absolute().inset_0().bg(backdrop))
                    .surface(panel)
                    .request_close(move |window, cx| {
                        let layers = layers.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = layers.update(cx, |layers, cx| {
                                layers.close_sheet(window, cx);
                            });
                        });
                    }),
            )
            .with_priority(size::SHEET_PRIORITY)
            .into_any_element(),
        )
    }

    fn render_toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.toasts.is_empty() {
            return None;
        }
        let layers = cx.entity().downgrade();
        let cards: Vec<AnyElement> = self
            .toasts
            .iter()
            .map(|(id, toast)| {
                let id = *id;
                let layers = layers.clone();
                toast.render_card(
                    id,
                    move |_, _, cx| {
                        let _ = layers.update(cx, |layers, cx| layers.dismiss_toast(id, cx));
                    },
                    cx,
                )
            })
            .collect();
        Some(
            deferred(
                div()
                    .id("toasts")
                    .absolute()
                    .right(size::TAB_PADDING)
                    .bottom(size::toast_offset(cx))
                    .flex()
                    .flex_col()
                    .gap(size::GAP)
                    .children(cards),
            )
            .with_priority(size::TOAST_PRIORITY)
            .into_any_element(),
        )
    }
}

impl RootPlugin for Layers {
    fn has_open_layers(&self, _: &App) -> bool {
        self.menu.is_some()
            || !self.dialogs.is_empty()
            || self.sheet.is_some()
            || !self.toasts.is_empty()
    }
}

impl Render for Layers {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sheet = self.render_sheet(window, cx);
        let dialogs = self.render_dialogs(window, cx);
        let toasts = self.render_toasts(cx);
        div()
            .size_full()
            .children(sheet)
            .children(dialogs)
            .children(toasts)
            .children(self.menu.clone())
    }
}
