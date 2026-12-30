use std::sync::Arc;

use gpui::{
    App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    WeakEntity, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    ConnectionId, ConnectionProfile, Error, ServerSession, ServerSessions, Session, SessionAction,
};
use raica_ui::{
    Button, DataTable, DataTableEvent, IconName, Menu, MenuItem, Spinner, Toast, Toolbar,
    WindowExt as _,
    theme::{Surface, Theme, Tone, size},
};

use crate::{
    connections::{ConnectionHub, HubEvent, open_password_prompt, open_tunnel_failure},
    dialogs::{self, Confirmation},
    i18n::{self, tr},
    services::Services,
};

use super::listing::{Listing, arrange};

enum Shown {
    Nothing,
    Failed(Error),
    Listed {
        others_hidden: bool,
        blockers_unknown: Option<String>,
    },
}

pub struct SessionsTab {
    pub connection: ConnectionId,
    pub database: String,
    hub: Entity<ConnectionHub>,
    own: Entity<ConnectionHub>,
    reached: Option<ConnectionProfile>,
    session: Option<Arc<dyn Session>>,
    shown: Shown,
    grid: Entity<DataTable<Listing>>,
    task: Option<Task<()>>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl SessionsTab {
    pub fn new(
        hub: Entity<ConnectionHub>,
        services: Services,
        connection: ConnectionId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own = cx.new(|_| ConnectionHub::new(services));
        let grid = cx.new(|cx| DataTable::new(Listing::default(), cx));
        let tab = cx.entity().downgrade();
        grid.update(cx, |grid, _| {
            grid.set_cell_menu(move |cell, menu, _, cx| row_menu(&tab, cell.row, menu, cx))
        });
        let subscriptions = vec![
            cx.subscribe_in(&own, window, |_, own, event, window, cx| match event {
                HubEvent::PasswordNeeded(connection) => {
                    open_password_prompt(own.clone(), *connection, window, cx)
                }
                HubEvent::Failed(key) => open_tunnel_failure(own, key, window, cx),
                HubEvent::Connected(_) | HubEvent::RowsRestored(_) | HubEvent::Created(_) => {}
            }),
            cx.observe(&hub, |tab: &mut Self, hub, cx| {
                if tab.reached.is_some()
                    && hub.read(cx).profile(tab.connection) != tab.reached.as_ref()
                {
                    tab.forget(cx);
                }
                cx.notify();
            }),
            cx.subscribe(&grid, |_, _, event: &DataTableEvent, cx| {
                if matches!(event, DataTableEvent::SelectionChanged) {
                    cx.notify();
                }
            }),
            i18n::follow(window, cx, |tab: &mut Self, _, cx| tab.translate(cx)),
        ];
        let mut tab = SessionsTab {
            connection,
            database,
            hub,
            own,
            reached: None,
            session: None,
            shown: Shown::Nothing,
            grid,
            task: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        tab.reload(window, cx);
        tab
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
    }

    pub fn is_busy(&self) -> bool {
        self.task.is_some()
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.session.clone() {
            cx.background_executor()
                .spawn(async move { session.cancel().await.ok() })
                .detach();
        }
        self.task = None;
        cx.notify();
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        let connection = self.connection;
        self.own
            .update(cx, |own, cx| own.disconnect(connection, cx));
        self.reached = None;
        self.session = None;
        self.task = None;
        self.shown = Shown::Nothing;
        self.grid
            .update(cx, |grid, cx| grid.set_source(Listing::default(), cx));
    }

    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.hub.read(cx).profile(self.connection).cloned() else {
            return;
        };
        if self.reached.as_ref() != Some(&profile) {
            self.forget(cx);
            self.reached = Some(profile);
        }
        let profiles = self.own.update(cx, |own, cx| own.reload(cx));
        let (connection, database) = (self.connection, self.database.clone());
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            profiles.await;
            let Ok(session) = this.update(cx, |tab, cx| {
                tab.own.update(cx, |own, cx| {
                    let key = own.key(connection, &database);
                    own.session(&key, cx)
                })
            }) else {
                return;
            };
            let outcome = async {
                let session = session.await?;
                let listing = session.clone();
                let listed = cx
                    .background_executor()
                    .spawn(async move { listing.server_sessions().await })
                    .await?;
                Ok::<_, Error>((session, listed))
            }
            .await;
            this.update(cx, |tab, cx| tab.settle(outcome, cx)).ok();
        }));
        cx.notify();
    }

    fn settle(
        &mut self,
        outcome: Result<(Arc<dyn Session>, ServerSessions), Error>,
        cx: &mut Context<Self>,
    ) {
        self.task = None;
        match outcome {
            Ok((session, listed)) => {
                self.session = Some(session);
                let selected = self.selected(cx).map(|seen| seen.id);
                let rows = arrange(listed.sessions);
                let again = rows.iter().position(|row| Some(row.session.id) == selected);
                let listing = Listing::new(rows, tr(cx));
                self.grid.update(cx, |grid, cx| {
                    grid.set_source(listing, cx);
                    if let Some(row) = again {
                        grid.select_row(row, cx);
                    }
                });
                self.shown = Shown::Listed {
                    others_hidden: listed.others_hidden,
                    blockers_unknown: listed.blockers_unknown,
                };
            }
            Err(error) => {
                self.shown = Shown::Failed(error);
                self.grid
                    .update(cx, |grid, cx| grid.set_source(Listing::default(), cx));
            }
        }
        cx.notify();
    }

    fn translate(&mut self, cx: &mut Context<Self>) {
        let strings = tr(cx);
        self.grid.update(cx, |grid, cx| {
            let rows = grid
                .source()
                .rows
                .iter()
                .map(|row| row.session.clone())
                .collect::<Vec<_>>();
            if !rows.is_empty() {
                grid.set_source(Listing::new(arrange(rows), strings), cx);
            }
        });
        cx.notify();
    }

    fn selected(&self, cx: &App) -> Option<ServerSession> {
        let grid = self.grid.read(cx);
        let row = grid.selected_rows()?.next()?;
        Some(grid.source().rows.get(row)?.session.clone())
    }

    fn read_only(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        hub.profile(self.connection)
            .is_some_and(|profile| profile.read_only)
            || hub.open_sessions().any(|(key, session)| {
                key.connection == self.connection && session.state().read_only
            })
    }

    fn allows(&self, action: SessionAction, seen: &ServerSession, cx: &App) -> bool {
        !seen.own && !self.read_only(cx) && (action == SessionAction::Terminate || seen.busy)
    }

    fn ask(
        &mut self,
        action: SessionAction,
        seen: ServerSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allows(action, &seen, cx) {
            return;
        }
        let Some(profile) = self.hub.read(cx).profile(self.connection) else {
            return;
        };
        let strings = tr(cx);
        let database = Some(seen.database.as_str())
            .filter(|database| !database.is_empty())
            .unwrap_or("-");
        let (title, message) = match action {
            SessionAction::Cancel => (
                strings.cancel_statement(),
                strings.cancel_statement_message(seen.id, &seen.user, database, &profile.name),
            ),
            SessionAction::Terminate => (
                strings.terminate_session(),
                strings.terminate_session_message(seen.id, &seen.user, database, &profile.name),
            ),
        };
        let confirmation = Confirmation {
            target: Some(profile.into()),
            title: title.into(),
            message: message.into(),
            statements: seen.statement.clone().into_iter().collect(),
            ok_text: title.into(),
            danger: true,
        };
        let tab = cx.entity();
        dialogs::confirm(confirmation, window, cx, move |window, cx| {
            tab.update(cx, |tab, cx| tab.end(action, seen.clone(), window, cx))
        });
    }

    fn end(
        &mut self,
        action: SessionAction,
        seen: ServerSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only(cx) {
            return window.toast(Toast::error(tr(cx).error(&Error::ReadOnly)), cx);
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let id = seen.id;
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { session.end_session(&seen, action).await })
                .await;
            this.update_in(cx, |tab, window, cx| {
                let strings = tr(cx);
                let toast = match (outcome, action) {
                    (Ok(()), SessionAction::Cancel) => Toast::success(strings.cancel_sent(id)),
                    (Ok(()), SessionAction::Terminate) => {
                        Toast::success(strings.terminate_sent(id))
                    }
                    (Err(error), _) => Toast::error(strings.error(&error)),
                };
                window.toast(toast, cx);
                tab.reload(window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn button(
        &self,
        id: &'static str,
        action: SessionAction,
        selected: Option<&ServerSession>,
        cx: &mut Context<Self>,
    ) -> Button {
        let strings = tr(cx);
        let allowed = selected.is_some_and(|seen| self.allows(action, seen, cx));
        let (icon, label) = match action {
            SessionAction::Cancel => (IconName::Close, strings.cancel_statement()),
            SessionAction::Terminate => (IconName::Unplug, strings.terminate_session()),
        };
        let tab = cx.entity();
        Button::new(id)
            .dense()
            .icon(icon)
            .label(label)
            .disabled(!allowed)
            .on_click(move |_, window, cx| {
                tab.update(cx, |tab, cx| {
                    if let Some(seen) = tab.selected(cx) {
                        tab.ask(action, seen, window, cx)
                    }
                })
            })
    }

    fn notices(&self, cx: &App) -> Vec<(Tone, String)> {
        let strings = tr(cx);
        let mut notices = Vec::new();
        if self.read_only(cx) {
            notices.push((Tone::Warning, strings.sessions_read_only().to_string()));
        }
        let Shown::Listed {
            others_hidden,
            blockers_unknown,
        } = &self.shown
        else {
            return notices;
        };
        let blocked = self
            .grid
            .read(cx)
            .source()
            .rows
            .iter()
            .filter(|row| !row.session.blocked_by.is_empty())
            .count();
        if blocked > 0 {
            notices.push((Tone::Danger, strings.sessions_blocked(blocked as u64)));
        }
        if *others_hidden {
            let engine = self.hub.read(cx).engine(self.connection);
            notices.push((
                Tone::Warning,
                strings.sessions_others_hidden(engine.dialect()).to_string(),
            ));
        }
        if let Some(reason) = blockers_unknown {
            notices.push((Tone::Warning, strings.sessions_blockers_unknown(reason)));
        }
        notices
    }
}

fn row_menu(tab: &WeakEntity<SessionsTab>, row: usize, menu: Menu, cx: &mut App) -> Menu {
    let Some(owner) = tab.upgrade() else {
        return menu;
    };
    let owner = owner.read(cx);
    let Some(seen) = owner
        .grid
        .read(cx)
        .source()
        .rows
        .get(row)
        .map(|row| row.session.clone())
    else {
        return menu;
    };
    let strings = tr(cx);
    [
        (SessionAction::Cancel, strings.cancel_statement()),
        (SessionAction::Terminate, strings.terminate_session()),
    ]
    .into_iter()
    .filter(|(action, _)| owner.allows(*action, &seen, cx))
    .fold(menu, |menu, (action, label)| {
        let tab = tab.clone();
        let seen = seen.clone();
        menu.item(MenuItem::new(label).danger().on_select(move |window, cx| {
            tab.update(cx, |tab, cx| tab.ask(action, seen.clone(), window, cx))
                .ok();
        }))
    })
}

impl Render for SessionsTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.selected(cx);
        let cancel = self.button(
            "session-cancel",
            SessionAction::Cancel,
            selected.as_ref(),
            cx,
        );
        let terminate = self.button(
            "session-terminate",
            SessionAction::Terminate,
            selected.as_ref(),
            cx,
        );
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let busy = self.is_busy();
        let tab = cx.entity();
        let listed = matches!(self.shown, Shown::Listed { .. });
        let count = self.grid.read(cx).source().rows.len() as u64;
        let mut bar = Toolbar::new(Surface::SubBar)
            .child(
                Button::new("session-refresh")
                    .dense()
                    .icon(IconName::Refresh)
                    .label(strings.refresh())
                    .tooltip("F5")
                    .disabled(busy)
                    .on_click(move |_, window, cx| {
                        tab.update(cx, |tab, cx| tab.reload(window, cx))
                    }),
            )
            .child(cancel)
            .child(terminate);
        if busy {
            bar = bar.end(Spinner::new());
        }
        if listed {
            bar = bar.end(
                div()
                    .text_color(theme.palette.hint)
                    .child(strings.session_count(count)),
            );
        }
        let notices: Vec<_> = self
            .notices(cx)
            .into_iter()
            .map(|(tone, text)| {
                div()
                    .flex_none()
                    .px(size::PADDING)
                    .py(size::TIGHT_GAP)
                    .text_color(theme.ink(tone))
                    .child(text)
            })
            .collect();
        let message = match &self.shown {
            Shown::Listed { .. } => None,
            Shown::Failed(error) => Some((theme.ink(Tone::Danger), strings.error(error))),
            Shown::Nothing if busy => Some((theme.palette.hint, strings.loading().to_string())),
            Shown::Nothing => Some((theme.palette.hint, strings.sessions_stopped().to_string())),
        };
        let statement = selected
            .filter(|seen| !seen.own)
            .and_then(|seen| seen.statement);
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(bar)
            .children(notices)
            .child(match message {
                Some((color, text)) => div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p(size::PANEL_PADDING)
                    .text_color(color)
                    .child(text),
                None => div().flex_1().min_h_0().child(self.grid.clone()),
            })
            .when_some(statement, |this, statement| {
                this.child(
                    div()
                        .id("session-statement")
                        .flex_none()
                        .h(size::value_height(cx))
                        .overflow_y_scroll()
                        .p(size::PADDING)
                        .border_t_1()
                        .border_color(theme.palette.strong_border)
                        .bg(theme.palette.content_color)
                        .font_family(theme.code_font.clone())
                        .child(statement),
                )
            })
    }
}
