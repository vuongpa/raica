use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, PathPromptOptions,
    Render, Styled as _, Task, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    ConnectionProfile, Engine, Environment, PasswordHome, PasswordUpdate, Result, SslMode,
};
use raica_ui::{
    Badge, Button, Checkbox, Dialog, Form, InputState, PasswordField, Segmented, Select, TextField,
    UnderlineTabs, WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::{
        ConnectionHub, LinkState, claims_local_remotely,
        draft::{DEFAULT_HOST, ProfileDraft, password_update},
        reconnects, unverified_risk,
    },
    dialogs::{self, Confirmation},
    i18n::{Message, tr},
    workbench::environment_tone,
};

enum Status {
    Idle,
    Working(Message),
    Succeeded(Message),
    Failed(Message),
}

struct ConnectionForm {
    hub: Entity<ConnectionHub>,
    tab: usize,
    draft: ProfileDraft,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    database: Entity<InputState>,
    root_cert: Entity<InputState>,
    status: Status,
    task: Option<Task<()>>,
    awaiting_password: bool,
    stored_password: Option<Option<String>>,
    password_home: Option<PasswordHome>,
}

pub fn open_connection_dialog(
    hub: Entity<ConnectionHub>,
    existing: Option<ConnectionProfile>,
    window: &mut Window,
    cx: &mut App,
) {
    let editing = existing.is_some();
    let form = cx.new(|cx| ConnectionForm::new(hub, existing, window, cx));
    let name = form.read(cx).name.clone();
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let state = form.read(cx);
        let busy = state.busy();
        let unclassified = state.draft.environment.is_none();
        let testing = matches!(state.status, Status::Working(_));
        let confirm = form.clone();
        let heading = if editing {
            strings.edit_connection_title()
        } else {
            strings.new_connection()
        };
        dialog
            .title(format!("{heading} · {}", state.draft.engine.label()))
            .flush()
            .width(size::DIALOG_WIDTH)
            .on_confirm(move |window, cx| {
                confirm.update(cx, |form, cx| form.submit(window, cx));
                false
            })
            .child(form.clone())
            .footer_start(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("test")
                            .label(strings.test_connection())
                            .loading(testing)
                            .disabled(busy)
                            .on_click({
                                let form = form.clone();
                                move |_, _, cx| form.update(cx, |form, cx| form.test(cx))
                            }),
                    )
                    .when(testing, |this| {
                        let form = form.clone();
                        this.child(
                            Button::new("cancel-test")
                                .ghost()
                                .label(strings.cancel_test())
                                .on_click(move |_, _, cx| {
                                    form.update(cx, |form, cx| form.cancel_test(cx))
                                }),
                        )
                    }),
            )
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
                        Button::new("finish")
                            .primary()
                            .label(strings.finish())
                            .disabled(busy || unclassified)
                            .on_click({
                                let form = form.clone();
                                move |_, window, cx| {
                                    form.update(cx, |form, cx| form.save(window, cx))
                                }
                            }),
                    ),
            )
    });
    name.update(cx, |name, cx| name.focus(window, cx));
}

fn field(window: &mut Window, cx: &mut App, value: &str, placeholder: &str) -> Entity<InputState> {
    let value = value.to_string();
    let placeholder = placeholder.to_string();
    cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    })
}

