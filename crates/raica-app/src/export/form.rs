use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    Render, SharedString, Styled as _, Window, div, prelude::FluentBuilder as _,
};
use raica_ui::{
    Button, Dialog, InputState, Segmented, TextField, WindowExt as _,
    theme::{Theme, Tone, size},
};

use super::{folder_shortcuts, moved_to};
use crate::i18n::{Message, tr};

pub struct Every {
    pub fetched: String,
    pub note: String,
}

struct ExportForm {
    note: SharedString,
    every: Option<Every>,
    all: bool,
    file_name: String,
    path: Entity<InputState>,
    problem: Option<Message>,
    replacing: Option<String>,
}

impl ExportForm {
    fn path(&self, cx: &App) -> String {
        self.path.read(cx).value().trim().to_string()
    }

    fn replaces(&self, cx: &App) -> bool {
        self.replacing.as_deref() == Some(self.path(cx).as_str())
    }

    fn accept(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let path = self.path(cx);
        if path.is_empty() {
            return None;
        }
        if std::path::Path::new(&path).is_file() && !self.replaces(cx) {
            self.replacing = Some(path);
            cx.notify();
            return None;
        }
        Some(path)
    }

    fn move_to(
        &mut self,
        directory: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let moved = moved_to(&self.path(cx), directory, &self.file_name);
        self.path.update(cx, |input, cx| {
            let end = moved.len();
            input.set_value(moved, window, cx);
            input.set_selected_range(end..end, cx);
        });
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = chosen.await;
            this.update_in(cx, |form, window, cx| {
                match outcome {
                    Ok(Ok(Some(paths))) => {
                        if let Some(directory) = paths.first() {
                            form.move_to(directory, window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        form.problem = Some(Message::text(|strings| strings.no_folder_picker()));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for ExportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let warning = Theme::of(cx).ink(Tone::Warning);
        let form = cx.entity();
        let browse = form.clone();
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .children(self.every.as_ref().map(|every| {
                let form = form.clone();
                div().flex().child(
                    Segmented::new("export-scope")
                        .item(every.fetched.clone())
                        .item(tr(cx).export_every())
                        .selected(usize::from(self.all))
                        .on_select(move |index, _, cx| {
                            form.update(cx, |form, cx| {
                                form.all = index == 1;
                                cx.notify();
                            })
                        }),
                )
            }))
            .children(
                Some(match &self.every {
                    Some(every) if self.all => every.note.clone().into(),
                    _ => self.note.clone(),
                })
                .filter(|note| self.every.is_some() || !note.is_empty())
                .map(|note| {
                    div()
                        .when(self.every.is_some(), |this| this.min_h(size::line(cx) * 2.))
                        .child(note)
                }),
            )
            .child(TextField::new(&self.path))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(size::BAR_GAP)
                    .children(folder_shortcuts().into_iter().enumerate().map(
                        |(index, (folder, directory))| {
                            let form = form.clone();
                            Button::new(("export-folder", index))
                                .compact()
                                .label(tr(cx).folder(folder))
                                .on_click(move |_, window, cx| {
                                    form.update(cx, |form, cx| form.move_to(&directory, window, cx))
                                })
                        },
                    ))
                    .child(
                        Button::new("export-browse")
                            .compact()
                            .label(tr(cx).choose_folder())
                            .on_click(move |_, window, cx| {
                                browse.update(cx, |form, cx| form.browse(window, cx))
                            }),
                    ),
            )
            .child(
                div()
                    .min_h(size::line(cx))
                    .text_color(warning)
                    .children(match &self.problem {
                        Some(problem) => Some(problem.render(cx)),
                        None => self
                            .replaces(cx)
                            .then(|| SharedString::from(tr(cx).file_exists())),
                    }),
            )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn open(
    title: String,
    note: String,
    every: Option<Every>,
    path: String,
    file_name: String,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(String, bool, &mut Window, &mut App) + 'static,
) {
    let title = SharedString::from(title);
    let end = path.len();
    let input = cx.new(|cx| InputState::new(window, cx).default_value(path));
    let form = cx.new(|_| ExportForm {
        note: note.into(),
        all: every.is_some(),
        every,
        file_name,
        path: input.clone(),
        problem: None,
        replacing: None,
    });
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let on_ok = on_ok.clone();
        let target = form.clone();
        let submit = Rc::new(move |window: &mut Window, cx: &mut App| {
            let Some(path) = target.update(cx, |form, cx| form.accept(cx)) else {
                return false;
            };
            let all = target.read(cx).all;
            on_ok(path, all, window, cx);
            true
        });
        let entered = submit.clone();
        let save = if form.read(cx).replaces(cx) {
            tr(cx).overwrite()
        } else {
            tr(cx).save_file()
        };
        dialog
            .title(title.clone())
            .width(size::dialog_width(cx))
            .on_confirm(move |window, cx| entered(window, cx))
            .child(form.clone())
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("export-cancel")
                            .label(tr(cx).cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("export-ok").primary().label(save).on_click(
                        move |_, window, cx| {
                            if submit(window, cx) {
                                window.close_dialog(cx);
                            }
                        },
                    )),
            )
    });
    input.update(cx, |input, cx| {
        input.focus(window, cx);
        input.set_selected_range(end..end, cx);
    });
}
