use std::{env, fs, path::PathBuf};

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    ConnectionProfile, Environment, ImportCandidate, ImportFault, ImportList, PasswordUpdate,
    read_dbeaver, read_pgpass,
};
use raica_store::{dbeaver_data_sources, pgpass_file};
use raica_ui::{
    Badge, Button, Checkbox, Dialog, Form, InputState, Segmented, Select, TextField,
    WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::{ConnectionHub, claims_local_remotely, endpoint},
    dialogs::{self, Confirmation},
    i18n::{Message, tr},
    workbench::environment_tone,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Dbeaver,
    Pgpass,
}

impl Source {
    const ALL: [Source; 2] = [Source::Dbeaver, Source::Pgpass];

    fn label(self) -> &'static str {
        match self {
            Source::Dbeaver => "DBeaver",
            Source::Pgpass => ".pgpass",
        }
    }

    fn default_files(self) -> Vec<PathBuf> {
        let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
        match self {
            Source::Dbeaver => {
                dbeaver_data_sources(&home, env::var_os("XDG_DATA_HOME").map(Into::into))
            }
            Source::Pgpass => {
                let file = pgpass_file(&home, env::var_os("PGPASSFILE").map(Into::into));
                Some(file)
                    .filter(|file| file.exists())
                    .into_iter()
                    .collect()
            }
        }
    }
}

fn home_relative(typed: &str) -> PathBuf {
    match (typed.strip_prefix("~/"), env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(typed),
    }
}

enum FileProblem {
    Unreadable(String),
    Content(ImportFault),
}

struct Found {
    files: Vec<PathBuf>,
    list: ImportList,
    problems: Vec<(PathBuf, FileProblem)>,
}

fn read_source(source: Source, chosen: Option<PathBuf>) -> Found {
    let files = chosen.map_or_else(|| source.default_files(), |file| vec![file]);
    let mut list = ImportList::default();
    let mut problems = Vec::new();
    for file in &files {
        let parsed = fs::read_to_string(file)
            .map_err(|error| FileProblem::Unreadable(error.to_string()))
            .and_then(|content| match source {
                Source::Dbeaver => read_dbeaver(&content).map_err(FileProblem::Content),
                Source::Pgpass => Ok(read_pgpass(&content)),
            });
        match parsed {
            Ok(found) => list.merge(found),
            Err(problem) => problems.push((file.clone(), problem)),
        }
    }
    Found {
        files,
        list,
        problems,
    }
}

struct Row {
    candidate: ImportCandidate,
    ticked: bool,
    environment: Option<Environment>,
    saved: bool,
}

struct ImportForm {
    hub: Entity<ConnectionHub>,
    source: Source,
    path: Entity<InputState>,
    loaded_path: String,
    found: Option<Found>,
    rows: Vec<Row>,
    user: Entity<InputState>,
    with_passwords: bool,
    saving: bool,
    failure: Option<Message>,
    task: Option<Task<()>>,
}

pub fn open_import_dialog(hub: Entity<ConnectionHub>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| {
        let mut form = ImportForm {
            hub,
            source: Source::Dbeaver,
            path: cx.new(|cx| InputState::new(window, cx)),
            loaded_path: String::new(),
            found: None,
            rows: Vec::new(),
            user: cx.new(|cx| InputState::new(window, cx)),
            with_passwords: false,
            saving: false,
            failure: None,
            task: None,
        };
        form.load(None, cx);
        form
    });
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let state = form.read(cx);
        let ticked = state.rows.iter().filter(|row| row.ticked).count();
        let ready = state.ready();
        let confirm = form.clone();
        let import = form.clone();
        dialog
            .title(strings.import_connections())
            .width(size::dialog_width(cx) * 1.3)
            .on_confirm(move |window, cx| {
                confirm.update(cx, |form, cx| form.import(window, cx));
                false
            })
            .child(form.clone())
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("cancel")
                            .label(strings.cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("import")
                            .primary()
                            .label(strings.import_count(ticked))
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                import.update(cx, |form, cx| form.import(window, cx))
                            }),
                    ),
            )
    });
}

