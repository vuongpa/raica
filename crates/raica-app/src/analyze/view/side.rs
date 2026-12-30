use std::sync::Arc;

use gpui::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render,
    Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{ConnectionId, Engine, Error, Layout, Session, TableKind, TableRef};
use raica_ui::{
    Select, Spinner,
    theme::{Theme, Tone, size},
};

use crate::{
    analyze::text::tr,
    connections::{ConnectionHub, HubEvent, open_password_prompt, open_tunnel_failure},
    i18n::tr as app_tr,
    services::Services,
};

use super::environment_badge;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Source,
    Target,
    Only,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Depth {
    Connection,
    Schema,
    Table,
}

pub struct Changed;

pub struct Side {
    role: Role,
    depth: Depth,
    hub: Entity<ConnectionHub>,
    pub connection: Option<ConnectionId>,
    pub session: Option<Arc<dyn Session>>,
    schemas: Vec<String>,
    schema: Option<String>,
    tables: Vec<String>,
    table: Option<String>,
    loading: bool,
    problem: Option<Error>,
    task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Changed> for Side {}

impl Side {
    pub fn new(
        role: Role,
        depth: Depth,
        services: Services,
        connection: Option<ConnectionId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = cx.new(|_| ConnectionHub::new(services));
        let subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.subscribe_in(&hub, window, |_, hub, event, window, cx| match event {
                HubEvent::PasswordNeeded(connection) => {
                    open_password_prompt(hub.clone(), *connection, window, cx)
                }
                HubEvent::Failed(key) => open_tunnel_failure(hub, key, window, cx),
                HubEvent::Connected(_) | HubEvent::RowsRestored(_) | HubEvent::Created(_) => {}
            }),
        ];
        let reload = hub.update(cx, |hub, cx| hub.reload(cx));
        let task = cx.spawn(async move |this, cx| {
            reload.await;
            this.update(cx, |side: &mut Side, cx| {
                if let Some(connection) = connection
                    && side.hub.read(cx).profile(connection).is_some()
                {
                    side.choose_connection(connection, cx);
                }
                cx.notify();
            })
            .ok();
        });
        Side {
            role,
            depth,
            hub,
            connection: None,
            session: None,
            schemas: Vec::new(),
            schema: None,
            tables: Vec::new(),
            table: None,
            loading: false,
            problem: None,
            task: Some(task),
            _subscriptions: subscriptions,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.reload(cx)).detach();
    }

    pub fn engine(&self) -> Option<Engine> {
        self.session.as_ref().map(|session| session.engine())
    }

    pub fn schema(&self) -> Option<(Arc<dyn Session>, String)> {
        Some((self.session.clone()?, self.schema.clone()?))
    }

    pub fn table(&self) -> Option<(Arc<dyn Session>, TableRef)> {
        let (session, schema) = self.schema()?;
        let name = self.table.clone()?;
        Some((session, TableRef { schema, name }))
    }

