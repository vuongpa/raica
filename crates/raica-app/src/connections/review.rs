use std::rc::Rc;

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    Window, div,
};
use raica_domain::{ConnectionProfile, Environment, PasswordUpdate};
use raica_ui::{Button, Dialog, Select, Toast, WindowExt as _, theme::size};

use crate::{
    connections::{ConnectionHub, claims_local_remotely, endpoint},
    i18n::tr,
};

struct LocalReview {
    hub: Entity<ConnectionHub>,
    rows: Vec<(ConnectionProfile, Environment)>,
}

impl LocalReview {
    fn apply(&self, window: &mut Window, cx: &mut App) {
        for (profile, environment) in &self.rows {
            if *environment == profile.environment {
                continue;
            }
            let changed = reviewed(profile, *environment);
            let save = self.hub.update(cx, |hub, cx| {
                hub.save_profile(changed, PasswordUpdate::Keep, true, cx)
            });
            window
                .spawn(cx, async move |cx| {
                    if let Err(error) = save.await {
                        cx.update(|window, cx| {
                            window.toast(Toast::error(tr(cx).error(&error)), cx)
                        })
                        .ok();
                    }
                })
                .detach();
        }
    }
}

fn reviewed(profile: &ConnectionProfile, environment: Environment) -> ConnectionProfile {
    ConnectionProfile {
        environment,
        ai_access: profile.ai_access && environment != Environment::Prod,
        ..profile.clone()
    }
}

impl Render for LocalReview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let this = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .child(div().w_full().child(strings.review_message()))
            .children(
                self.rows
                    .iter()
                    .enumerate()
                    .map(|(row, (profile, environment))| {
                        let this = this.clone();
                        div()
                            .flex()
                            .items_center()
                            .gap(size::GAP)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(profile.name.clone()))
                                    .child(div().truncate().child(endpoint(profile))),
                            )
                            .child(
                                Select::new(("review-environment", row))
                                    .options(
                                        Environment::ALL
                                            .map(|option| strings.environment_name(option)),
                                    )
                                    .selected(
                                        Environment::ALL
                                            .iter()
                                            .position(|option| option == environment),
                                    )
                                    .on_select(move |index, _, cx| {
                                        this.update(cx, |review, cx| {
                                            review.rows[row].1 = Environment::ALL[index];
                                            cx.notify();
                                        });
                                    }),
                            )
                    }),
            )
    }
}

pub fn open_local_review(
    hub: Entity<ConnectionHub>,
    window: &mut Window,
    cx: &mut App,
    on_done: impl Fn(&mut App) + 'static,
) -> bool {
    let rows: Vec<_> = hub
        .read(cx)
        .profiles()
        .iter()
        .filter(|profile| claims_local_remotely(profile))
        .map(|profile| (profile.clone(), profile.environment))
        .collect();
    if rows.is_empty() {
        return false;
    }
    let review = cx.new(|_| LocalReview { hub, rows });
    let done = Rc::new(on_done);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let dismissed = done.clone();
        let kept = done.clone();
        let saved = done.clone();
        let applying = review.clone();
        dialog
            .title(strings.review_title())
            .width(size::dialog_width(cx))
            .on_cancel(move |_, cx| dismissed(cx))
            .child(review.clone())
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("review-keep")
                            .label(strings.review_keep())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                kept(cx);
                            }),
                    )
                    .child(
                        Button::new("review-save")
                            .primary()
                            .label(strings.save())
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                applying.update(cx, |review, cx| review.apply(window, cx));
                                saved(cx);
                            }),
                    ),
            )
    });
    true
}

#[cfg(test)]
mod tests {
    use raica_domain::{ConnectionProfile, Environment};

    use super::reviewed;

    #[test]
    fn marking_a_connection_production_in_the_review_closes_it_to_ai_tools() {
        let open = ConnectionProfile {
            ai_access: true,
            ..Default::default()
        };
        assert!(!reviewed(&open, Environment::Prod).ai_access);
        assert!(reviewed(&open, Environment::Dev).ai_access);
    }
}