impl ImportForm {
    fn load(&mut self, chosen: Option<PathBuf>, cx: &mut Context<Self>) {
        let source = self.source;
        self.found = None;
        self.rows.clear();
        self.failure = None;
        let read = cx
            .background_executor()
            .spawn(async move { read_source(source, chosen) });
        self.task = Some(cx.spawn(async move |this, cx| {
            let found = read.await;
            this.update(cx, |form, cx| form.show(found, cx)).ok();
        }));
        cx.notify();
    }

    fn show(&mut self, found: Found, cx: &mut Context<Self>) {
        let saved = self.hub.read(cx).profiles();
        self.rows = found
            .list
            .candidates
            .iter()
            .map(|candidate| {
                let already = saved
                    .iter()
                    .any(|profile| candidate.profile.already_covered_by(profile));
                Row {
                    environment: candidate.environment,
                    candidate: candidate.clone(),
                    ticked: !already,
                    saved: already,
                }
            })
            .collect();
        self.found = Some(found);
        cx.notify();
    }

    fn untick_saved(&mut self, cx: &App) {
        let hub = self.hub.read(cx);
        for row in &mut self.rows {
            if hub.profile(row.candidate.profile.id).is_some() {
                row.saved = true;
                row.ticked = false;
            }
        }
    }

    fn set_source(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if self.source != source && !self.saving {
            self.source = source;
            self.with_passwords = false;
            self.show_path(String::new(), window, cx);
            self.load(None, cx);
        }
    }

    fn show_path(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.loaded_path = path.clone();
        self.path
            .update(cx, |input, cx| input.set_value(path, window, cx));
    }