    fn choose_connection(&mut self, connection: ConnectionId, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let key = hub.key(connection, "");
        let engine = hub.engine(connection);
        let home = hub
            .profile(connection)
            .map(|profile| profile.database.clone())
            .unwrap_or_default();
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        self.connection = Some(connection);
        self.session = None;
        self.schemas.clear();
        self.schema = None;
        self.tables.clear();
        self.table = None;
        self.problem = None;
        self.loading = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let outcome = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move {
                        session.set_read_only(true).await?;
                        let schemas = match session.engine().capabilities().layout {
                            Layout::Files => vec!["main".to_string()],
                            Layout::DatabasesOfSchemas | Layout::Databases => {
                                session.schemas().await?
                            }
                        };
                        Ok::<_, Error>((session, schemas))
                    })
                    .await
            }
            .await;
            this.update(cx, |side, cx| {
                side.loading = false;
                match outcome {
                    Ok((session, schemas)) => {
                        side.session = Some(session);
                        side.schemas = schemas;
                        let preferred = match engine.capabilities().layout {
                            Layout::DatabasesOfSchemas => "public",
                            Layout::Databases => home.as_str(),
                            Layout::Files => "main",
                        };
                        let chosen = side.schemas.iter().find(|name| *name == preferred);
                        match chosen.cloned() {
                            Some(schema) => side.choose_schema(schema, cx),
                            None => cx.emit(Changed),
                        }
                    }
                    Err(error) => side.problem = Some(error),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.emit(Changed);
        cx.notify();
    }

    fn choose_schema(&mut self, schema: String, cx: &mut Context<Self>) {
        self.schema = Some(schema.clone());
        self.tables.clear();
        self.table = None;
        self.problem = None;
        cx.emit(Changed);
        cx.notify();
        let Some(session) = self.session.clone().filter(|_| self.depth == Depth::Table) else {
            return;
        };
        self.loading = true;
        self.task = Some(cx.spawn(async move |this, cx| {
            let tables = cx
                .background_executor()
                .spawn(async move { session.tables(&schema).await })
                .await;
            this.update(cx, |side, cx| {
                side.loading = false;
                match tables {
                    Ok(tables) => {
                        side.tables = tables
                            .into_iter()
                            .filter(|summary| summary.kind == TableKind::Table)
                            .map(|summary| summary.table.name)
                            .collect();
                    }
                    Err(error) => side.problem = Some(error),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn choose_table(&mut self, table: String, cx: &mut Context<Self>) {
        self.table = Some(table);
        cx.emit(Changed);
        cx.notify();
    }

    fn picker(
        &self,
        id: &'static str,
        options: Vec<String>,
        current: Option<&String>,
        placeholder: &'static str,
        choose: fn(&mut Side, String, &mut Context<Side>),
        cx: &mut Context<Self>,
    ) -> Select {
        let selected = current.and_then(|current| options.iter().position(|name| name == current));
        let entity = cx.entity();
        let chosen = options.clone();
        Select::new(id)
            .dense()
            .width(size::select_connection(cx))
            .options(options.clone())
            .selected(selected)
            .placeholder(placeholder)
            .disabled(chosen.is_empty())
            .on_select(move |index, _, cx| {
                if let Some(name) = chosen.get(index).cloned() {
                    entity.update(cx, |side, cx| choose(side, name, cx));
                }
            })
    }
}

impl Render for Side {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let strings = tr(cx);
        let danger = Theme::of(cx).ink(Tone::Danger);
        let hub = self.hub.read(cx);
        let offered = |engine: Engine| match self.depth {
            Depth::Connection => true,
            Depth::Schema => engine.capabilities().schema_compare,
            Depth::Table => engine.capabilities().data_compare,
        };
        let profiles: Vec<_> = hub
            .profiles()
            .iter()
            .filter(|profile| offered(profile.engine))
            .collect();
        let ids: Vec<ConnectionId> = profiles.iter().map(|profile| profile.id).collect();
        let names: Vec<String> = profiles
            .iter()
            .map(|profile| profile.name.clone())
            .collect();
        let environment = self
            .connection
            .and_then(|id| hub.profile(id))
            .map(|profile| profile.environment);
        let selected = self
            .connection
            .and_then(|connection| ids.iter().position(|id| *id == connection));
        let entity = cx.entity();
        let connection = Select::new("analyze-connection")
            .dense()
            .width(size::select_connection(cx))
            .options(names)
            .selected(selected)
            .placeholder(strings.connection())
            .disabled(ids.is_empty())
            .on_select(move |index, _, cx| {
                if let Some(id) = ids.get(index).copied() {
                    entity.update(cx, |side, cx| side.choose_connection(id, cx));
                }
            });
        let schemas = (self.depth >= Depth::Schema
            && self
                .engine()
                .is_none_or(|engine| engine.capabilities().has_databases()))
        .then(|| {
            self.picker(
                "analyze-schema",
                self.schemas.clone(),
                self.schema.as_ref(),
                strings.schema(),
                Side::choose_schema,
                cx,
            )
        });
        let tables = (self.depth == Depth::Table).then(|| {
            self.picker(
                "analyze-table",
                self.tables.clone(),
                self.table.as_ref(),
                strings.table(),
                Side::choose_table,
                cx,
            )
        });
        let label = match self.role {
            Role::Source => Some(strings.source()),
            Role::Target => Some(strings.target()),
            Role::Only => None,
        };
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap(size::GAP)
            .px(size::PADDING)
            .py(size::TIGHT_GAP)
            .when_some(label, |this, label| {
                this.child(div().w(size::form_label(cx) * 0.6).flex_none().child(label))
            })
            .child(connection)
            .children(schemas)
            .children(tables)
            .children(environment.and_then(environment_badge))
            .when(self.loading, |this| this.child(Spinner::new()))
            .children(self.problem.as_ref().map(|error| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(danger)
                    .child(app_tr(cx).error(error))
            }))
    }
}
