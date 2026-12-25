use std::{collections::HashMap, sync::Arc};

use chrono::Utc;
use futures::{
    FutureExt as _,
    channel::oneshot,
    future::{Either, Shared, select},
};
use gpui::{App, Context, EventEmitter, Task};
use raica_domain::{
    CommitMode, ConnectionId, ConnectionProfile, Engine, Error, HistoryEntry, PasswordHome,
    PasswordUpdate, Refusal, Result, SchemaObject, Session, SessionState, TableRef, TableStructure,
    Transport, UndoId, duplicate_connection, sql::ParameterValue, unused_name,
};

use crate::{connections::Catalog, services::Services};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SessionKey {
    pub connection: ConnectionId,
    pub database: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    Closed,
    Connecting,
    Open,
    Failed(Error),
}

pub enum HubEvent {
    Connected(SessionKey),
    Failed(SessionKey),
    PasswordNeeded(ConnectionId),
    RowsRestored(SessionKey),
    Created(ConnectionId),
}

#[derive(Clone, Debug)]
pub enum PasswordNeed {
    EveryTime,
    Unreachable(Error),
}

struct Asking {
    need: PasswordNeed,
    waiting: Vec<oneshot::Sender<Option<String>>>,
}

#[derive(Clone, Copy, Debug)]
pub enum TransactionOp {
    Commit,
    Rollback,
    Mode(CommitMode),
    ReadOnly(bool),
}

type Connecting = Shared<Task<Result<Arc<dyn Session>>>>;

enum Link {
    Connecting {
        task: Connecting,
        cancel: oneshot::Sender<()>,
        attempt: u64,
    },
    Open(Arc<dyn Session>),
    Failed(Error),
}

pub struct ConnectionHub {
    services: Services,
    profiles: Vec<ConnectionProfile>,
    links: HashMap<SessionKey, Link>,
    catalogs: HashMap<SessionKey, Catalog>,
    asking: HashMap<ConnectionId, Asking>,
    given: HashMap<ConnectionId, String>,
    attempts: u64,
    pub load_error: Option<Error>,
    pub parameter_values: HashMap<(ConnectionId, String), ParameterValue>,
}

impl EventEmitter<HubEvent> for ConnectionHub {}

impl ConnectionHub {
    pub fn new(services: Services) -> Self {
        Self {
            services,
            profiles: Vec::new(),
            links: HashMap::new(),
            catalogs: HashMap::new(),
            asking: HashMap::new(),
            given: HashMap::new(),
            attempts: 0,
            load_error: None,
            parameter_values: HashMap::new(),
        }
    }

    pub fn services(&self) -> &Services {
        &self.services
    }

    pub fn profiles(&self) -> &[ConnectionProfile] {
        &self.profiles
    }

    pub fn profile(&self, id: ConnectionId) -> Option<&ConnectionProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    pub fn engine(&self, id: ConnectionId) -> Engine {
        self.profile(id)
            .map(|profile| profile.engine)
            .unwrap_or_default()
    }

    pub fn key(&self, connection: ConnectionId, database: &str) -> SessionKey {
        let database = match self.profile(connection) {
            Some(profile) if profile.engine.capabilities().session_per_database() => {
                if database.is_empty() {
                    profile.database.clone()
                } else {
                    database.to_string()
                }
            }
            _ => String::new(),
        };
        SessionKey {
            connection,
            database,
        }
    }

    pub fn state(&self, key: &SessionKey) -> LinkState {
        match self.links.get(key) {
            None => LinkState::Closed,
            Some(Link::Connecting { .. }) => LinkState::Connecting,
            Some(Link::Open(_)) => LinkState::Open,
            Some(Link::Failed(error)) => LinkState::Failed(error.clone()),
        }
    }

    pub fn opened(&self, key: &SessionKey) -> Option<Arc<dyn Session>> {
        match self.links.get(key) {
            Some(Link::Open(session)) => Some(session.clone()),
            _ => None,
        }
    }

    pub fn session_state(&self, key: &SessionKey) -> Option<SessionState> {
        self.opened(key).map(|session| session.state())
    }

    pub fn is_read_only(&self, key: &SessionKey) -> bool {
        self.session_state(key).map_or_else(
            || {
                self.profile(key.connection)
                    .is_some_and(|profile| profile.read_only)
            },
            |state| state.read_only,
        )
    }

