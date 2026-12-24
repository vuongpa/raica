mod data;
mod schema;
mod side;
mod slow;

use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Subscription, Window, div,
};
use raica_domain::{ConnectionId, Environment};
use raica_ui::{
    Badge, Button, IconName, MenuItem,
    theme::{Surface, Theme, Tone, size},
};

use crate::{
    dialogs,
    i18n::{self, tr as app_tr},
    pro::text::tr,
    services::Services,
    workbench::{Workbench, environment_tone},
};

use self::{data::DataView, schema::SchemaView, slow::SlowView};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProKind {
    Schema,
    Data,
    Slow,
}

impl ProKind {
    const ALL: [ProKind; 3] = [ProKind::Schema, ProKind::Data, ProKind::Slow];

    fn title(self, cx: &App) -> &'static str {
        match self {
            ProKind::Schema => tr(cx).compare_schemas(),
            ProKind::Data => tr(cx).compare_data(),
            ProKind::Slow => tr(cx).slow_queries(),
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            ProKind::Schema => IconName::Swap,
            ProKind::Data => IconName::Table,
            ProKind::Slow => IconName::History,
        }
    }
}

pub struct OpenScript {
    pub connection: ConnectionId,
    pub content: String,
}

enum Page {
    Schema(Entity<SchemaView>),
    Data(Entity<DataView>),
    Slow(Entity<SlowView>),
}

pub struct ProTab {
    pub kind: ProKind,
    page: Page,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OpenScript> for ProTab {}

fn forward<T: EventEmitter<OpenScript>>(
    page: &Entity<T>,
    cx: &mut Context<ProTab>,
) -> Vec<Subscription> {
    vec![
        cx.subscribe(page, |_, _, event: &OpenScript, cx| {
            cx.emit(OpenScript {
                connection: event.connection,
                content: event.content.clone(),
            })
        }),
        cx.observe(page, |_, _, cx| cx.notify()),
    ]
}

impl ProTab {
    pub fn new(
        kind: ProKind,
        services: Services,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (page, mut subscriptions) = match kind {
            ProKind::Schema => {
                let view = cx.new(|cx| SchemaView::new(services, connection, window, cx));
                let subscriptions = forward(&view, cx);
                (Page::Schema(view), subscriptions)
            }
            ProKind::Data => {
                let view = cx.new(|cx| DataView::new(services, connection, window, cx));
                let subscriptions = forward(&view, cx);
                (Page::Data(view), subscriptions)
            }
            ProKind::Slow => {
                let view = cx.new(|cx| SlowView::new(services, connection, window, cx));
                let subscriptions = forward(&view, cx);
                (Page::Slow(view), subscriptions)
            }
        };
        subscriptions.push(i18n::follow(window, cx, |_, _, cx| cx.notify()));
        ProTab {
            kind,
            page,
            _subscriptions: subscriptions,
        }
    }

    pub fn connection(&self, cx: &App) -> ConnectionId {
        let chosen = match &self.page {
            Page::Schema(view) => view.read(cx).connection(cx),
            Page::Data(view) => view.read(cx).connection(cx),
            Page::Slow(view) => view.read(cx).connection(cx),
        };
        chosen.unwrap_or_default()
    }

    pub fn title(&self, cx: &App) -> SharedString {
        self.kind.title(cx).into()
    }

    pub fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.page {
            Page::Schema(view) => view.update(cx, |view, cx| view.activate(window, cx)),
            Page::Data(view) => view.update(cx, |view, cx| view.activate(window, cx)),
            Page::Slow(view) => view.update(cx, |view, cx| view.activate(window, cx)),
        }
    }

    pub fn is_busy(&self, cx: &App) -> bool {
        match &self.page {
            Page::Schema(view) => view.read(cx).is_busy(),
            Page::Data(view) => view.read(cx).is_busy(),
            Page::Slow(view) => view.read(cx).is_busy(),
        }
    }

    pub fn cancel(&mut self, cx: &mut Context<Self>) {
        match &self.page {
            Page::Schema(view) => view.update(cx, |view, cx| view.cancel(cx)),
            Page::Data(view) => view.update(cx, |view, cx| view.cancel(cx)),
            Page::Slow(view) => view.update(cx, |view, cx| view.cancel(cx)),
        }
    }
}

impl Render for ProTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let page = match &self.page {
            Page::Schema(view) => div().child(view.clone()),
            Page::Data(view) => div().child(view.clone()),
            Page::Slow(view) => div().child(view.clone()),
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap_x(size::GAP)
                    .min_h(size::sub_bar(cx))
                    .px(size::PADDING)
                    .border_b_1()
                    .border_color(theme.palette.strong_border)
                    .child(Badge::new("Pro").tone(Tone::Accent).solid())
                    .child(div().min_w_0().child(strings.banner()))
                    .child(
                        Button::new("pro-about")
                            .ghost()
                            .icon(IconName::Info)
                            .label(strings.free_and_pro())
                            .on_click(|_, window, cx| about(window, cx)),
                    ),
            )
            .child(page.flex_1().min_h_0())
    }
}

pub fn about(window: &mut Window, cx: &mut App) {
    let strings = tr(cx);
    let lines = strings
        .free_and_pro_lines()
        .into_iter()
        .map(SharedString::from)
        .collect();
    dialogs::inform(strings.free_and_pro(), lines, window, cx);
}

pub fn menu_button(workbench: Entity<Workbench>) -> Button {
    Button::new("pro-menu")
        .surface(Surface::Toolbar)
        .icon(IconName::Swap)
        .caret()
        .menu(move |mut menu, _, cx: &mut App| {
            let strings = tr(cx);
            menu = menu.header(strings.tools());
            for kind in ProKind::ALL {
                let workbench = workbench.clone();
                menu = menu.item(
                    MenuItem::new(strings.menu_item(kind.title(cx)))
                        .icon(kind.icon())
                        .on_select(move |window, cx| {
                            workbench
                                .update(cx, |workbench, cx| workbench.open_pro(kind, window, cx))
                        }),
                );
            }
            menu
        })
}

fn environment_badge(environment: Environment) -> Option<Badge> {
    environment_tone(environment).map(|tone| {
        Badge::new(environment.label().to_uppercase())
            .tone(tone)
            .solid()
    })
}

fn message(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .p(size::PANEL_PADDING)
        .text_color(Theme::of(cx).palette.hint)
        .child(div().min_w_0().text_center().child(text.into()))
}

fn failure(error: &raica_domain::Error, cx: &App) -> gpui::Div {
    message(app_tr(cx).error(error), cx).text_color(Theme::of(cx).ink(Tone::Danger))
}