    fn load_typed_path(&mut self, cx: &mut Context<Self>) -> bool {
        let typed = self.path.read(cx).value().trim().to_string();
        if typed == self.loaded_path || self.saving {
            return false;
        }
        let chosen = Some(typed.as_str())
            .filter(|typed| !typed.is_empty())
            .map(home_relative);
        self.loaded_path = typed;
        self.load(chosen, cx);
        true
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update_in(cx, |form, window, cx| match chosen {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        form.show_path(path.display().to_string(), window, cx);
                        form.load(Some(path), cx)
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    form.failure = Some(Message::text(|strings| strings.no_file_picker()));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn untyped(&self) -> usize {
        self.rows
            .iter()
            .filter(|row| row.ticked && row.environment.is_none())
            .count()
    }

    fn ready(&self) -> bool {
        !self.saving && self.untyped() == 0 && self.rows.iter().any(|row| row.ticked)
    }

    fn lacks_user(&self) -> bool {
        self.rows.iter().any(|row| {
            let profile = &row.candidate.profile;
            row.ticked && profile.engine.capabilities().on_a_server() && profile.user.is_empty()
        })
    }

    fn planned(&self, cx: &App) -> Vec<(ConnectionProfile, PasswordUpdate)> {
        let user = self.user.read(cx).value().trim().to_string();
        self.rows
            .iter()
            .filter(|row| row.ticked)
            .filter_map(|row| Some((row, row.environment?)))
            .map(|(row, environment)| {
                let mut profile = row.candidate.profile.clone();
                profile.environment = environment;
                if profile.engine.capabilities().on_a_server() && profile.user.is_empty() {
                    profile.user = user.clone();
                }
                let password = row
                    .candidate
                    .password
                    .clone()
                    .filter(|_| self.with_passwords)
                    .map_or(PasswordUpdate::Keep, PasswordUpdate::Set);
                (profile, password)
            })
            .collect()
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load_typed_path(cx) || !self.ready() {
            return;
        }
        let planned = self.planned(cx);
        let risky: Vec<&str> = planned
            .iter()
            .filter(|(profile, _)| claims_local_remotely(profile))
            .map(|(profile, _)| profile.name.as_str())
            .collect();
        if risky.is_empty() {
            return self.save(planned, window, cx);
        }
        let strings = tr(cx);
        let message = strings.import_local_message(&risky.join(", "));
        let form = cx.entity();
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.local_remote_title().into(),
                message: message.into(),
                statements: Vec::new(),
                ok_text: strings.keep_local().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| form.update(cx, |form, cx| form.save(planned.clone(), window, cx)),
        );
    }

    fn save(
        &mut self,
        planned: Vec<(ConnectionProfile, PasswordUpdate)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        self.failure = None;
        let write = self.hub.update(cx, |hub, cx| hub.import(planned, cx));
        self.task = Some(
            cx.spawn_in(window, async move |this, cx| match write.await {
                Ok(()) => {
                    cx.update(|window, cx| window.close_dialog(cx)).ok();
                }
                Err(error) => {
                    this.update(cx, |form, cx| {
                        form.saving = false;
                        form.untick_saved(cx);
                        form.failure = Some(Message::error(error));
                        cx.notify();
                    })
                    .ok();
                }
            }),
        );
        cx.notify();
    }

    fn row(&self, index: usize, form: &Entity<Self>, cx: &App) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let palette = Theme::of(cx).clone();
        let row = &self.rows[index];
        let profile = &row.candidate.profile;
        let mut address = vec![profile.engine.label().to_string(), endpoint(profile)];
        if profile.engine.capabilities().on_a_server() {
            address.push(format!("SSL {}", profile.ssl.label()));
        }
        if profile.read_only {
            address.push(strings.read_only_tag().into());
        }
        let mut notes: Vec<String> = row
            .candidate
            .notes
            .iter()
            .map(|note| strings.import_note(note))
            .collect();
        if row.saved {
            notes.insert(0, strings.import_already_saved().into());
        }
        let badge = row.environment.and_then(|environment| {
            let tone = environment_tone(environment)?;
            Some(
                Badge::new(environment.label().to_uppercase())
                    .tone(tone)
                    .solid(),
            )
        });
        let ticked = form.clone();
        let typed = form.clone();
        div()
            .flex()
            .items_start()
            .gap(size::GAP)
            .py(size::TIGHT_GAP)
            .border_b_1()
            .border_color(palette.palette.grid_line)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(size::GAP)
                            .child(
                                Checkbox::new(("import-row", index))
                                    .label(profile.name.clone())
                                    .checked(row.ticked)
                                    .on_change(move |checked, _, cx| {
                                        ticked.update(cx, |form, cx| {
                                            form.rows[index].ticked = checked;
                                            cx.notify();
                                        });
                                    }),
                            )
                            .children(badge),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(palette.palette.hint)
                            .child(address.join(" · ")),
                    )
                    .children(
                        notes
                            .into_iter()
                            .map(|note| div().text_color(palette.ink(Tone::Warning)).child(note)),
                    ),
            )
            .child(
                Select::new(("import-type", index))
                    .width(size::select_narrow(cx))
                    .options(
                        Environment::ALL.map(|environment| strings.environment_name(environment)),
                    )
                    .placeholder(strings.environment_placeholder())
                    .selected(
                        Environment::ALL
                            .iter()
                            .position(|e| Some(*e) == row.environment),
                    )
                    .on_select(move |picked, _, cx| {
                        typed.update(cx, |form, cx| {
                            form.rows[index].environment = Some(Environment::ALL[picked]);
                            cx.notify();
                        });
                    }),
            )
    }
}

