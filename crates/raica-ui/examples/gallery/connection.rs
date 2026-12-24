use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, Styled, Window, div,
};
use raica_ui::{
    Button, Checkbox, Form, InputState, PasswordField, Select, TextField, Toast, UnderlineTabs,
    WindowExt as _, theme::size,
};

pub struct Connection {
    host: Entity<InputState>,
    port: Entity<InputState>,
    database: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    tab: usize,
    kind: usize,
    save_password: bool,
    testing: bool,
}

impl Connection {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |value: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        Self {
            host: field("localhost", window, cx),
            port: field("5432", window, cx),
            database: field("shop", window, cx),
            username: field("app", window, cx),
            password: cx.new(|cx| {
                InputState::new(window, cx)
                    .default_value("secret")
                    .masked(true)
            }),
            tab: 0,
            kind: 0,
            save_password: true,
            testing: false,
        }
    }

    fn test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.testing = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.testing = false;
                window.toast(Toast::success("Connected: PostgreSQL 16.4"), cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Connection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = cx.entity();
        let kinds = cx.entity();
        let save = cx.entity();
        div()
            .flex()
            .flex_col()
            .child(
                UnderlineTabs::new("connection-tabs")
                    .item("Main")
                    .item("Driver properties")
                    .item("General")
                    .selected(self.tab)
                    .on_select(move |index, _, cx| {
                        tabs.update(cx, |this, cx| {
                            this.tab = index;
                            cx.notify();
                        });
                    }),
            )
            .child(
                div().p(size::PANEL_PADDING).child(
                    Form::new()
                        .row(
                            "Host",
                            div()
                                .flex()
                                .w_full()
                                .items_center()
                                .gap(size::GAP)
                                .child(TextField::new(&self.host))
                                .child("Port")
                                .child(TextField::new(&self.port).width(size::form_label(cx) / 2.)),
                        )
                        .row("Database", TextField::new(&self.database))
                        .row("Username", TextField::new(&self.username))
                        .row("Password", PasswordField::new(&self.password))
                        .row(
                            "Environment",
                            Select::new("environment")
                                .options(["Development", "Staging", "Production"])
                                .selected(Some(self.kind))
                                .on_select(move |index, _, cx| {
                                    kinds.update(cx, |this, cx| {
                                        this.kind = index;
                                        cx.notify();
                                    });
                                }),
                        )
                        .unlabeled(
                            Checkbox::new("save-password")
                                .label("Save password")
                                .checked(self.save_password)
                                .on_change(move |checked, _, cx| {
                                    save.update(cx, |this, cx| {
                                        this.save_password = checked;
                                        cx.notify();
                                    });
                                }),
                        ),
                ),
            )
    }
}

pub fn open(window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| Connection::new(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let testing = form.read(cx).testing;
        let tester = form.clone();
        dialog
            .title("New connection · PostgreSQL")
            .flush()
            .child(form.clone())
            .footer_start(
                Button::new("test")
                    .label("Test Connection")
                    .loading(testing)
                    .on_click(move |_, window, cx| {
                        tester.update(cx, |form, cx| form.test(window, cx));
                    }),
            )
            .footer(
                Button::new("cancel")
                    .label("Cancel")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
            .footer(
                Button::new("finish")
                    .primary()
                    .label("Finish")
                    .on_click(|_, window, cx| {
                        window.close_dialog(cx);
                        window.toast(Toast::info("Connection saved"), cx);
                    }),
            )
            .on_confirm(|_, _| true)
    });
}
