use gpui::{App, Global, SharedString};

#[derive(Clone)]
pub struct Labels {
    pub cut: SharedString,
    pub copy: SharedString,
    pub paste: SharedString,
    pub select_all: SharedString,
    pub undo: SharedString,
    pub redo: SharedString,
    pub close: SharedString,
    pub minimize: SharedString,
    pub maximize: SharedString,
    pub restore: SharedString,
    pub pin: SharedString,
    pub unpin: SharedString,
    pub open_tabs: SharedString,
    pub show_password: SharedString,
    pub hide_password: SharedString,
    pub clear: SharedString,
}

impl Default for Labels {
    fn default() -> Self {
        Self {
            cut: "Cut".into(),
            copy: "Copy".into(),
            paste: "Paste".into(),
            select_all: "Select All".into(),
            undo: "Undo".into(),
            redo: "Redo".into(),
            close: "Close".into(),
            minimize: "Minimize".into(),
            maximize: "Maximize".into(),
            restore: "Restore".into(),
            pin: "Pin".into(),
            unpin: "Unpin".into(),
            open_tabs: "Open tabs".into(),
            show_password: "Show password".into(),
            hide_password: "Hide password".into(),
            clear: "Clear".into(),
        }
    }
}

impl Global for Labels {}

impl Labels {
    pub fn of(cx: &App) -> &Labels {
        cx.global::<Labels>()
    }
}

pub fn set_labels(labels: Labels, cx: &mut App) {
    cx.set_global(labels);
    cx.refresh_windows();
}
