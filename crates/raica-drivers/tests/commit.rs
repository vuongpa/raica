mod support;

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use raica_domain::{
    CommitMode, ConnectionId, ConnectionProfile, Engine, Error, PageRequest, Refusal, RowChange,
    Session, SslMode, TransactionState, Verdict, Work, sql::Dialect,
};
use support::*;

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

const HOLD: Duration = Duration::from_secs(20);
const PATIENCE: Duration = Duration::from_secs(20);
const SERVERS: [Engine; 2] = [Engine::Postgres, Engine::Mysql];

struct Bench {
    engine: Engine,
    profile: ConnectionProfile,
    password: Option<&'static str>,
    schema: String,
    plain: Arc<dyn Session>,
    file: Option<PathBuf>,
}

impl Bench {
    fn new(engine: Engine) -> Self {
        let id = ConnectionId::new().0.simple().to_string();
        let mut schema = format!("commit_{id}");
        let mut file = None;
        let (profile, password) = match engine.dialect() {
            Dialect::Sqlite => {
                let path = std::env::temp_dir().join(format!("raica-{id}.db"));
                fs::File::create(&path).unwrap();
                let profile = ConnectionProfile {
                    engine,
                    database: path.display().to_string(),
                    ..Default::default()
                };
                schema = "main".into();
                file = Some(path);
                (profile, None)
            }
            _ => {
                let (port, user) = match engine.dialect() {
                    Dialect::Mysql => (53306, "root"),
                    _ => (55433, "postgres"),
                };
                let profile = ConnectionProfile {
                    engine,
                    host: "127.0.0.1".into(),
                    port: Some(port),
                    user: user.into(),
                    database: "raica".into(),
                    ..Default::default()
                };
                (profile, Some("raica"))
            }
        };
        let plain = connect(&profile, password).unwrap();
        match engine.dialect() {
            Dialect::Postgres => {
                exec(&plain, &format!("create schema {schema}"));
            }
            Dialect::Mysql => {
                exec(&plain, &format!("create database {schema}"));
            }
            Dialect::Sqlite => {}
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        }
        let bench = Self {
            engine,
            profile,
            password,
            schema,
            plain,
            file,
        };
        bench.setup("create table {s}.t (id int primary key, n int not null)");
        let rows: Vec<String> = (1..=100).map(|id| format!("({id}, 0)")).collect();
        bench.setup(&format!("insert into {{s}}.t values {}", rows.join(", ")));
        bench
    }

    fn sql(&self, template: &str) -> String {
        template.replace("{s}", &self.schema)
    }

    fn setup(&self, template: &str) {
        exec(&self.plain, &self.sql(template));
    }

    fn session(&self) -> Arc<dyn Session> {
        connect(&self.profile, self.password).unwrap()
    }

    fn manual(&self) -> Arc<dyn Session> {
        manual(self.session())
    }

    fn through(&self, relay: &Relay) -> Arc<dyn Session> {
        let profile = ConnectionProfile {
            port: Some(relay.port),
            ssl: SslMode::Disable,
            ..self.profile.clone()
        };
        connect(&profile, self.password).unwrap()
    }

    fn relay(&self) -> Relay {
        Relay::to(self.profile.port.unwrap())
    }

    fn run(&self, session: &Arc<dyn Session>, template: &str) -> Result<(), Error> {
        block_on(session.execute(None, &self.sql(template), 100)).map(drop)
    }

    fn done(&self, session: &Arc<dyn Session>, template: &str) {
        exec(session, &self.sql(template));
    }

    fn set(&self, session: &Arc<dyn Session>, id: u32, n: u32) {
        self.done(
            session,
            &format!("update {{s}}.t set n = {n} where id = {id}"),
        );
    }

    fn n(&self, id: u32) -> String {
        let sql = self.sql(&format!("select n from {{s}}.t where id = {id}"));
        texts(&rows(&self.plain, &sql), 0).remove(0)
    }

    fn row(&self, id: u32, n: u32) -> RowChange {
        RowChange::Update {
            key: vec![("id".to_string(), raica_domain::Cell::text(id.to_string()))],
            values: vec![("n".to_string(), raica_domain::Cell::text(n.to_string()))],
        }
    }

