use gpui::{App, AppContext as _, Entity, ParentElement as _, Styled as _, Window, div};
use raica_ui::{Button, Dialog, InputState, PasswordField, WindowExt as _, theme::size};

use crate::{
    connections::{ConnectionHub, PasswordNeed},
    dialogs,
    i18n::tr,
};

pub fn open_password_prompt(
    hub: Entity<ConnectionHub>,
    connection: raica_domain::ConnectionId,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(profile) = hub.read(cx).profile(connection) else {
        return;
    };
    let target = profile.into();
    let Some(need) = hub.read(cx).password_need(connection).cloned() else {
        return;
    };
    let input = cx.new(|cx| InputState::new(window, cx).masked(true));
    let typed = input.clone();
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let reason = match &need {
            PasswordNeed::EveryTime => strings.password_asked_every_time().to_string(),
            PasswordNeed::Unreachable(error) => strings.error(error),
        };
        let answer = {
            let hub = hub.clone();
            move |password: Option<String>, cx: &mut App| {
                hub.update(cx, |hub, cx| hub.answer_password(connection, password, cx));
            }
        };
        let entered = answer.clone();
        let confirmed = typed.clone();
        let dismissed = answer.clone();
        let cancelled = answer.clone();
        let accepted = typed.clone();
        dialog
            .title(strings.password())
            .width(size::dialog_width(cx))
            .on_confirm(move |_, cx| {
                entered(Some(confirmed.read(cx).value().to_string()), cx);
                true
            })
            .on_cancel(move |_, cx| dismissed(None, cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(size::GAP)
                    .child(dialogs::target_line(&target))
                    .child(div().child(reason))
                    .child(PasswordField::new(&typed)),
            )
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("password-cancel")
                            .label(strings.cancel())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                cancelled(None, cx);
                            }),
                    )
                    .child(
                        Button::new("password-connect")
                            .primary()
                            .label(strings.connect())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                answer(Some(accepted.read(cx).value().to_string()), cx);
                            }),
                    ),
            )
    });
    input.update(cx, |input, cx| input.focus(window, cx));
}
