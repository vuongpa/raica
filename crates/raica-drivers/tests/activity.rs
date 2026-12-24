mod support;

use std::{
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Error, Execution, Refusal, Result, ServerSession,
    ServerSessions, Session, SessionAction,
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");
const PATIENCE: Duration = Duration::from_secs(20);

type Db = Arc<dyn Session>;

fn postgres_profile() -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Postgres,
        host: "127.0.0.1".into(),
        port: Some(55433),
        user: "postgres".into(),
        database: "raica".into(),
        ..Default::default()
    }
}

fn mysql_profile() -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Mysql,
        host: "127.0.0.1".into(),
        port: Some(53306),
        user: "root".into(),
        database: "raica".into(),
        ..Default::default()
    }
}

fn open(profile: &ConnectionProfile) -> Db {
    connect(profile, PASSWORD).unwrap()
}

fn number(session: &Db, statement: &str) -> u64 {
    texts(&rows(session, statement), 0)[0].parse().unwrap()
}

fn run_later(session: &Db, statement: String) -> JoinHandle<Result<Execution>> {
    let session = session.clone();
    thread::spawn(move || block_on(session.execute(None, &statement, 10)))
}

fn listed(viewer: &Db) -> ServerSessions {
    block_on(viewer.server_sessions()).unwrap()
}

fn wait_for(viewer: &Db, id: u64, ready: impl Fn(&ServerSession) -> bool) -> ServerSession {
    let started = Instant::now();
    loop {
        let found = listed(viewer)
            .sessions
            .into_iter()
            .find(|session| session.id == id);
        if let Some(session) = found.as_ref()
            && ready(session)
        {
            return session.clone();
        }
        assert!(started.elapsed() < PATIENCE, "session {id}: {found:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn running(part: &'static str) -> impl Fn(&ServerSession) -> bool {
    move |session| {
        session.busy
            && session
                .statement
                .as_deref()
                .is_some_and(|statement| statement.contains(part))
    }
}

fn end(viewer: &Db, seen: &ServerSession, action: SessionAction) -> Result<()> {
    block_on(viewer.end_session(seen, action))
}

fn changed() -> Error {
    Error::Refused(Refusal::SessionChanged)
}

struct Table {
    name: String,
    session: Db,
}

impl Table {
    fn new(profile: &ConnectionProfile) -> Self {
        let session = open(profile);
        let name = format!("activity_{}", ConnectionId::new().0.simple());
        exec(
            &session,
            &format!("create table {name} (id int primary key, note text)"),
        );
        exec(&session, &format!("insert into {name} values (1, 'a')"));
        Table { name, session }
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let statement = format!("drop table if exists {}", self.name);
        block_on(self.session.execute_irreversible(None, &statement, 0)).ok();
    }
}

fn blocked_row(profile: &ConnectionProfile, backend: &str) {
    let table = Table::new(profile);
    let (holder, waiter, viewer) = (open(profile), open(profile), open(profile));
    let holder_id = number(&holder, backend);
    let waiter_id = number(&waiter, backend);
    exec(&holder, "begin");
    exec(
        &holder,
        &format!("update {} set note = 'held' where id = 1", table.name),
    );
    let waiting = run_later(
        &waiter,
        format!("update {} set note = 'wanted' where id = 1", table.name),
    );
    let blocked = wait_for(&viewer, waiter_id, |session| !session.blocked_by.is_empty());
    assert_eq!(blocked.blocked_by, [holder_id]);
    assert!(blocked.busy);
    assert!(blocked.statement.unwrap().contains("wanted"));
    let all = listed(&viewer);
    assert_eq!(all.blockers_unknown, None);
    assert!(!all.others_hidden);
    let holding = all.sessions.iter().find(|s| s.id == holder_id).unwrap();
    assert!(holding.blocked_by.is_empty());
    assert!(holding.seconds.is_some());
    assert!(!holding.user.is_empty());
    assert_eq!(holding.database, "raica");
    let own: Vec<&ServerSession> = all.sessions.iter().filter(|s| s.own).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].id, number(&viewer, backend));
    exec(&holder, "rollback");
    waiting.join().unwrap().unwrap();
}

#[test]
fn postgres_lists_sessions_and_who_blocks_whom() {
    blocked_row(&postgres_profile(), "select pg_backend_pid()");
}

#[test]
fn mysql_lists_sessions_and_who_blocks_whom() {
    blocked_row(&mysql_profile(), "select connection_id()");
}

#[test]
fn mysql_names_who_holds_up_a_change_of_a_table() {
    let profile = mysql_profile();
    let table = Table::new(&profile);
    let (holder, altering, viewer) = (open(&profile), open(&profile), open(&profile));
    let holder_id = number(&holder, "select connection_id()");
    let altering_id = number(&altering, "select connection_id()");
    exec(&holder, "begin");
    rows(&holder, &format!("select * from {}", table.name));
    let waiting = {
        let altering = altering.clone();
        let statement = format!("alter table {} add column extra int", table.name);
        thread::spawn(move || block_on(altering.execute_irreversible(None, &statement, 0)))
    };
    let blocked = wait_for(&viewer, altering_id, |session| {
        !session.blocked_by.is_empty()
    });
    assert_eq!(blocked.blocked_by, [holder_id]);
    exec(&holder, "rollback");
    waiting.join().unwrap().unwrap();
}