    fn page(&self, id: u32) -> PageRequest {
        PageRequest {
            table: table(&self.schema, "t"),
            filter: Some(format!("id = {id}")),
            sort: Vec::new(),
            offset: 0,
            limit: 10,
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let statement = match self.engine.dialect() {
            Dialect::Postgres => Some(format!("drop schema {} cascade", self.schema)),
            Dialect::Mysql => Some(format!("drop database {}", self.schema)),
            Dialect::Sqlite => None,
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => unreachable!(),
        };
        if let Some(statement) = statement {
            let _ = block_on(self.plain.execute_irreversible(None, &statement, 1));
        }
        if let Some(file) = &self.file {
            let _ = fs::remove_file(file);
        }
    }
}

fn manual(session: Arc<dyn Session>) -> Arc<dyn Session> {
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    session
}

fn commit(session: &Arc<dyn Session>) -> Result<(), Error> {
    block_on(session.commit())
}

fn rollback(session: &Arc<dyn Session>) {
    block_on(session.rollback()).unwrap();
}

fn lost(outcome: &Result<(), Error>) -> bool {
    matches!(outcome, Err(Error::Refused(Refusal::TransactionLost(_))))
}

fn given_up(bench: &Bench, relay: &Relay, session: &Arc<dyn Session>) {
    bench.set(session, 1, 1);
    relay.fail_once("SELECT current_schema()");
    let _ = bench.run(session, "set application_name = 'late stop'");
    assert!(relay.has_failed_it());
}

#[test]
fn commit_is_refused_after_a_late_stop_hits_the_schema_read_that_follows_a_set() {
    let bench = Bench::new(Engine::Postgres);
    let relay = bench.relay();
    let session = manual(bench.through(&relay));
    given_up(&bench, &relay, &session);
    assert_eq!(
        commit(&session),
        Err(Error::Refused(Refusal::FailedTransaction))
    );
    assert!(matches!(
        session.state().transaction,
        TransactionState::Failed { .. }
    ));
    rollback(&session);
    assert_eq!(bench.n(1), "0");
    bench.set(&session, 1, 2);
    assert_eq!((commit(&session), bench.n(1)), (Ok(()), "2".into()));
}

#[test]
fn a_typed_commit_is_refused_when_postgres_has_given_up_the_transaction() {
    let bench = Bench::new(Engine::Postgres);
    for statement in [
        "commit",
        "end",
        "commit and chain",
        "prepare transaction 'raica_never'",
    ] {
        let relay = bench.relay();
        let session = manual(bench.through(&relay));
        given_up(&bench, &relay, &session);
        assert_eq!(
            bench.run(&session, statement),
            Err(Error::Refused(Refusal::FailedTransaction)),
            "{statement}"
        );
        bench.done(&session, "rollback");
        assert_eq!(bench.n(1), "0", "{statement}");
    }
}

#[test]
fn rollback_and_chain_still_recovers_a_failed_postgres_transaction() {
    let bench = Bench::new(Engine::Postgres);
    let relay = bench.relay();
    let session = manual(bench.through(&relay));
    given_up(&bench, &relay, &session);
    bench.done(&session, "rollback and chain");
    bench.set(&session, 1, 2);
    assert_eq!((commit(&session), bench.n(1)), (Ok(()), "2".into()));
}

fn deadlocked(bench: &Bench) -> Arc<dyn Session> {
    let session = bench.session();
    bench.done(
        &session,
        "set session transaction isolation level serializable",
    );
    let session = manual(session);
    bench.set(&session, 1, 1);
    bench.setup("create table {s}.weight (id int auto_increment primary key)");
    let heavier = bench.manual();
    bench.set(&heavier, 2, 7);
    let weight = vec!["()"; 100].join(", ");
    bench.done(
        &heavier,
        &format!("insert into {{s}}.weight () values {weight}"),
    );
    let waiter = heavier.clone();
    let statement = bench.sql("update {s}.t set n = 7 where id = 1");
    let blocked = thread::spawn(move || block_on(waiter.execute(None, &statement, 1)).map(drop));
    let waiting = bench.sql(
        "select count(*) from performance_schema.data_locks \
         where object_schema = '{s}' and lock_status = 'WAITING'",
    );
    let started = Instant::now();
    while texts(&rows(&bench.plain, &waiting), 0) == ["0"] {
        assert!(started.elapsed() < PATIENCE, "nothing is waiting");
        thread::sleep(Duration::from_millis(20));
    }
    let error = block_on(session.fetch_page(&bench.page(2))).unwrap_err();
    assert!(error.to_string().contains("Deadlock"), "{error}");
    assert_eq!(
        session.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    blocked.join().unwrap().unwrap();
    rollback(&heavier);
    session
}

#[test]
fn commit_is_refused_after_a_mysql_deadlock_on_a_read_rolled_the_transaction_back() {
    let bench = Bench::new(Engine::Mysql);
    let session = deadlocked(&bench);
    let outcome = commit(&session);
    assert!(lost(&outcome), "{outcome:?}");
    assert_eq!(bench.n(1), "0");
    rollback(&session);
    bench.set(&session, 1, 2);
    assert_eq!((commit(&session), bench.n(1)), (Ok(()), "2".into()));
}

#[test]
fn nothing_is_written_by_itself_after_a_mysql_deadlock_rolled_the_transaction_back() {
    let bench = Bench::new(Engine::Mysql);
    let session = deadlocked(&bench);
    let outcome = bench.run(&session, "update {s}.t set n = 9 where id = 3");
    assert!(lost(&outcome), "{outcome:?}");
    assert_eq!(bench.n(3), "0");
    assert!(block_on(session.apply(&table(&bench.schema, "t"), &[bench.row(3, 9)])).is_err());
    assert_eq!(bench.n(3), "0");
}

#[test]
fn a_mysql_lock_wait_timeout_keeps_the_edits_waiting_for_commit() {
    let bench = Bench::new(Engine::Mysql);
    let session = bench.session();
    bench.done(&session, "set session innodb_lock_wait_timeout = 1");
    let session = manual(session);
    bench.set(&session, 1, 1);
    let other = bench.manual();
    bench.set(&other, 2, 7);
    let error = bench
        .run(&session, "update {s}.t set n = 9 where id = 2")
        .unwrap_err();
    assert!(error.to_string().contains("Lock wait timeout"), "{error}");
    rollback(&other);
    assert_eq!((commit(&session), bench.n(1)), (Ok(()), "1".into()));
}

#[test]
fn commit_is_refused_after_a_mysql_procedure_ended_the_transaction() {
    let bench = Bench::new(Engine::Mysql);
    bench.setup("create procedure {s}.undo() begin rollback; end");
    bench.setup("create procedure {s}.restart() begin rollback; start transaction; end");
    for procedure in ["undo", "restart"] {
        let session = bench.manual();
        bench.set(&session, 1, 1);
        let _ = bench.run(&session, &format!("call {{s}}.{procedure}()"));
        let outcome = commit(&session);
        assert!(lost(&outcome), "{procedure}: {outcome:?}");
        assert_eq!(bench.n(1), "0", "{procedure}");
        rollback(&session);

        bench.set(&session, 1, 1);
        let _ = bench.run(&session, &format!("call {{s}}.{procedure}()"));
        let outcome = bench.run(&session, "commit");
        assert!(lost(&outcome), "typed after {procedure}: {outcome:?}");
        rollback(&session);
    }
}

#[test]
fn commit_after_savepoints_chains_and_typed_transactions_is_not_refused() {
    for engine in ENGINES {
        let bench = Bench::new(engine);
        let session = bench.manual();
        let say = |statement: &str| bench.done(&session, statement);
        bench.set(&session, 1, 1);
        say("savepoint mine");
        bench.set(&session, 2, 1);
        say("rollback to savepoint mine");
        say("release savepoint mine");
        assert_eq!(commit(&session), Ok(()), "{engine:?} savepoints");
        assert_eq!((bench.n(1), bench.n(2)), ("1".into(), "0".into()));

        bench.set(&session, 1, 2);
        say("commit");
        assert_eq!(bench.n(1), "2", "{engine:?} typed commit");

        if engine != Engine::Sqlite {
            bench.set(&session, 1, 3);
            say("commit and chain");
            bench.set(&session, 2, 3);
            say("rollback and chain");
            bench.set(&session, 3, 3);
            assert_eq!(commit(&session), Ok(()), "{engine:?} chains");
            assert_eq!(
                (bench.n(1), bench.n(2), bench.n(3)),
                ("3".into(), "0".into(), "3".into())
            );
        }

        say("select n from {s}.t where id = 1");
        if engine != Engine::Sqlite {
            say("begin");
        }
        bench.set(&session, 1, 4);
        assert_eq!(commit(&session), Ok(()), "{engine:?} typed begin");
        assert_eq!(bench.n(1), "4");

        let auto = bench.session();
        bench.done(&auto, "begin");
        bench.set(&auto, 1, 5);
        assert_eq!(commit(&auto), Ok(()), "{engine:?} begin in autocommit");
        assert_eq!(bench.n(1), "5");
        bench.done(&auto, "begin; update {s}.t set n = 6 where id = 1");
        bench.done(&auto, "commit");
        assert_eq!(bench.n(1), "6", "{engine:?} script then commit");

        if engine == Engine::Mysql {
            bench.done(&auto, "set autocommit = 0");
            bench.set(&auto, 1, 7);
            assert_eq!(
                auto.state().transaction,
                TransactionState::Open { writes: 1 }
            );
            assert_eq!(commit(&auto), Ok(()), "autocommit off");
            assert_eq!(bench.n(1), "7");
        }
    }
}

#[test]
fn a_mysql_transaction_mark_that_fails_once_does_not_cost_the_commit() {
    let bench = Bench::new(Engine::Mysql);
    let relay = bench.relay();
    let session = manual(bench.through(&relay));
    relay.fail_once("SAVEPOINT raica_open");
    bench.set(&session, 1, 1);
    assert!(relay.has_failed_it());
    assert_eq!((commit(&session), bench.n(1)), (Ok(()), "1".into()));
}

fn guard_of(engine: Engine) -> &'static str {
    match engine.dialect() {
        Dialect::Mysql => "RELEASE SAVEPOINT raica_open",
        _ => "SAVEPOINT raica_proof",
    }
}

#[test]
fn a_commit_whose_check_fails_is_not_reported_as_done() {
    for engine in SERVERS {
        let bench = Bench::new(engine);
        let relay = bench.relay();
        let session = manual(bench.through(&relay));
        bench.set(&session, 1, 1);
        relay.fail_once(guard_of(engine));
        let outcome = commit(&session);
        assert!(relay.has_failed_it(), "{engine:?} never checked");
        assert!(outcome.is_err(), "{engine:?}");
        assert_eq!(bench.n(1), "0", "{engine:?}");
        if engine == Engine::Mysql {
            assert_eq!(session.state().transaction.pending_writes(), 1);
            assert_eq!((commit(&session), bench.n(1)), (Ok(()), "1".into()));
        } else {
            assert_eq!(
                session.state().transaction,
                TransactionState::Failed { writes: 1 }
            );
        }
    }
}

#[test]
fn a_grid_save_whose_check_fails_writes_nothing() {
    for engine in SERVERS {
        let bench = Bench::new(engine);
        let relay = bench.relay();
        let session = bench.through(&relay);
        relay.fail_once(guard_of(engine));
        let outcome = block_on(session.apply(&table(&bench.schema, "t"), &[bench.row(1, 1)]));
        assert!(relay.has_failed_it(), "{engine:?} never checked");
        assert!(outcome.is_err(), "{engine:?}: {outcome:?}");
        assert_eq!(bench.n(1), "0", "{engine:?}");
        let again = block_on(session.apply(&table(&bench.schema, "t"), &[bench.row(1, 1)]));
        assert_eq!((again, bench.n(1)), (Ok(1), "1".into()), "{engine:?}");
    }
}

#[test]
fn a_safe_run_whose_check_fails_is_not_reported_as_committed() {
    for engine in SERVERS {
        let bench = Bench::new(engine);
        let relay = bench.relay();
        let session = bench.through(&relay);
        block_on(session.set_commit_mode(CommitMode::Safe)).unwrap();
        let script = vec![bench.sql("update {s}.t set n = 1 where id = 1")];
        let held = block_on(session.safe_run(None, Work::Script(script), 10, HOLD)).unwrap();
        relay.fail_once(guard_of(engine));
        held.decide(true);
        let verdict = block_on(held.verdict());
        assert!(relay.has_failed_it(), "{engine:?} never checked");
        assert!(
            !matches!(
                verdict,
                Ok(Verdict::Committed) | Err(Error::Refused(Refusal::CommitUnknown))
            ),
            "{engine:?}: {verdict:?}"
        );
        assert_eq!(bench.n(1), "0", "{engine:?}");
    }
}

#[test]
fn commit_is_refused_after_sqlite_rolls_the_transaction_back_by_itself() {
    let bench = Bench::new(Engine::Sqlite);
    bench.setup(
        "create trigger never before update on t when new.n = 99 \
         begin select raise(rollback, 'never'); end",
    );
    let session = bench.manual();
    bench.set(&session, 1, 1);
    bench
        .run(&session, "update t set n = 99 where id = 2")
        .unwrap_err();
    let outcome = commit(&session);
    assert!(lost(&outcome), "typed: {outcome:?}");
    rollback(&session);

    bench.set(&session, 1, 1);
    block_on(session.apply(&table("main", "t"), &[bench.row(2, 99)])).unwrap_err();
    let outcome = commit(&session);
    assert!(lost(&outcome), "grid: {outcome:?}");
    assert_eq!(bench.n(1), "0");
}