    pub fn commit_mode(&self, key: &SessionKey) -> CommitMode {
        self.session_state(key).map_or_else(
            || {
                self.profile(key.connection)
                    .map(|profile| profile.environment.policy().commit_mode)
                    .unwrap_or_default()
            },
            |state| state.commit_mode,
        )
    }

    pub fn open_sessions(&self) -> impl Iterator<Item = (&SessionKey, &Arc<dyn Session>)> {
        self.links.iter().filter_map(|(key, link)| match link {
            Link::Open(session) => Some((key, session)),
            _ => None,
        })
    }

    pub fn server(&self, key: &SessionKey) -> Option<Engine> {
        self.opened(key).map(|session| session.server())
    }

    pub fn transport(&self, key: &SessionKey) -> Option<Transport> {
        self.opened(key).and_then(|session| session.transport())
    }

    pub fn catalog(&self, key: &SessionKey) -> Option<&Catalog> {
        self.catalogs.get(key)
    }

    pub fn current_schema(&self, key: &SessionKey) -> Option<String> {
        self.opened(key)
            .and_then(|session| session.current_schema())
    }

    pub fn open_transactions(&self) -> Vec<(SessionKey, u32)> {
        self.links
            .iter()
            .filter_map(|(key, link)| match link {
                Link::Open(session) => Some((key, session.state().transaction.pending_writes())),
                _ => None,
            })
            .filter(|(_, writes)| *writes > 0)
            .map(|(key, writes)| (key.clone(), writes))
            .collect()
    }