fn only_what_was_shown(profile: &ConnectionProfile, backend: &str, sleep: &str) {
    let (target, viewer) = (open(profile), open(profile));
    let id = number(&target, backend);

    let first = run_later(&target, format!("select {sleep}(30) as first_wait"));
    let shown = wait_for(&viewer, id, running("first_wait"));
    end(&viewer, &shown, SessionAction::Cancel).unwrap();
    let outcome = first.join().unwrap();
    if profile.engine == Engine::Postgres {
        let message = outcome.unwrap_err().to_string();
        assert!(message.contains("canceling statement"), "{message}");
    }

    thread::sleep(Duration::from_millis(1100));
    let second = run_later(&target, format!("select {sleep}(3) as second_wait"));
    wait_for(&viewer, id, running("second_wait"));
    assert_eq!(end(&viewer, &shown, SessionAction::Cancel), Err(changed()));
    second.join().unwrap().unwrap();

    let idle = wait_for(&viewer, id, |session| !session.busy);
    if profile.engine == Engine::Postgres {
        assert_eq!(end(&viewer, &idle, SessionAction::Cancel), Err(changed()));
    }

    let third = run_later(&target, format!("select {sleep}(3) as third_wait"));
    let shown = wait_for(&viewer, id, running("third_wait"));
    third.join().unwrap().unwrap();
    thread::sleep(Duration::from_millis(2100));
    let repeated = run_later(&target, format!("select {sleep}(3) as third_wait"));
    wait_for(&viewer, id, running("third_wait"));
    assert_eq!(end(&viewer, &shown, SessionAction::Cancel), Err(changed()));
    repeated.join().unwrap().unwrap();
}

#[test]
fn postgres_cancels_only_the_statement_that_was_shown() {
    only_what_was_shown(&postgres_profile(), "select pg_backend_pid()", "pg_sleep");
}

#[test]
fn mysql_cancels_only_the_statement_that_was_shown() {
    only_what_was_shown(&mysql_profile(), "select connection_id()", "sleep");
}

fn terminating(profile: &ConnectionProfile, backend: &str) {
    let table = Table::new(profile);
    let (target, viewer) = (open(profile), open(profile));
    let id = number(&target, backend);
    exec(&target, "begin");
    exec(
        &target,
        &format!("update {} set note = 'lost' where id = 1", table.name),
    );
    let shown = wait_for(&viewer, id, |session| !session.busy);

    let stranger = ServerSession {
        opened: Some("0".into()),
        ..shown.clone()
    };
    assert_eq!(
        end(&viewer, &stranger, SessionAction::Terminate),
        Err(changed())
    );

    let careful = open(&ConnectionProfile {
        read_only: true,
        ..profile.clone()
    });
    for action in [SessionAction::Cancel, SessionAction::Terminate] {
        assert_eq!(end(&careful, &shown, action), Err(Error::ReadOnly));
    }
    let own = listed(&viewer).sessions.into_iter().find(|s| s.own);
    assert_eq!(
        end(&viewer, &own.unwrap(), SessionAction::Terminate),
        Err(Error::Refused(Refusal::OwnSession))
    );
    wait_for(&viewer, id, |_| true);

    end(&viewer, &shown, SessionAction::Terminate).unwrap();
    let started = Instant::now();
    while listed(&viewer).sessions.iter().any(|s| s.id == id) {
        assert!(started.elapsed() < PATIENCE);
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(
        end(&viewer, &shown, SessionAction::Terminate),
        Err(changed())
    );
    let note = rows(&viewer, &format!("select note from {}", table.name));
    assert_eq!(texts(&note, 0), ["a"]);
}

#[test]
fn postgres_terminates_the_chosen_session_and_no_other() {
    terminating(&postgres_profile(), "select pg_backend_pid()");
}

#[test]
fn mysql_terminates_the_chosen_session_and_no_other() {
    terminating(&mysql_profile(), "select connection_id()");
}

#[test]
fn postgres_says_when_other_sessions_statements_are_hidden() {
    let admin = open(&postgres_profile());
    let role = format!("onlooker_{}", ConnectionId::new().0.simple());
    exec(
        &admin,
        &format!("create role {role} login password 'raica'"),
    );
    let outcome = {
        let onlooker = open(&ConnectionProfile {
            user: role.clone(),
            ..postgres_profile()
        });
        let admin_id = number(&admin, "select pg_backend_pid()");
        let seen = listed(&onlooker);
        let other = seen.sessions.iter().find(|s| s.id == admin_id).cloned();
        (seen.others_hidden, other)
    };
    exec(&admin, &format!("drop role {role}"));
    let (hidden, other) = outcome;
    assert!(hidden);
    assert!(other.is_some_and(|s| !s.own && s.blocked_by.is_empty()));
}

#[test]
fn mysql_says_when_it_shows_only_your_own_sessions() {
    let admin = open(&mysql_profile());
    let user = format!(
        "onlooker_{}",
        &ConnectionId::new().0.simple().to_string()[..12]
    );
    block_on(admin.execute_irreversible(
        None,
        &format!("create user '{user}'@'%' identified by 'raica'"),
        0,
    ))
    .unwrap();
    block_on(admin.execute_irreversible(
        None,
        &format!("grant select on raica.* to '{user}'@'%'"),
        0,
    ))
    .unwrap();
    let outcome = {
        let onlooker = connect(
            &ConnectionProfile {
                user: user.clone(),
                ..mysql_profile()
            },
            PASSWORD,
        );
        onlooker.and_then(|onlooker| block_on(onlooker.server_sessions()))
    };
    block_on(admin.execute_irreversible(None, &format!("drop user '{user}'@'%'"), 0)).unwrap();
    let seen = outcome.unwrap();
    assert!(seen.others_hidden);
    assert!(seen.blockers_unknown.is_some());
    assert!(seen.sessions.iter().all(|session| session.user == user));
}
