use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    Address, ConnectionProfile, ConnectionUrl, Dialect, Engine, Environment, Error, Feature,
    PasswordHome, PasswordUpdate, ReadOnly, Result, SslMode, looks_like_url, url_example,
};
use raica_ui::{
    Badge, Button, Checkbox, Dialog, Form, InputEvent, InputState, PasswordField, Segmented,
    Select, TextField, UnderlineTabs, WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::{
        ConnectionHub, HubEvent, LinkState, claims_local_remotely, copy_command_button,
        draft::{DEFAULT_HOST, ProfileDraft, password_update},
        opens_production_to_ai, reconnects, run_once_command, unverified_risk,
    },
    dialogs::{self, Confirmation},
    i18n::{Message, Strings, tr},
    workbench::environment_tone,
};

enum Status {
    Idle,
    Working(Message),
    Succeeded(Message),
    Failed(Message),
    Rejected(Error),
}

const MAIN_PAGE: usize = 0;
const DRIVER_PAGE: usize = 1;
const SSH_PAGE: usize = 2;
const SSH_DEFAULT_PORT: &str = "22";

fn read_only_label(read_only: ReadOnly, strings: &dyn Strings) -> &'static str {
    match read_only {
        ReadOnly::ByServer { .. } => strings.read_only_option(),
        ReadOnly::ByTextCheck => strings.read_only_option_by_text(),
    }
}

fn default_user(engine: Engine) -> &'static str {
    match engine.capabilities().address {
        Address::Server { user, .. } => user,
        Address::File => "",
    }
}

struct ConnectionForm {
    hub: Entity<ConnectionHub>,
    tab: usize,
    draft: ProfileDraft,
    url: Entity<InputState>,
    typed_url: String,
    typed_host: String,
    secret_from_url: bool,
    password_replaced: bool,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    database: Entity<InputState>,
    auth_source: Entity<InputState>,
    replica_set: Entity<InputState>,
    root_cert: Entity<InputState>,
    ssh_host: Entity<InputState>,
    ssh_port: Entity<InputState>,
    ssh_user: Entity<InputState>,
    ssh_key: Entity<InputState>,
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
    let name = show(hub, existing, window, cx).read(cx).name.clone();
    name.update(cx, |name, cx| name.focus(window, cx));
}

pub fn open_url_dialog(hub: Entity<ConnectionHub>, window: &mut Window, cx: &mut App) {
    let url = show(hub, None, window, cx).read(cx).url.clone();
    url.update(cx, |url, cx| url.focus(window, cx));
}

fn show(
    hub: Entity<ConnectionHub>,
    existing: Option<ConnectionProfile>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<ConnectionForm> {
    let editing = existing.is_some();
    let form = cx.new(|cx| ConnectionForm::new(hub, existing, window, cx));
    let shown = form.clone();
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
            .width(size::dialog_width(cx))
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
                                move |_, window, cx| {
                                    form.update(cx, |form, cx| form.test(window, cx))
                                }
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
    shown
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

fn pasted_url<'a>(before: &str, after: &'a str) -> Option<&'a str> {
    if after.chars().count().abs_diff(before.chars().count()) <= 1 {
        return None;
    }
    let inserted = after
        .strip_prefix(before)
        .filter(|rest| looks_like_url(rest))
        .unwrap_or(after);
    looks_like_url(inserted).then_some(inserted)
}

fn set_text(input: &Entity<InputState>, text: String, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| input.set_value(text, window, cx));
}