impl ConnectionForm {
    fn new(
        hub: Entity<ConnectionHub>,
        existing: Option<ConnectionProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = match &existing {
            Some(profile) => ProfileDraft {
                id: profile.id,
                engine: profile.engine,
                ssl: Some(profile.ssl),
                ssl_root_cert: profile.ssl_root_cert.clone(),
                ask_password: profile.ask_password,
                environment: Some(profile.environment),
                read_only: profile.read_only,
                show_all_databases: profile.show_all_databases,
                name: profile.name.clone(),
                host: profile.host.clone(),
                port: profile
                    .port
                    .map(|port| port.to_string())
                    .unwrap_or_default(),
                user: profile.user.clone(),
                database: profile.database.clone(),
            },
            None => ProfileDraft::default(),
        };
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let asks = existing
            .as_ref()
            .is_some_and(|profile| profile.ask_password);
        let probe = hub.read(cx).password_home(cx);
        cx.spawn(async move |this, cx| {
            let home = probe.await.ok();
            this.update(cx, |form, cx| {
                form.password_home = home;
                cx.notify();
            })
            .ok();
        })
        .detach();
        if let Some(profile) = existing.as_ref().filter(|_| !asks) {
            let load = hub.read(cx).password(profile.id, cx);
            cx.spawn_in(window, async move |this, cx| {
                let loaded = load.await;
                this.update_in(cx, |form, window, cx| form.prefill(loaded, window, cx))
                    .ok();
            })
            .detach();
        }
        let strings = tr(cx);
        let host = field(window, cx, &draft.host, DEFAULT_HOST);
        cx.observe(&host, |_, _, cx| cx.notify()).detach();
        Self {
            awaiting_password: existing.is_some() && !asks,
            name: field(window, cx, &draft.name, strings.name_placeholder()),
            host,
            root_cert: field(window, cx, &draft.ssl_root_cert, ""),
            port: field(window, cx, &draft.port, strings.default_port_placeholder()),
            user: field(window, cx, &draft.user, "postgres"),
            database: field(window, cx, &draft.database, strings.database_placeholder()),
            password,
            hub,
            tab: 0,
            draft,
            status: Status::Idle,
            task: None,
            stored_password: None,
            password_home: None,
        }
    }

    fn prefill(
        &mut self,
        stored: Result<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.awaiting_password = false;
        self.stored_password = stored.as_ref().ok().cloned();
        match stored {
            Ok(Some(secret)) => self
                .password
                .update(cx, |input, cx| input.set_value(secret, window, cx)),
            Ok(None) => {}
            Err(error) => {
                self.status = Status::Failed(Message::new(move |strings| {
                    strings.stored_password_unreadable(&strings.error(&error))
                }))
            }
        }
        cx.notify();
    }

    fn collect(&mut self, cx: &mut Context<Self>) -> Option<(ConnectionProfile, String)> {
        let read = |input: &Entity<InputState>, cx: &App| input.read(cx).value().to_string();
        self.draft.name = read(&self.name, cx);
        self.draft.host = read(&self.host, cx);
        self.draft.port = read(&self.port, cx);
        self.draft.user = read(&self.user, cx);
        self.draft.database = read(&self.database, cx);
        self.draft.ssl_root_cert = read(&self.root_cert, cx);
        let password = read(&self.password, cx);
        match self.draft.build() {
            Ok(profile) => Some((profile, password)),
            Err(problem) => {
                self.status = Status::Failed(Message::new(move |strings| {
                    strings.draft_error(problem).into()
                }));
                cx.notify();
                None
            }
        }
    }

