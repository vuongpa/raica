use gpui::{
    App, ClickEvent, Context, Entity, ParentElement as _, Pixels, Styled as _, Window, div,
};
use raica_domain::{CommitMode, ConnectionId, Feature, Language, ThemeChoice, TransactionState};
use raica_ui::{
    Badge, Button, Fit, IconName, MenuItem, Select, Separator, TitleBar,
    theme::{Appearance, Surface, Theme, size},
};

use crate::{
    connections::{
        LinkState, SessionKey, TransactionOp, open_connection_dialog, open_import_dialog,
    },
    i18n::{self, tr},
    pro,
    workbench::{Workbench, environment_tone, help::help_button, work_tab::WorkTab},
};

type Handler = fn(&mut Workbench, &mut Window, &mut Context<Workbench>);

fn tool(
    shell: &Entity<Workbench>,
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    enabled: bool,
    run: Handler,
) -> Button {
    let shell = shell.clone();
    Button::new(id)
        .surface(Surface::Toolbar)
        .icon(icon)
        .tooltip(tooltip)
        .disabled(!enabled)
        .on_click(move |_: &ClickEvent, window, cx| {
            shell.update(cx, |shell, cx| run(shell, window, cx))
        })
}

impl Workbench {
    fn schema_picker(&self, key: Option<&SessionKey>, cx: &mut Context<Self>) -> Option<Select> {
        let key = key?;
        let hub = self.hub.read(cx);
        let engine = hub.engine(key.connection);
        if !engine.capabilities().has_databases() {
            return None;
        }
        let editing = matches!(self.tabs.get(self.active), Some(WorkTab::Sql(_)));
        let catalog = hub.catalog(key);
        let database = self
            .tabs
            .get(self.active)
            .map(|tab| tab.place(engine, cx))
            .unwrap_or_default();
        let mut labels: Vec<String> = Vec::new();
        let mut choices: Vec<(String, Option<String>)> = Vec::new();
        let selected;
        if engine.capabilities().session_per_database() {
            let current = hub.current_schema(key).unwrap_or_else(|| "public".into());
            let schemas = catalog.map(|c| c.schemas.clone()).unwrap_or_default();
            for schema in &schemas {
                labels.push(format!("{} · {schema}", key.database));
                choices.push((key.database.clone(), Some(schema.clone())));
            }
            selected = schemas.iter().position(|schema| *schema == current);
            let main = hub.key(key.connection, "");
            let databases = hub
                .catalog(&main)
                .map(|c| c.databases.clone())
                .unwrap_or_default();
            for other in databases.iter().filter(|other| **other != key.database) {
                labels.push(other.clone());
                choices.push((other.clone(), None));
            }
        } else {
            let current = if database.is_empty() {
                hub.profile(key.connection)
                    .map(|profile| profile.database.clone())
                    .unwrap_or_default()
            } else {
                database
            };
            let schemas = catalog.map(|c| c.schemas.clone()).unwrap_or_default();
            selected = schemas.iter().position(|schema| *schema == current);
            for schema in schemas {
                labels.push(schema.clone());
                choices.push((schema, None));
            }
        }
        let shell = cx.entity();
        Some(
            Select::new("schema-select")
                .surface(Surface::Toolbar)
                .width(size::select_wide(cx))
                .options(labels)
                .selected(selected)
                .placeholder(tr(cx).schema_placeholder())
                .disabled(!editing || choices.is_empty())
                .on_select(move |index, window, cx| {
                    let Some((database, schema)) = choices.get(index).cloned() else {
                        return;
                    };
                    shell.update(cx, |shell, cx| {
                        shell.choose_schema(database, schema, window, cx)
                    })
                }),
        )
    }

    fn connection_picker(&self, current: Option<ConnectionId>, cx: &mut Context<Self>) -> Select {
        let hub = self.hub.read(cx);
        let ids: Vec<ConnectionId> = hub.profiles().iter().map(|profile| profile.id).collect();
        let names: Vec<String> = hub
            .profiles()
            .iter()
            .map(|profile| match environment_tone(profile.environment) {
                Some(_) => format!(
                    "{} · {}",
                    profile.name,
                    profile.environment.label().to_uppercase()
                ),
                None => profile.name.clone(),
            })
            .collect();
        let selected = current.and_then(|current| ids.iter().position(|id| *id == current));
        let busy = self.tabs.get(self.active).is_some_and(|tab| {
            tab.is_busy(cx)
                || matches!(
                    tab,
                    WorkTab::Table(_) | WorkTab::Pro(_) | WorkTab::Sessions(_)
                )
        });
        let shell = cx.entity();
        Select::new("connection-select")
            .surface(Surface::Toolbar)
            .width(size::select_connection(cx))
            .options(names)
            .selected(selected)
            .placeholder(tr(cx).no_connection_selected())
            .disabled(busy || ids.is_empty())
            .on_select(move |index, window, cx| {
                let Some(id) = ids.get(index).copied() else {
                    return;
                };
                shell.update(cx, |shell, cx| shell.choose_connection(id, window, cx))
            })
    }