impl Render for ImportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let theme = Theme::of(cx).clone();
        let form = cx.entity();
        let warning = theme.ink(Tone::Warning);
        let picked = form.clone();
        let source = Source::ALL
            .iter()
            .fold(Segmented::new("import-source"), |all, source| {
                all.item(source.label())
            })
            .selected(usize::from(self.source == Source::Pgpass))
            .on_select(move |index, window, cx| {
                picked.update(cx, |form, cx| {
                    form.set_source(Source::ALL[index], window, cx)
                });
            });
        let browsed = form.clone();
        let header = div()
            .flex()
            .items_center()
            .gap(size::BAR_GAP)
            .child(source)
            .child(div().flex_1().child(TextField::new(&self.path)))
            .child(
                Button::new("import-browse")
                    .label(strings.choose_file())
                    .disabled(self.saving)
                    .on_click(move |_, window, cx| {
                        browsed.update(cx, |form, cx| form.browse(window, cx))
                    }),
            );
        let mut body = div()
            .flex()
            .flex_col()
            .h(size::dialog_rows(cx, 14.))
            .gap(size::GAP)
            .p(size::PANEL_PADDING)
            .child(header);
        let Some(found) = &self.found else {
            return body.child(div().child(strings.import_reading()));
        };
        let missing = match self.source {
            Source::Dbeaver => strings.import_no_dbeaver(),
            Source::Pgpass => strings.import_no_pgpass(),
        };
        let files: Vec<String> = found
            .files
            .iter()
            .map(|file| file.display().to_string())
            .collect();
        body = body.child(
            div()
                .text_color(theme.palette.hint)
                .child(if files.is_empty() {
                    missing.to_string()
                } else {
                    files.join(", ")
                }),
        );
        body = body.children(found.problems.iter().map(|(file, problem)| {
            let file = file.display().to_string();
            div().text_color(warning).child(match problem {
                FileProblem::Unreadable(detail) => strings.import_unreadable(&file, detail),
                FileProblem::Content(fault) => strings.import_fault(&file, fault),
            })
        }));
        let nothing = self.rows.is_empty() && found.list.skipped.is_empty();
        if nothing && !files.is_empty() && found.problems.is_empty() {
            body = body.child(div().child(strings.import_nothing()));
        }
        if !nothing {
            body = body.child(
                div()
                    .id("import-rows")
                    .flex()
                    .flex_col()
                    .max_h(size::dialog_width(cx) * 0.6)
                    .overflow_y_scroll()
                    .px(size::PADDING)
                    .border_1()
                    .border_color(theme.palette.strong_border)
                    .rounded(theme.shape.radius)
                    .children(
                        (0..self.rows.len())
                            .map(|index| div().flex_none().child(self.row(index, &form, cx))),
                    )
                    .children(found.list.skipped.iter().map(|skip| {
                        div()
                            .flex_none()
                            .py(size::TIGHT_GAP)
                            .text_color(theme.palette.hint)
                            .child(strings.import_skipped(&skip.name, &skip.reason))
                    })),
            );
        }
        if self.lacks_user() {
            body = body.child(
                Form::new()
                    .label_width(size::form_label(cx) * 1.6)
                    .row(strings.import_user(), TextField::new(&self.user)),
            );
        }
        let has_passwords = self.rows.iter().any(|row| row.candidate.password.is_some());
        if has_passwords {
            let picked = form.clone();
            body = body.child(
                Checkbox::new("import-passwords")
                    .label(strings.import_passwords())
                    .checked(self.with_passwords)
                    .on_change(move |checked, _, cx| {
                        picked.update(cx, |form, cx| {
                            form.with_passwords = checked;
                            cx.notify();
                        });
                    }),
            );
        }
        let untyped = self.untyped();
        body.when(
            self.source == Source::Dbeaver && !self.rows.is_empty(),
            |this| this.child(div().child(strings.import_dbeaver_passwords())),
        )
        .when(untyped > 0, |this| {
            this.child(
                div()
                    .text_color(warning)
                    .child(strings.import_untyped(untyped)),
            )
        })
        .when_some(self.failure.as_ref(), |this, failure| {
            this.child(
                div()
                    .text_color(theme.ink(Tone::Danger))
                    .child(failure.render(cx)),
            )
        })
    }
}