    fn test(&mut self, cx: &mut Context<Self>) {
        let chosen = self.draft.environment;
        self.draft.environment = chosen.or(Some(Environment::Prod));
        let collected = self.collect(cx);
        self.draft.environment = chosen;
        let Some((profile, password)) = collected else {
            return;
        };
        let password = Some(password).filter(|password| !password.is_empty());
        let check = self.hub.read(cx).test(profile, password, cx);
        self.status = Status::Working(Message::text(|strings| strings.testing_connection()));
        self.task = Some(cx.spawn(async move |this, cx| {
            let outcome = check.await;
            this.update(cx, |form, cx| {
                form.status = match outcome {
                    Ok(transport) => Status::Succeeded(Message::new(move |strings| {
                        let done = strings.connection_succeeded();
                        match transport {
                            Some(transport) => format!("{done} · {}", strings.transport(transport)),
                            None => done.into(),
                        }
                    })),
                    Err(error) => Status::Failed(Message::error(error)),
                };
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn cancel_test(&mut self, cx: &mut Context<Self>) {
        self.task = None;
        self.status = Status::Idle;
        cx.notify();
    }

    fn busy(&self) -> bool {
        matches!(self.status, Status::Working(_)) || self.awaiting_password
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy() {
            self.save(window, cx);
        }
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((profile, password)) = self.collect(cx) else {
            return;
        };
        let password = password_update(
            profile.ask_password,
            self.stored_password.as_ref(),
            &password,
        );
        let confirmed = self
            .hub
            .read(cx)
            .profile(profile.id)
            .is_some_and(|saved| claims_local_remotely(saved) && saved.host == profile.host);
        if claims_local_remotely(&profile) && !confirmed {
            let strings = tr(cx);
            let form = cx.entity();
            return dialogs::confirm(
                Confirmation {
                    target: Some((&profile).into()),
                    title: strings.local_remote_title().into(),
                    message: strings.local_remote_message(&profile.host).into(),
                    statements: Vec::new(),
                    ok_text: strings.keep_local().into(),
                    danger: true,
                },
                window,
                cx,
                move |window, cx| {
                    form.update(cx, |form, cx| {
                        form.apply(profile.clone(), password.clone(), window, cx)
                    })
                },
            );
        }
        self.apply(profile, password, window, cx)
    }

    fn apply(
        &mut self,
        profile: ConnectionProfile,
        password: PasswordUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        let reconnect = hub
            .profile(profile.id)
            .is_some_and(|saved| reconnects(saved, &profile) || password != PasswordUpdate::Keep);
        let connect = hub.profile(profile.id).is_none()
            || (reconnect && hub.state(&hub.key(profile.id, "")) != LinkState::Closed);
        let writes = if reconnect {
            hub.uncommitted(profile.id)
        } else {
            0
        };
        if writes == 0 {
            return self.write(profile, password, reconnect, connect, window, cx);
        }
        let strings = tr(cx);
        let target = self.hub.read(cx).profile(profile.id).map(Into::into);
        let form = cx.entity();
        dialogs::confirm(
            Confirmation {
                target,
                title: strings.disconnect().into(),
                message: strings.uncommitted_lost(writes).into(),
                statements: Vec::new(),
                ok_text: strings.save_and_disconnect().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                form.update(cx, |form, cx| {
                    form.write(profile.clone(), password.clone(), true, connect, window, cx)
                })
            },
        );
    }

    fn write(
        &mut self,
        profile: ConnectionProfile,
        password: PasswordUpdate,
        reconnect: bool,
        connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = profile.id;
        let hub = self.hub.clone();
        let write = hub.update(cx, |hub, cx| {
            hub.save_profile(profile, password, reconnect, cx)
        });
        self.status = Status::Working(Message::text(|strings| strings.saving()));
        self.task = Some(
            cx.spawn_in(window, async move |this, cx| match write.await {
                Ok(()) => {
                    cx.update(|window, cx| {
                        window.close_dialog(cx);
                        if connect {
                            hub.update(cx, |hub, cx| {
                                let key = hub.key(id, "");
                                hub.session(&key, cx)
                            })
                            .detach();
                        }
                    })
                    .ok();
                }
                Err(error) => {
                    this.update(cx, |form, cx| {
                        form.status = Status::Failed(Message::error(error));
                        cx.notify();
                    })
                    .ok();
                }
            }),
        );
        cx.notify();
    }

    fn set_engine(&mut self, engine: Engine, window: &mut Window, cx: &mut Context<Self>) {
        self.draft.engine = engine;
        let strings = tr(cx);
        let (user, database) = match engine {
            Engine::Postgres => ("postgres", strings.database_placeholder()),
            Engine::Mysql => ("root", strings.database_placeholder()),
            Engine::Sqlite => ("", strings.sqlite_path_placeholder()),
        };
        self.user
            .update(cx, |input, cx| input.set_placeholder(user, window, cx));
        self.database
            .update(cx, |input, cx| input.set_placeholder(database, window, cx));
        cx.notify();
    }

    fn browse(&mut self, target: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| match chosen.await {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    let path = path.display().to_string();
                    target
                        .update_in(cx, |input, window, cx| input.set_value(path, window, cx))
                        .ok();
                }
            }
            Ok(Ok(None)) => {}
            _ => {
                this.update(cx, |form, cx| {
                    form.status = Status::Failed(Message::text(|strings| strings.no_file_picker()));
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}

impl Render for ConnectionForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = self.draft.engine;
        let networked = engine != Engine::Sqlite;
        let strings = tr(cx);
        let palette = Theme::of(cx).clone();
        let form = cx.entity();
        let engine_index = Engine::ALL.iter().position(|e| *e == engine).unwrap_or(0);
        let environment = self.draft.environment;
        let environment_index = Environment::ALL
            .iter()
            .position(|e| Some(*e) == environment);
        let host = self.host.read(cx).value().to_string();
        let ssl_mode = self
            .draft
            .ssl
            .unwrap_or_else(|| SslMode::default_for(&host));
        let ssl_index = SslMode::ALL
            .iter()
            .position(|s| *s == ssl_mode)
            .unwrap_or(0);

        let picked = form.clone();
        let engines = Engine::ALL
            .iter()
            .fold(Segmented::new("engine"), |all, engine| {
                all.item(engine.label())
            })
            .selected(engine_index)
            .on_select(move |index, window, cx| {
                picked.update(cx, |form, cx| {
                    form.set_engine(Engine::ALL[index], window, cx)
                });
            });
        let picked = form.clone();
        let environments = Select::new("environment")
            .fill()
            .options(Environment::ALL.map(|environment| strings.environment_name(environment)))
            .placeholder(strings.environment_placeholder())
            .selected(environment_index)
            .on_select(move |index, _, cx| {
                picked.update(cx, |form, cx| {
                    form.draft.environment = Some(Environment::ALL[index]);
                    cx.notify();
                });
            });
        let picked = form.clone();
        let ssl = SslMode::ALL
            .iter()
            .fold(Segmented::new("ssl"), |all, mode| all.item(mode.label()))
            .selected(ssl_index)
            .on_select(move |index, _, cx| {
                picked.update(cx, |form, cx| {
                    form.draft.ssl = Some(SslMode::ALL[index]);
                    form.status = Status::Idle;
                    cx.notify();
                });
            });

        let mut fields = Form::new()
            .label_width(size::FORM_LABEL)
            .row(strings.database_kind(), div().flex().child(engines));
        if networked {
            fields = fields
                .row(
                    "Host",
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(size::GAP)
                        .child(div().flex_1().child(TextField::new(&self.host)))
                        .child("Port")
                        .child(div().w(size::PORT_WIDTH).child(TextField::new(&self.port))),
                )
                .row("Database", TextField::new(&self.database))
                .row("Username", TextField::new(&self.user))
                .row(strings.password(), PasswordField::new(&self.password));
            let note = if self.draft.ask_password {
                Some((Tone::Neutral, strings.password_not_saved()))
            } else {
                self.password_home.map(|home| {
                    let tone = if home == PasswordHome::Keyring {
                        Tone::Neutral
                    } else {
                        Tone::Warning
                    };
                    (tone, strings.password_home(home))
                })
            };
            let picked = form.clone();
            fields = fields.unlabeled(
                Checkbox::new("ask-password")
                    .label(strings.ask_every_time())
                    .checked(self.draft.ask_password)
                    .on_change(move |checked, _, cx| {
                        picked.update(cx, |form, cx| {
                            form.draft.ask_password = checked;
                            cx.notify();
                        });
                    }),
            );
            if let Some((tone, note)) = note {
                let color = (tone == Tone::Warning).then(|| palette.ink(tone));
                fields = fields.unlabeled(
                    div()
                        .w_full()
                        .when_some(color, |this, color| this.text_color(color))
                        .child(note),
                );
            }
        } else {
            let picked = form.clone();
            fields = fields.row(
                strings.database_file(),
                div()
                    .flex()
                    .w_full()
                    .gap(size::BAR_GAP)
                    .child(div().flex_1().child(TextField::new(&self.database)))
                    .child(Button::new("browse").label(strings.choose_file()).on_click(
                        move |_, window, cx| {
                            picked.update(cx, |form, cx| {
                                let target = form.database.clone();
                                form.browse(target, window, cx)
                            })
                        },
                    )),
            );
        }
        let badge = environment.and_then(|environment| {
            let tone = environment_tone(environment)?;
            Some(
                Badge::new(environment.label().to_uppercase())
                    .tone(tone)
                    .solid(),
            )
        });
        fields = fields
            .row(strings.connection_name(), TextField::new(&self.name))
            .row(
                strings.environment(),
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(size::GAP)
                    .child(environments)
                    .children(badge),
            );
        if environment
            .is_some_and(|environment| unverified_risk(engine, environment, &host, ssl_mode))
        {
            fields = fields.unlabeled(div().text_color(palette.ink(Tone::Warning)).child(
                if ssl_mode == SslMode::Disable {
                    strings.connection_not_encrypted()
                } else {
                    strings.identity_not_verified()
                },
            ));
        }
        if engine == Engine::Postgres {
            let picked = form.clone();
            fields = fields.unlabeled(
                Checkbox::new("show-all")
                    .label(strings.show_all_databases())
                    .checked(self.draft.show_all_databases)
                    .on_change(move |checked, _, cx| {
                        picked.update(cx, |form, cx| {
                            form.draft.show_all_databases = checked;
                            cx.notify();
                        });
                    }),
            );
        }
        let picked = form.clone();
        fields = fields.unlabeled(
            Checkbox::new("read-only")
                .label(strings.read_only_option())
                .checked(self.draft.read_only)
                .on_change(move |checked, _, cx| {
                    picked.update(cx, |form, cx| {
                        form.draft.read_only = checked;
                        cx.notify();
                    });
                }),
        );
        let driver = self.tab == 1 && networked;
        let driver_page = driver.then(|| {
            let mut page = Form::new()
                .label_width(size::FORM_LABEL)
                .row("SSL", div().flex().child(ssl))
                .unlabeled(
                    div()
                        .when(!ssl_mode.verifies(), |this| {
                            this.text_color(palette.ink(Tone::Warning))
                        })
                        .child(strings.ssl_outcome(ssl_mode)),
                );
            if ssl_mode.verifies() {
                let picked = form.clone();
                page = page.row(
                    strings.ca_file(),
                    div()
                        .flex()
                        .w_full()
                        .gap(size::BAR_GAP)
                        .child(div().flex_1().child(TextField::new(&self.root_cert)))
                        .child(
                            Button::new("browse-ca")
                                .label(strings.choose_file())
                                .on_click(move |_, window, cx| {
                                    picked.update(cx, |form, cx| {
                                        let target = form.root_cert.clone();
                                        form.browse(target, window, cx)
                                    })
                                }),
                        ),
                );
                page = page.unlabeled(div().child(if ssl_mode == SslMode::VerifyCa {
                    strings.ca_file_required()
                } else {
                    strings.ca_file_optional()
                }));
            }
            page
        });
        let page = div()
            .relative()
            .child(div().when(driver, |this| this.invisible()).child(fields))
            .children(driver_page.map(|page| div().absolute().inset_0().child(page)));
        let picked = form.clone();
        let mut tabs = UnderlineTabs::new("connection-tabs").item(strings.main_tab());
        if networked {
            tabs = tabs.item(strings.driver_properties());
        }
        let tabs = tabs
            .selected(usize::from(driver))
            .on_select(move |index, _, cx| {
                picked.update(cx, |form, cx| {
                    form.tab = index;
                    cx.notify();
                });
            });

        let status = match &self.status {
            Status::Idle => None,
            Status::Working(message) => Some((Tone::Neutral, message.render(cx))),
            Status::Succeeded(message) => Some((Tone::Success, message.render(cx))),
            Status::Failed(message) => Some((Tone::Danger, message.render(cx))),
        };
        div().flex().flex_col().child(tabs).child(
            div()
                .flex()
                .flex_col()
                .gap(size::GAP)
                .p(size::PANEL_PADDING)
                .child(page)
                .child(
                    div().min_h(size::LINE).children(
                        status.map(|(tone, message)| {
                            div().text_color(palette.ink(tone)).child(message)
                        }),
                    ),
                ),
        )
    }
}