    pub fn uncommitted(&self, id: ConnectionId) -> u64 {
        self.open_transactions()
            .into_iter()
            .filter(|(key, _)| key.connection == id)
            .map(|(_, writes)| u64::from(writes))
            .sum()
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) -> Task<()> {
        let store = self.services.profiles.clone();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { store.profiles() })
                .await;
            this.update(cx, |hub, cx| {
                match loaded {
                    Ok(mut profiles) => {
                        profiles.sort_by_key(|profile| profile.name.to_lowercase());
                        hub.profiles = profiles;
                        hub.load_error = None;
                    }
                    Err(error) => hub.load_error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
    }

    pub fn session(
        &mut self,
        key: &SessionKey,
        cx: &mut Context<Self>,
    ) -> Task<Result<Arc<dyn Session>>> {
        let task = match self.links.get(key) {
            Some(Link::Open(session)) => return Task::ready(Ok(session.clone())),
            Some(Link::Connecting { task, .. }) => task.clone(),
            _ => self.connect(key.clone(), cx),
        };
        cx.background_executor().spawn(task)
    }

    fn connect(&mut self, key: SessionKey, cx: &mut Context<Self>) -> Connecting {
        let Some(mut profile) = self.profile(key.connection).cloned() else {
            return Task::ready(Err(Error::Refused(Refusal::UnknownConnection))).shared();
        };
        let Some(driver) = self.services.drivers.driver(profile.engine) else {
            let error = Error::Refused(Refusal::UnsupportedEngine(profile.engine));
            self.links.insert(key, Link::Failed(error.clone()));
            cx.notify();
            return Task::ready(Err(error)).shared();
        };
        if profile.engine.capabilities().session_per_database() && profile.database != key.database
        {
            profile = profile.for_database(&key.database);
        }
        let store = self.services.profiles.clone();
        let (cancel, cancelled) = oneshot::channel();
        self.attempts += 1;
        let attempt = self.attempts;

        let id = profile.id;
        let given = self.given.get(&id).cloned();
        let attempt_connect = cx.spawn(async move |this, cx| {
            let password = match given {
                Some(password) => Some(password),
                None => {
                    let stored = if profile.ask_password {
                        Err(PasswordNeed::EveryTime)
                    } else {
                        let loaded = cx
                            .background_executor()
                            .spawn(async move { store.password(id) })
                            .await;
                        match loaded {
                            Ok(password) => Ok(password),
                            Err(error @ Error::Refused(Refusal::KeyringUnreachable(_))) => {
                                Err(PasswordNeed::Unreachable(error))
                            }
                            Err(error) => return Err(error),
                        }
                    };
                    match stored {
                        Ok(password) => password,
                        Err(need) => {
                            let answer = this
                                .update(cx, |hub, cx| hub.ask_password(id, need, cx))
                                .map_err(|_| Error::Cancelled)?;
                            Some(answer.await.ok().flatten().ok_or(Error::Cancelled)?)
                        }
                    }
                }
            };
            cx.background_executor()
                .spawn(async move { driver.connect(&profile, password.as_deref()).await })
                .await
        });
        let settled = key.clone();
        let task = cx
            .spawn(async move |this, cx| {
                let outcome = match select(attempt_connect, cancelled).await {
                    Either::Left((outcome, _)) => outcome,
                    Either::Right(_) => Err(Error::Cancelled),
                };
                this.update(cx, |hub, cx| hub.settle(settled, attempt, &outcome, cx))
                    .ok();
                outcome
            })
            .shared();
        self.links.insert(
            key,
            Link::Connecting {
                task: task.clone(),
                cancel,
                attempt,
            },
        );
        cx.notify();
        task
    }

    fn settle(
        &mut self,
        key: SessionKey,
        attempt: u64,
        outcome: &Result<Arc<dyn Session>>,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.links.get(&key), Some(Link::Connecting { attempt: current, .. }) if *current == attempt)
        {
            return;
        }
        match outcome {
            Ok(session) => {
                self.links.insert(key.clone(), Link::Open(session.clone()));
                self.load_catalog(key.clone(), session.clone(), cx);
                cx.emit(HubEvent::Connected(key));
            }
            Err(Error::Cancelled) => {
                self.links.remove(&key);
            }
            Err(error) => {
                self.given.remove(&key.connection);
                self.links.insert(key.clone(), Link::Failed(error.clone()));
                cx.emit(HubEvent::Failed(key));
            }
        }
        cx.notify();
    }

    fn ask_password(
        &mut self,
        connection: ConnectionId,
        need: PasswordNeed,
        cx: &mut Context<Self>,
    ) -> oneshot::Receiver<Option<String>> {
        let (sender, receiver) = oneshot::channel();
        let first = !self.asking.contains_key(&connection);
        self.asking
            .entry(connection)
            .or_insert_with(|| Asking {
                need,
                waiting: Vec::new(),
            })
            .waiting
            .push(sender);
        if first {
            cx.emit(HubEvent::PasswordNeeded(connection));
        }
        receiver
    }

    pub fn password_need(&self, connection: ConnectionId) -> Option<&PasswordNeed> {
        self.asking.get(&connection).map(|asking| &asking.need)
    }

    pub fn answer_password(
        &mut self,
        connection: ConnectionId,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(asking) = self.asking.remove(&connection) else {
            return;
        };
        match &password {
            Some(password) => {
                self.given.insert(connection, password.clone());
            }
            None => {
                self.given.remove(&connection);
            }
        }
        for waiting in asking.waiting {
            waiting.send(password.clone()).ok();
        }
        cx.notify();
    }

    pub fn cancel_connecting(&mut self, key: &SessionKey, cx: &mut Context<Self>) {
        if self.state(key) != LinkState::Connecting {
            return;
        }
        if let Some(Link::Connecting { cancel, .. }) = self.links.remove(key) {
            cancel.send(()).ok();
        }
        cx.notify();
    }

    pub fn disconnect(&mut self, id: ConnectionId, cx: &mut Context<Self>) {
        let keys: Vec<SessionKey> = self
            .links
            .keys()
            .filter(|key| key.connection == id)
            .cloned()
            .collect();
        for key in keys {
            match self.links.remove(&key) {
                Some(Link::Connecting { cancel, .. }) => {
                    cancel.send(()).ok();
                }
                Some(Link::Open(session)) => session.close_tunnel(),
                _ => {}
            }
        }
        self.catalogs.retain(|key, _| key.connection != id);
        self.given.remove(&id);
        cx.notify();
    }

    pub fn refresh_catalog(&mut self, key: &SessionKey, cx: &mut Context<Self>) {
        if let Some(session) = self.opened(key) {
            self.load_catalog(key.clone(), session, cx);
        }
    }

    fn load_catalog(&mut self, key: SessionKey, session: Arc<dyn Session>, cx: &mut Context<Self>) {
        let engine = self.engine(key.connection);
        let catalog = self.catalogs.entry(key.clone()).or_default();
        catalog.loading = true;
        catalog.error = None;
        catalog.structures.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let lister = session.clone();
            let listed = cx
                .background_executor()
                .spawn(async move {
                    let databases = if engine.capabilities().has_databases() {
                        lister.databases().await?
                    } else {
                        Vec::new()
                    };
                    Ok::<_, Error>((databases, lister.schemas().await?))
                })
                .await;
            let schemas = match listed {
                Ok((databases, schemas)) => {
                    this.update(cx, |hub, cx| {
                        if let Some(catalog) = hub.catalogs.get_mut(&key) {
                            catalog.databases = databases;
                            catalog.schemas = schemas.clone();
                            catalog.tables.retain(|schema, _| schemas.contains(schema));
                            catalog.objects.retain(|schema, _| schemas.contains(schema));
                        }
                        cx.notify();
                    })
                    .ok();
                    schemas
                }
                Err(error) => {
                    this.update(cx, |hub, cx| {
                        if let Some(catalog) = hub.catalogs.get_mut(&key) {
                            catalog.loading = false;
                            catalog.error = Some(error);
                        }
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            for schema in schemas.clone() {
                let lister = session.clone();
                let name = schema.clone();
                let tables = cx
                    .background_executor()
                    .spawn(async move { lister.tables(&name).await })
                    .await;
                this.update(cx, |hub, cx| {
                    if let Some(catalog) = hub.catalogs.get_mut(&key) {
                        match tables {
                            Ok(tables) => {
                                catalog.tables.insert(schema, tables);
                            }
                            Err(error) => catalog.error = Some(error),
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
            for schema in schemas {
                let lister = session.clone();
                let name = schema.clone();
                let objects = cx
                    .background_executor()
                    .spawn(async move { lister.objects(&name).await })
                    .await;
                this.update(cx, |hub, cx| {
                    if let Some(catalog) = hub.catalogs.get_mut(&key) {
                        match objects {
                            Ok(objects) => {
                                catalog.objects.insert(schema, objects);
                            }
                            Err(error) => catalog.error = Some(error),
                        }
                    }
                    cx.notify();
                })
                .ok();
            }
            this.update(cx, |hub, cx| {
                if let Some(catalog) = hub.catalogs.get_mut(&key) {
                    catalog.loading = false;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn structure(
        &mut self,
        key: &SessionKey,
        table: TableRef,
        cx: &mut Context<Self>,
    ) -> Task<Result<TableStructure>> {
        if let Some(structure) = self
            .catalogs
            .get(key)
            .and_then(|catalog| catalog.structures.get(&table))
        {
            return Task::ready(Ok(structure.clone()));
        }
        let session = self.session(key, cx);
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            let session = session.await?;
            let requested = table.clone();
            let structure = cx
                .background_executor()
                .spawn(async move { session.structure(&requested).await })
                .await?;
            this.update(cx, |hub, _| {
                if let Some(catalog) = hub.catalogs.get_mut(&key) {
                    catalog.structures.insert(table, structure.clone());
                }
            })
            .ok();
            Ok(structure)
        })
    }

    pub fn definition(
        &mut self,
        key: &SessionKey,
        object: SchemaObject,
        cx: &mut Context<Self>,
    ) -> Task<Result<Option<String>>> {
        let session = self.session(key, cx);
        cx.spawn(async move |_, cx| {
            let session = session.await?;
            cx.background_executor()
                .spawn(async move { session.definition(&object).await })
                .await
        })
    }

    pub fn use_schema(
        &mut self,
        key: &SessionKey,
        schema: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let session = self.session(key, cx);
        cx.spawn(async move |this, cx| {
            let session = session.await?;
            cx.background_executor()
                .spawn(async move { session.use_schema(&schema).await })
                .await?;
            this.update(cx, |_, cx| cx.notify()).ok();
            Ok(())
        })
    }

    pub fn transaction(
        &mut self,
        key: &SessionKey,
        op: TransactionOp,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let Some(session) = self.opened(key) else {
            return Task::ready(Err(Error::Refused(Refusal::Disconnected)));
        };
        let work = cx.background_executor().spawn(async move {
            match op {
                TransactionOp::Commit => session.commit().await,
                TransactionOp::Rollback => session.rollback().await,
                TransactionOp::Mode(mode) => session.set_commit_mode(mode).await,
                TransactionOp::ReadOnly(read_only) => session.set_read_only(read_only).await,
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = work.await;
            this.update(cx, |_, cx| cx.notify()).ok();
            outcome
        })
    }

    pub fn save_profile(
        &mut self,
        profile: ConnectionProfile,
        password: PasswordUpdate,
        reconnect: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let store = self.services.profiles.clone();
        let id = profile.id;
        let write = cx
            .background_executor()
            .spawn(async move { store.save(&profile, &password) });
        cx.spawn(async move |this, cx| {
            write.await?;
            let reload = this.update(cx, |hub, cx| {
                if reconnect {
                    hub.disconnect(id, cx);
                }
                hub.reload(cx)
            });
            if let Ok(reload) = reload {
                reload.await;
            }
            Ok(())
        })
    }

    pub fn import(
        &mut self,
        connections: Vec<(ConnectionProfile, PasswordUpdate)>,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let store = self.services.profiles.clone();
        let write = cx.background_executor().spawn(async move {
            connections
                .iter()
                .try_for_each(|(profile, password)| store.save(profile, password))
        });
        cx.spawn(async move |this, cx| {
            let written = write.await;
            if let Ok(reload) = this.update(cx, |hub, cx| hub.reload(cx)) {
                reload.await;
            }
            written
        })
    }

    pub fn duplicate_profile(
        &mut self,
        id: ConnectionId,
        wanted: String,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let Some(source) = self.profile(id).cloned() else {
            return Task::ready(Ok(()));
        };
        let name = unused_name(wanted, &self.profiles);
        let store = self.services.profiles.clone();
        let write = cx
            .background_executor()
            .spawn(async move { duplicate_connection(store.as_ref(), &source, name) });
        cx.spawn(async move |this, cx| {
            write.await?;
            if let Ok(reload) = this.update(cx, |hub, cx| hub.reload(cx)) {
                reload.await;
            }
            Ok(())
        })
    }

    pub fn delete_profile(&mut self, id: ConnectionId, cx: &mut Context<Self>) -> Task<Result<()>> {
        let store = self.services.profiles.clone();
        let scripts = self.services.scripts.clone();
        self.disconnect(id, cx);
        let delete = cx.background_executor().spawn(async move {
            for script in scripts.scripts(id)? {
                scripts.delete_script(script.id)?;
            }
            store.delete(id)
        });
        cx.spawn(async move |this, cx| {
            delete.await?;
            if let Ok(reload) = this.update(cx, |hub, cx| hub.reload(cx)) {
                reload.await;
            }
            Ok(())
        })
    }

    pub fn password(&self, id: ConnectionId, cx: &App) -> Task<Result<Option<String>>> {
        let store = self.services.profiles.clone();
        cx.background_executor()
            .spawn(async move { store.password(id) })
    }

    pub fn password_home(&self, cx: &App) -> Task<Result<PasswordHome>> {
        let store = self.services.profiles.clone();
        cx.background_executor()
            .spawn(async move { store.password_home() })
    }

    pub fn test(
        &self,
        profile: ConnectionProfile,
        password: Option<String>,
        cx: &App,
    ) -> Task<Result<Option<Transport>>> {
        let driver = self.services.drivers.driver(profile.engine);
        cx.background_executor().spawn(async move {
            let driver =
                driver.ok_or(Error::Refused(Refusal::UnsupportedEngine(profile.engine)))?;
            let session = driver.connect(&profile, password.as_deref()).await?;
            session.schemas().await?;
            Ok(session.transport())
        })
    }

    pub fn test_tunnel(&self, profile: ConnectionProfile, cx: &App) -> Task<Result<()>> {
        let driver = self.services.drivers.driver(profile.engine);
        cx.background_executor().spawn(async move {
            let driver =
                driver.ok_or(Error::Refused(Refusal::UnsupportedEngine(profile.engine)))?;
            driver.test_tunnel(&profile).await
        })
    }

    pub fn record(
        &self,
        connection: ConnectionId,
        statement: String,
        elapsed_ms: u64,
        error: Option<String>,
        undo: Option<UndoId>,
        cx: &App,
    ) {
        let history = self.services.history.clone();
        let entry = HistoryEntry {
            connection,
            statement,
            executed_at: Utc::now(),
            elapsed_ms,
            error,
            undo,
            from_ai: false,
        };
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = history.append(&entry) {
                    eprintln!("Could not write history: {error}");
                }
            })
            .detach();
    }
}