    pub(super) fn title_bar(
        &self,
        key: Option<SessionKey>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Fit {
        let width = window.viewport_size().width;
        let (labelled, give) = self.bar(key.as_ref(), true, width, cx);
        let (icons, _) = self.bar(key.as_ref(), false, width, cx);
        Fit::new(labelled, icons, size::title_bar(cx), give)
    }

    fn bar(
        &self,
        key: Option<&SessionKey>,
        labelled: bool,
        width: Pixels,
        cx: &mut Context<Self>,
    ) -> (TitleBar, Pixels) {
        let cramped = width < size::cramped_window(cx);
        let tight = width < size::tight_window(cx);
        let floor = |readable: Pixels, smallest: Pixels| if labelled { readable } else { smallest };
        let marked = |select: Select| {
            if tight {
                select
            } else {
                select.icon(IconName::Database)
            }
        };
        let separator = || (!tight).then(|| Separator::new().surface(Surface::Toolbar));
        let strings = tr(cx);
        let shell = cx.entity();
        let hub = self.hub.read(cx);
        let connection = key.map(|key| key.connection);
        let profile = connection.and_then(|id| hub.profile(id));
        let environment = profile.map(|profile| profile.environment);
        let fixed_read_only = profile.is_some_and(|profile| profile.read_only);
        let link = key.map(|key| hub.state(key));
        let session = key.and_then(|key| hub.session_state(key));
        let connected = link == Some(LinkState::Open);
        let pending = session.is_some_and(|s| s.transaction != TransactionState::Idle);
        let importing = session.is_some_and(|s| s.importing > 0);
        let guarded = environment.is_some_and(|env| env.policy().commit_mode == CommitMode::Safe);
        let manual = session.is_some_and(|s| s.commit_mode == CommitMode::Manual);
        let (automatic, automatic_label) = if guarded {
            (CommitMode::Safe, strings.safe_run())
        } else {
            (CommitMode::Auto, strings.auto_commit())
        };
        let read_only = session.map_or(fixed_read_only, |s| s.read_only);
        let has_connection = connection.is_some();
        let writes =
            connection.is_none_or(|id| hub.engine(id).capabilities().allows(Feature::Writes));
        let tone = environment.and_then(environment_tone);

        let connect = if connected || link == Some(LinkState::Connecting) {
            tool(
                &shell,
                "disconnect",
                IconName::Unplug,
                strings.disconnect(),
                has_connection,
                |shell, window, cx| shell.disconnect_current(window, cx),
            )
        } else {
            tool(
                &shell,
                "connect",
                IconName::Plug,
                strings.connect(),
                has_connection,
                |shell, _, cx| shell.connect_current(cx),
            )
        };
        let mode_shell = shell.clone();
        let mode = Select::new("commit-mode")
            .surface(Surface::Toolbar)
            .width(size::select_wide(cx))
            .shrink_to(floor(size::select_narrow(cx), size::select_mode_min(cx)))
            .options([automatic_label, strings.manual_commit()])
            .selected(Some(usize::from(manual)))
            .disabled(!connected || !writes)
            .on_select(move |index, window, cx| {
                mode_shell.update(cx, |shell, cx| {
                    let mode = if index == 0 {
                        automatic
                    } else {
                        CommitMode::Manual
                    };
                    shell.transaction(TransactionOp::Mode(mode), window, cx)
                })
            });
        let lock = tool(
            &shell,
            "read-only",
            if read_only {
                IconName::Lock
            } else {
                IconName::Unlock
            },
            if read_only {
                strings.read_only_on()
            } else {
                strings.read_only_off()
            },
            connected && !fixed_read_only && writes,
            |shell, window, cx| shell.toggle_read_only(window, cx),
        )
        .selected(read_only);

        let mut bar = TitleBar::new()
            .tone(tone)
            .child(tool(
                &shell,
                "new-connection",
                IconName::Plus,
                strings.new_connection_hint(),
                true,
                |shell, window, cx| open_connection_dialog(shell.hub.clone(), None, window, cx),
            ))
            .child(tool(
                &shell,
                "import-connections",
                IconName::Download,
                strings.import_connections(),
                true,
                |shell, window, cx| open_import_dialog(shell.hub.clone(), window, cx),
            ))
            .child(connect)
            .children(separator())
            .child(
                marked(self.connection_picker(connection, cx)).shrink_to(floor(
                    size::select_connection_narrow(cx),
                    size::select_min(cx),
                )),
            );
        let mut give = size::select_connection(cx) - size::select_connection_narrow(cx)
            + size::select_wide(cx)
            - size::select_narrow(cx);
        if let Some(picker) = self.schema_picker(key, cx) {
            give += size::select_wide(cx) - size::select_schema_narrow(cx);
            bar = bar.child(
                marked(picker)
                    .shrink_to(floor(size::select_schema_narrow(cx), size::select_min(cx))),
            );
        }
        let language = self.language;
        let language_shell = shell.clone();
        let theme = self.theme;
        let theme_shell = shell.clone();
        let named = |button: Button, label: &'static str| {
            if labelled {
                button.label(label)
            } else {
                button
            }
        };
        let bar = bar
            .child(named(
                tool(
                    &shell,
                    "sql-editor",
                    IconName::Terminal,
                    strings.new_sql_hint(),
                    has_connection,
                    |shell, window, cx| shell.recent_script(None, window, cx),
                ),
                "SQL",
            ))
            .child(named(
                pro::menu_button(shell.clone()).tooltip(pro::tr(cx).tools()),
                pro::tr(cx).tools_label(),
            ))
            .children(separator())
            .child(mode)
            .child(named(
                tool(
                    &shell,
                    "commit",
                    IconName::Commit,
                    strings.commit_hint(),
                    connected && pending && !importing,
                    |shell, window, cx| shell.transaction(TransactionOp::Commit, window, cx),
                ),
                "Commit",
            ))
            .child(named(
                tool(
                    &shell,
                    "rollback",
                    IconName::Rollback,
                    strings.rollback_hint(),
                    connected && pending,
                    |shell, window, cx| shell.transaction(TransactionOp::Rollback, window, cx),
                ),
                "Rollback",
            ))
            .child(lock)
            .end(
                div()
                    .flex()
                    .items_center()
                    .gap(size::BAR_GAP)
                    .children(environment.map(|environment| {
                        let badge = Badge::new(environment.label().to_uppercase());
                        match environment_tone(environment) {
                            Some(tone) => badge.tone(tone).solid(),
                            None => badge.outline(),
                        }
                    }))
                    .children((!tight).then(|| {
                        tool(
                            &shell,
                            "history",
                            IconName::History,
                            strings.statement_history(),
                            true,
                            |shell, window, cx| shell.open_history(window, cx),
                        )
                    }))
                    .children((!cramped).then(|| {
                        Button::new("language")
                            .surface(Surface::Toolbar)
                            .icon(IconName::Language)
                            .tooltip(strings.language())
                            .menu(move |menu, _, _: &mut App| {
                                [Language::English, Language::Vietnamese].into_iter().fold(
                                    menu,
                                    |menu, choice| {
                                        let shell = language_shell.clone();
                                        menu.item(
                                            MenuItem::new(i18n::strings(choice).language_name())
                                                .checked(choice == language)
                                                .on_select(move |_, cx| {
                                                    shell.update(cx, |shell, cx| {
                                                        shell.set_language(choice, cx)
                                                    })
                                                }),
                                        )
                                    },
                                )
                            })
                    }))
                    .children((!cramped).then(|| {
                        Button::new("theme")
                            .surface(Surface::Toolbar)
                            .icon(match Theme::of(cx).appearance {
                                Appearance::Light => IconName::Sun,
                                Appearance::Dark => IconName::Moon,
                            })
                            .tooltip(strings.theme())
                            .menu(move |menu, _, cx: &mut App| {
                                let strings = tr(cx);
                                [
                                    (ThemeChoice::System, strings.theme_system()),
                                    (ThemeChoice::Light, strings.theme_light()),
                                    (ThemeChoice::Dark, strings.theme_dark()),
                                ]
                                .into_iter()
                                .fold(
                                    menu,
                                    |menu, (choice, label)| {
                                        let shell = theme_shell.clone();
                                        menu.item(
                                            MenuItem::new(label)
                                                .checked(choice == theme)
                                                .on_select(move |window, cx| {
                                                    shell.update(cx, |shell, cx| {
                                                        shell.set_theme(choice, window, cx)
                                                    })
                                                }),
                                        )
                                    },
                                )
                            })
                    }))
                    .child(tool(
                        &shell,
                        "settings",
                        IconName::Settings,
                        strings.settings_hint(),
                        true,
                        |shell, window, cx| shell.open_settings(window, cx),
                    ))
                    .child(help_button(strings.help())),
            );
        (bar, give)
    }
}