impl ConnectionForm {
    fn new(
        hub: Entity<ConnectionHub>,
        existing: Option<ConnectionProfile>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = existing
            .as_ref()
            .map(ProfileDraft::from)
            .unwrap_or_default();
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
        cx.subscribe_in(&host, window, Self::host_edited).detach();
        let url = field(window, cx, "", url_example(draft.engine));
        cx.subscribe_in(&url, window, Self::url_edited).detach();
        cx.observe(&password, |form, password, cx| {
            if password.read(cx).value().is_empty() {
                form.secret_from_url = false;
            }
        })
        .detach();
        Self {
            url,
            typed_url: String::new(),
            typed_host: draft.host.clone(),
            secret_from_url: false,
            password_replaced: false,
            awaiting_password: existing.is_some() && !asks,
            name: field(window, cx, &draft.name, strings.name_placeholder()),
            host,
            root_cert: field(window, cx, &draft.ssl_root_cert, ""),
            ssh_host: field(window, cx, &draft.ssh_host, ""),
            ssh_port: field(window, cx, &draft.ssh_port, SSH_DEFAULT_PORT),
            ssh_user: field(window, cx, &draft.ssh_user, strings.ssh_default()),
            ssh_key: field(window, cx, &draft.ssh_key, strings.ssh_default()),
            port: field(window, cx, &draft.port, strings.default_port_placeholder()),
            user: field(window, cx, &draft.user, default_user(draft.engine)),
            database: field(window, cx, &draft.database, strings.database_placeholder()),
            auth_source: field(window, cx, &draft.auth_source, ""),
            replica_set: field(window, cx, &draft.replica_set, ""),
            password,
            hub,
            tab: MAIN_PAGE,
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
            _ if self.password_replaced => {}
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

    fn url_edited(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let value = input.read(cx).value().to_string();
        let before = std::mem::replace(&mut self.typed_url, value.clone());
        if pasted_url(&before, &value).is_some() {
            self.fill_from(&value, window, cx);
        }
    }

    fn host_edited(
        &mut self,
        input: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let value = input.read(cx).value().to_string();
        let before = std::mem::replace(&mut self.typed_host, value.clone());
        if let Some(url) = pasted_url(&before, &value) {
            let url = url.to_string();
            self.set_host(before, window, cx);
            self.fill_from(&url, window, cx);
        }
    }

    fn set_host(&mut self, host: String, window: &mut Window, cx: &mut Context<Self>) {
        self.typed_host = host.clone();
        set_text(&self.host, host, window, cx);
    }

    fn fill_pending_url(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let url = self.url.read(cx).value().trim().to_string();
        if !url.is_empty() {
            self.fill_from(&url, window, cx);
            return true;
        }
        let host = self.host.read(cx).value().to_string();
        if looks_like_url(&host) {
            self.set_host(String::new(), window, cx);
            self.fill_from(&host, window, cx);
            return true;
        }
        false
    }

    fn fill_from(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.typed_url.clear();
        set_text(&self.url, String::new(), window, cx);
        self.tab = MAIN_PAGE;
        let url = match ConnectionUrl::parse(text) {
            Ok(url) => url,
            Err(fault) => {
                self.status =
                    Status::Failed(Message::new(move |strings| strings.url_fault(&fault)));
                cx.notify();
                return;
            }
        };
        self.read_inputs(cx);
        let password = self.draft.fill(&url);
        self.set_engine(url.engine, window, cx);
        self.set_host(self.draft.host.clone(), window, cx);
        set_text(&self.port, self.draft.port.clone(), window, cx);
        set_text(&self.user, self.draft.user.clone(), window, cx);
        set_text(&self.database, self.draft.database.clone(), window, cx);
        set_text(
            &self.root_cert,
            self.draft.ssl_root_cert.clone(),
            window,
            cx,
        );
        if let Some(password) = password {
            self.secret_from_url = !password.is_empty();
            self.password_replaced = true;
            self.awaiting_password &= password.is_empty();
            set_text(&self.password, password, window, cx);
            self.password
                .update(cx, |input, cx| input.set_masked(true, window, cx));
        }
        let ignored = url.ignored.join(", ");
        self.status = Status::Succeeded(Message::new(move |strings| {
            let done = strings.url_applied();
            if ignored.is_empty() {
                done.into()
            } else {
                format!("{done} · {}", strings.url_not_applied(&ignored))
            }
        }));
        cx.notify();
    }

    fn read_inputs(&mut self, cx: &App) {
        let read = |input: &Entity<InputState>, cx: &App| input.read(cx).value().to_string();
        self.draft.name = read(&self.name, cx);
        self.draft.host = read(&self.host, cx);
        self.draft.port = read(&self.port, cx);
        self.draft.user = read(&self.user, cx);
        self.draft.database = read(&self.database, cx);
        self.draft.auth_source = read(&self.auth_source, cx);
        self.draft.replica_set = read(&self.replica_set, cx);
        self.draft.ssl_root_cert = read(&self.root_cert, cx);
        self.draft.ssh_host = read(&self.ssh_host, cx);
        self.draft.ssh_port = read(&self.ssh_port, cx);
        self.draft.ssh_user = read(&self.ssh_user, cx);
        self.draft.ssh_key = read(&self.ssh_key, cx);
    }

    fn collect(&mut self, cx: &mut Context<Self>) -> Option<(ConnectionProfile, String)> {
        self.read_inputs(cx);
        let password = self.password.read(cx).value().to_string();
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

    fn collect_unclassified(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(ConnectionProfile, String)> {
        let chosen = self.draft.environment;
        self.draft.environment = chosen.or(Some(Environment::Prod));
        let collected = self.collect(cx);
        self.draft.environment = chosen;
        collected
    }

    fn test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fill_pending_url(window, cx) {
            return;
        }
        let Some((profile, password)) = self.collect_unclassified(cx) else {
            return;
        };
        let password = Some(password).filter(|password| !password.is_empty());
        let check = self.hub.read(cx).test(profile, password, cx);
        let testing = Message::text(|strings| strings.testing_connection());
        self.check(testing, check, cx, |transport| {
            Message::new(move |strings| {
                let done = strings.connection_succeeded();
                match transport {
                    Some(transport) => format!("{done} · {}", strings.transport(transport)),
                    None => done.into(),
                }
            })
        });
    }

    fn test_tunnel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.fill_pending_url(window, cx) {
            return;
        }
        let Some((profile, _)) = self.collect_unclassified(cx) else {
            return;
        };
        let check = self.hub.read(cx).test_tunnel(profile, cx);
        let testing = Message::text(|strings| strings.testing_tunnel());
        self.check(testing, check, cx, |()| {
            Message::text(|strings| strings.tunnel_succeeded())
        });
    }

    fn check<T: 'static>(
        &mut self,
        working: Message,
        check: Task<Result<T>>,
        cx: &mut Context<Self>,
        succeeded: impl FnOnce(T) -> Message + 'static,
    ) {
        self.status = Status::Working(working);
        self.task = Some(cx.spawn(async move |this, cx| {
            let outcome = check.await;
            this.update(cx, |form, cx| {
                form.status = match outcome {
                    Ok(value) => Status::Succeeded(succeeded(value)),
                    Err(error) => Status::Rejected(error),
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
        if self.fill_pending_url(window, cx) {
            return;
        }
        let Some((profile, password)) = self.collect(cx) else {
            return;
        };
        let password = password_update(
            profile.ask_password,
            self.stored_password.as_ref(),
            &password,
        );
        let confirmed = self.hub.read(cx).profile(profile.id).is_some_and(|saved| {
            claims_local_remotely(saved) && saved.host == profile.host && saved.ssh == profile.ssh
        });
        if claims_local_remotely(&profile) && !confirmed {
            let strings = tr(cx);
            let form = cx.entity();
            let message = match &profile.ssh {
                Some(tunnel) => strings.tunnelled_local_message(&tunnel.host),
                None => strings.local_remote_message(&profile.host),
            };
            return dialogs::confirm(
                Confirmation {
                    target: Some((&profile).into()),
                    title: strings.local_remote_title().into(),
                    message: message.into(),
                    statements: Vec::new(),
                    ok_text: strings.keep_local().into(),
                    danger: true,
                },
                window,
                cx,
                move |window, cx| {
                    form.update(cx, |form, cx| {
                        form.allow_ai_tools(profile.clone(), password.clone(), window, cx)
                    })
                },
            );
        }
        self.allow_ai_tools(profile, password, window, cx)
    }

    fn allow_ai_tools(
        &mut self,
        profile: ConnectionProfile,
        password: PasswordUpdate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !opens_production_to_ai(self.hub.read(cx).profile(profile.id), &profile) {
            return self.apply(profile, password, window, cx);
        }
        let strings = tr(cx);
        let form = cx.entity();
        dialogs::confirm(
            Confirmation {
                target: Some((&profile).into()),
                title: strings.ai_access_prod_title().into(),
                message: strings.ai_access_prod_message().into(),
                statements: Vec::new(),
                ok_text: strings.ai_access_allow().into(),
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
        let created = self.hub.read(cx).profile(id).is_none();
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
                        if created {
                            hub.update(cx, |_, cx| cx.emit(HubEvent::Created(id)));
                        }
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
        let database = match engine.capabilities().address {
            Address::Server { .. } => strings.database_placeholder(),
            Address::File => strings.sqlite_path_placeholder(),
        };
        self.url.update(cx, |input, cx| {
            input.set_placeholder(url_example(engine), window, cx)
        });
        self.user.update(cx, |input, cx| {
            input.set_placeholder(default_user(engine), window, cx)
        });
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
        let networked = engine.capabilities().on_a_server();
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
            .unwrap_or_else(|| SslMode::default_for_engine(engine, &host));
        let ssl_index = SslMode::ALL
            .iter()
            .position(|s| *s == ssl_mode)
            .unwrap_or(0);

        let picked = form.clone();
        let engines = Select::new("engine")
            .fill()
            .options(Engine::ALL.map(Engine::label))
            .selected(Some(engine_index))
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
            .label_width(size::form_label(cx))
            .row(strings.paste_url(), TextField::new(&self.url))
            .row(strings.database_kind(), engines);
        if networked {
            fields = fields.row(
                "Host",
                div()
                    .flex()
                    .w_full()
                    .items_center()
                    .gap(size::GAP)
                    .child(div().flex_1().child(TextField::new(&self.host)))
                    .child("Port")
                    .child(
                        div()
                            .w(size::port_width(cx))
                            .child(TextField::new(&self.port)),
                    ),
            );
            if self.draft.tunnel {
                let through = self.ssh_host.read(cx).value().to_string();
                fields = fields.unlabeled(div().w_full().child(strings.through_ssh(&through)));
            }
            fields = fields
                .row("Database", TextField::new(&self.database))
                .row("Username", TextField::new(&self.user))
                .row(
                    strings.password(),
                    PasswordField::new(&self.password).revealable(!self.secret_from_url),
                );
            if engine.capabilities().dialect == Dialect::Mongo {
                fields = fields
                    .row("Auth source", TextField::new(&self.auth_source))
                    .row("Replica set", TextField::new(&self.replica_set));
            }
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
                fields = fields.note(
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
        if engine.capabilities().session_per_database() {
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
        let writes = engine.capabilities().allows(Feature::Writes);
        let assisted = engine.capabilities().allows(Feature::AiTools);
        let picked = form.clone();
        fields = fields.unlabeled(
            Checkbox::new("read-only")
                .label(read_only_label(engine.capabilities().read_only, strings))
                .checked(self.draft.read_only || !writes)
                .disabled(!writes)
                .on_change(move |checked, _, cx| {
                    picked.update(cx, |form, cx| {
                        form.draft.read_only = checked;
                        cx.notify();
                    });
                }),
        );
        match engine.capabilities().read_only {
            ReadOnly::ByServer { .. } => {}
            ReadOnly::ByTextCheck => {
                fields = fields.note(
                    div()
                        .w_full()
                        .text_color(palette.ink(Tone::Warning))
                        .child(strings.read_only_by_text()),
                );
            }
        }
        if assisted {
            let picked = form.clone();
            fields = fields.unlabeled(
                Checkbox::new("ai-access")
                    .label(strings.ai_access_option())
                    .checked(self.draft.ai_access)
                    .on_change(move |checked, _, cx| {
                        picked.update(cx, |form, cx| {
                            form.draft.ai_access = checked;
                            cx.notify();
                        });
                    }),
            );
        }
        if assisted && self.draft.ai_access {
            let unusable = networked && self.draft.ask_password;
            fields = fields.note(
                div()
                    .w_full()
                    .when(unusable, |this| this.text_color(palette.ink(Tone::Warning)))
                    .child(if unusable {
                        strings.ai_access_needs_saved_password()
                    } else {
                        strings.ai_access_note()
                    }),
            );
        }
        let tab = if networked { self.tab } else { MAIN_PAGE };
        let driver_page = (tab == DRIVER_PAGE).then(|| {
            let mut page = Form::new()
                .label_width(size::form_label(cx))
                .row("SSL", div().flex().child(ssl))
                .note(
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
                page = page.note(div().child(if ssl_mode == SslMode::VerifyCa {
                    strings.ca_file_required()
                } else {
                    strings.ca_file_optional()
                }));
            }
            page
        });
        let tunnel_page = (tab == SSH_PAGE).then(|| {
            let toggled = form.clone();
            let mut page = Form::new().label_width(size::form_label(cx)).unlabeled(
                Checkbox::new("use-tunnel")
                    .label(strings.use_tunnel())
                    .checked(self.draft.tunnel)
                    .on_change(move |checked, _, cx| {
                        toggled.update(cx, |form, cx| {
                            form.draft.tunnel = checked;
                            form.status = Status::Idle;
                            cx.notify();
                        });
                    }),
            );
            if !self.draft.tunnel {
                return page;
            }
            let picked = form.clone();
            let tested = form.clone();
            page = page
                .row(
                    "SSH host",
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap(size::GAP)
                        .child(div().flex_1().child(TextField::new(&self.ssh_host)))
                        .child("Port")
                        .child(
                            div()
                                .w(size::port_width(cx))
                                .child(TextField::new(&self.ssh_port)),
                        ),
                )
                .row(strings.ssh_user(), TextField::new(&self.ssh_user))
                .row(
                    strings.ssh_key(),
                    div()
                        .flex()
                        .w_full()
                        .gap(size::BAR_GAP)
                        .child(div().flex_1().child(TextField::new(&self.ssh_key)))
                        .child(
                            Button::new("browse-key")
                                .label(strings.choose_file())
                                .on_click(move |_, window, cx| {
                                    picked.update(cx, |form, cx| {
                                        let target = form.ssh_key.clone();
                                        form.browse(target, window, cx)
                                    })
                                }),
                        ),
                )
                .unlabeled(div().w_full().child(strings.ssh_note()));
            page.unlabeled(
                div().flex().child(
                    Button::new("test-tunnel")
                        .label(strings.test_tunnel())
                        .disabled(self.busy())
                        .on_click(move |_, window, cx| {
                            tested.update(cx, |form, cx| form.test_tunnel(window, cx))
                        }),
                ),
            )
        });
        let overlay = driver_page.or(tunnel_page);
        let page = div()
            .relative()
            .child(
                div()
                    .when(overlay.is_some(), |this| this.invisible())
                    .child(fields),
            )
            .children(overlay.map(|page| div().absolute().inset_0().child(page)));
        let picked = form.clone();
        let mut tabs = UnderlineTabs::new("connection-tabs").item(strings.main_tab());
        if networked {
            tabs = tabs.item(strings.driver_properties()).item("SSH");
        }
        let tabs = tabs.selected(tab).on_select(move |index, _, cx| {
            picked.update(cx, |form, cx| {
                form.tab = index;
                cx.notify();
            });
        });

        let status = match &self.status {
            Status::Idle => None,
            Status::Working(message) => Some((Tone::Neutral, message.render(cx), None)),
            Status::Succeeded(message) => Some((Tone::Success, message.render(cx), None)),
            Status::Failed(message) => Some((Tone::Danger, message.render(cx), None)),
            Status::Rejected(error) => Some((
                Tone::Danger,
                Message::error(error.clone()).render(cx),
                run_once_command(error),
            )),
        };
        div()
            .flex()
            .flex_col()
            .h(size::dialog_rows(cx, 17.))
            .child(tabs)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(size::GAP)
                    .p(size::PANEL_PADDING)
                    .child(
                        div()
                            .id(("connection-page", tab))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(page),
                    )
                    .child(div().min_h(size::line(cx)).children(status.map(
                        |(tone, message, command)| {
                            div()
                                .flex()
                                .flex_col()
                                .gap(size::BAR_GAP)
                                .child(div().text_color(palette.ink(tone)).child(message))
                                .children(command.map(|command| {
                                    div().flex().child(copy_command_button(command, cx))
                                }))
                        },
                    ))),
            )
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::*;
    use crate::i18n::strings;

    #[test]
    fn the_read_only_box_promises_no_more_than_the_engine_keeps() {
        let english = strings(Language::English);
        for engine in Engine::ALL {
            let read_only = engine.capabilities().read_only;
            let claims_the_server = read_only_label(read_only, english).contains("session level");
            assert_eq!(
                claims_the_server,
                read_only != ReadOnly::ByTextCheck,
                "{engine:?}"
            );
        }
    }
}
