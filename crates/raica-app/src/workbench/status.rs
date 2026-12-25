use std::time::Duration;

use gpui::{
    App, Entity, IntoElement, ParentElement as _, Styled as _, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    Environment, IDLE_ROLLBACK, IDLE_WARNING, Layout, Totals, TransactionState, Transport,
};
use raica_ui::{
    Button, StatusBar,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::{ConnectionHub, LinkState, SessionKey, TransactionOp, endpoint},
    i18n::tr,
    workbench::Workbench,
};

fn clock(elapsed: Duration) -> String {
    let seconds = elapsed.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn status_bar(
    hub: &Entity<ConnectionHub>,
    key: Option<SessionKey>,
    database: String,
    caret: Option<(usize, usize, usize, usize)>,
    totals: Option<&Totals>,
    shell: &Entity<Workbench>,
    cx: &App,
) -> impl IntoElement + use<> {
    let strings = tr(cx);
    let theme = Theme::of(cx);
    let state = hub.read(cx);
    let profile = key.as_ref().and_then(|key| state.profile(key.connection));
    let mut bar = StatusBar::new();
    let (Some(key), Some(profile)) = (key.clone(), profile) else {
        return bar.child(div().child(strings.no_connection_selected()));
    };
    let link = state.state(&key);
    let place = match profile.engine.capabilities().layout {
        Layout::DatabasesOfSchemas => endpoint(&profile.for_database(&key.database)),
        Layout::Databases => endpoint(&profile.for_database(&database)),
        Layout::Files => endpoint(profile),
    };
    let server = state.server(&key).unwrap_or(profile.engine);
    bar = bar.child(div().child(format!("{} · {place}", server.label())));
    if let Some(transport) = state.transport(&key) {
        let watched = matches!(
            profile.environment,
            Environment::Staging | Environment::Prod
        );
        let tone = match transport {
            Transport::Verified => Some(Tone::Success),
            Transport::Plain | Transport::Encrypted => watched.then_some(Tone::Warning),
        };
        bar = bar.child(
            div()
                .when_some(tone, |this, tone| this.text_color(theme.ink(tone)))
                .child(strings.transport(transport)),
        );
    }
    let session = state.session_state(&key);
    if session.map_or(profile.read_only, |session| session.read_only) {
        bar = bar.child(
            div()
                .text_color(theme.ink(Tone::Warning))
                .child(strings.read_only_tag()),
        );
    }
    let transaction = session.map(|session| session.transaction);
    let held = session
        .filter(|_| profile.environment.policy().idle_rollback.is_some())
        .and_then(|session| Some((session.rows, session.opened?, session.touched?)));
    let told = match transaction {
        Some(TransactionState::Open { .. }) if held.is_some() => {
            held.map(|(rows, opened, touched)| {
                let mut text = strings.pending_rows(rows, &clock(opened.elapsed()));
                let idle = touched.elapsed();
                if idle < IDLE_WARNING {
                    return (Tone::Warning, text, false);
                }
                let left = clock(IDLE_ROLLBACK.saturating_sub(idle));
                text = format!("{text} · {}", strings.rolls_back_when_idle(&left));
                (Tone::Danger, text, true)
            })
        }
        Some(TransactionState::Open { writes }) if writes > 0 => {
            Some((Tone::Warning, strings.uncommitted(writes as u64), false))
        }
        Some(TransactionState::Open { .. }) => {
            Some((Tone::Neutral, strings.transaction_open().to_string(), false))
        }
        Some(TransactionState::Failed { .. }) => {
            Some((Tone::Danger, strings.transaction_failed().to_string(), true))
        }
        Some(TransactionState::Lost { writes }) => {
            Some((Tone::Danger, strings.transaction_lost(writes as u64), true))
        }
        Some(TransactionState::Unknown { .. }) => Some((
            Tone::Danger,
            strings.transaction_unknown().to_string(),
            true,
        )),
        Some(TransactionState::Idle) | None => None,
    };
    if let Some((tone, text, offer)) = told {
        let shell = shell.clone();
        bar = bar.child(
            div()
                .flex()
                .items_center()
                .gap(size::GAP)
                .child(div().text_color(theme.ink(tone)).child(text))
                .when(offer, |this| {
                    this.child(
                        Button::new("status-rollback")
                            .compact()
                            .danger()
                            .label("Rollback")
                            .on_click(move |_, window, cx| {
                                shell.update(cx, |shell, cx| {
                                    shell.transaction(TransactionOp::Rollback, window, cx)
                                })
                            }),
                    )
                }),
        );
    }
    if let Some(totals) = totals {
        bar = bar.end(div().min_w_0().truncate().child(strings.totals(totals)));
    }
    if let Some((line, column, index, total)) = caret {
        bar = bar.end(div().child(strings.caret(
            line as u64,
            column as u64,
            index as u64,
            total as u64,
        )));
    }
    let (message, tone) = match &link {
        LinkState::Open => (strings.connected().to_string(), Some(Tone::Success)),
        LinkState::Connecting => (strings.connecting().to_string(), Some(Tone::Warning)),
        LinkState::Closed => (strings.not_connected().to_string(), None),
        LinkState::Failed(error) => (strings.error(error), Some(Tone::Danger)),
    };
    let connecting = link == LinkState::Connecting;
    let cancel = hub.clone();
    bar.end(
        div()
            .flex()
            .items_center()
            .gap(size::GAP)
            .max_w(size::dialog_width(cx))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when_some(tone, |this, tone| this.text_color(theme.ink(tone)))
                    .child(message),
            )
            .when(connecting, |this| {
                this.child(
                    Button::new("cancel-connect")
                        .compact()
                        .label(strings.cancel())
                        .on_click(move |_, _, cx| {
                            cancel.update(cx, |hub, cx| hub.cancel_connecting(&key, cx))
                        }),
                )
            }),
    )
}
