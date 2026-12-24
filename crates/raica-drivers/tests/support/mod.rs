#![allow(dead_code)]

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub use futures_executor::block_on;
use raica_domain::{
    Cell, Column, CommitMode, ConnectionProfile, ConstraintKind, Environment, Error, ErrorAt,
    Outcome, PageRequest, Refusal, Result, ResultSet, RowChange, RowSink, SchemaObject, Session,
    Sort, TableKind, TableRef, TransactionState,
};
use raica_drivers::registry;

type Lines = Arc<Mutex<Vec<(TcpStream, Arc<AtomicBool>)>>>;
type Fault = Arc<Mutex<Option<String>>>;

pub struct Relay {
    pub port: u16,
    lines: Lines,
    fault: Fault,
}

impl Relay {
    pub fn to(server: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let lines: Lines = Arc::default();
        let fault: Fault = Arc::default();
        let accepted = lines.clone();
        let armed = fault.clone();
        thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let upstream = TcpStream::connect(("127.0.0.1", server)).unwrap();
                let silent = Arc::new(AtomicBool::new(false));
                accepted
                    .lock()
                    .unwrap()
                    .push((upstream.try_clone().unwrap(), silent.clone()));
                forward(
                    client.try_clone().unwrap(),
                    upstream.try_clone().unwrap(),
                    silent.clone(),
                    Some(armed.clone()),
                );
                forward(upstream, client, silent, None);
            }
        });
        Self { port, lines, fault }
    }

    pub fn go_silent(&self) {
        for (upstream, silent) in self.lines.lock().unwrap().drain(..) {
            silent.store(true, Ordering::SeqCst);
            upstream.shutdown(Shutdown::Both).ok();
        }
    }

    pub fn fail_once(&self, statement: &str) {
        *self.fault.lock().unwrap() = Some(statement.to_string());
    }

    pub fn has_failed_it(&self) -> bool {
        self.fault.lock().unwrap().is_none()
    }
}

fn spoil(sent: &mut [u8], fault: &Fault) {
    let mut armed = fault.lock().unwrap();
    let Some(statement) = armed.as_deref().map(str::as_bytes) else {
        return;
    };
    let found = sent
        .windows(statement.len())
        .position(|window| window == statement);
    if let Some(start) = found {
        sent[start] = b'_';
        *armed = None;
    }
}

fn forward(mut from: TcpStream, mut to: TcpStream, silent: Arc<AtomicBool>, fault: Option<Fault>) {
    thread::spawn(move || {
        let mut buffer = [0; 8192];
        loop {
            let read = from.read(&mut buffer).unwrap_or(0);
            let muted = silent.load(Ordering::SeqCst);
            if read == 0 {
                if !muted {
                    to.shutdown(Shutdown::Both).ok();
                }
                break;
            }
            if let Some(fault) = &fault {
                spoil(&mut buffer[..read], fault);
            }
            if !muted && to.write_all(&buffer[..read]).is_err() {
                break;
            }
        }
    });
}

pub fn connect(profile: &ConnectionProfile, password: Option<&str>) -> Result<Arc<dyn Session>> {
    let driver = registry().driver(profile.engine).expect("driver");
    block_on(driver.connect(profile, password))
}

pub fn exec(session: &Arc<dyn Session>, statement: &str) -> Outcome {
    block_on(session.execute(None, statement, 1000))
        .unwrap_or_else(|error| panic!("{statement}: {error}"))
        .outcome
}

pub fn rows(session: &Arc<dyn Session>, statement: &str) -> ResultSet {
    match exec(session, statement) {
        Outcome::Rows(result) => result,
        outcome => panic!("{statement}: {outcome:?}"),
    }
}

pub fn texts(result: &ResultSet, column: usize) -> Vec<String> {
    result
        .rows
        .iter()
        .map(|row| row[column].as_text().unwrap_or("NULL").to_string())
        .collect()
}

fn values(pairs: &[(&str, &str)]) -> Vec<(String, Cell)> {
    pairs
        .iter()
        .map(|(column, value)| (column.to_string(), Cell::text(*value)))
        .collect()
}

pub fn table(schema: &str, name: &str) -> TableRef {
    TableRef {
        schema: schema.into(),
        name: name.into(),
    }
}

pub fn catalog(session: &Arc<dyn Session>, schema: &str) {
    assert!(
        block_on(session.schemas())
            .unwrap()
            .contains(&schema.to_string())
    );
    let tables = block_on(session.tables(schema)).unwrap();
    let found: Vec<(&str, TableKind)> = tables
        .iter()
        .map(|summary| (summary.table.name.as_str(), summary.kind))
        .collect();
    assert_eq!(
        found,
        [
            ("child", TableKind::Table),
            ("parent", TableKind::Table),
            ("parent_view", TableKind::View)
        ]
    );
    let child = block_on(session.structure(&table(schema, "child"))).unwrap();
    let names: Vec<&str> = child.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["id", "parent_id", "label"]);
    assert_eq!(child.primary_key(), ["id"]);
    assert!(!child.columns[0].nullable);
    assert!(child.columns[1].nullable);
    assert!(!child.columns[2].nullable);
    assert!(
        child.columns[2]
            .default
            .as_deref()
            .unwrap()
            .contains("none")
    );
    assert!(
        child
            .indexes
            .iter()
            .any(|index| index.primary && index.columns == ["id"])
    );
    assert!(child.indexes.iter().any(|index| {
        index.name == "child_label_idx" && !index.primary && index.columns == ["label"]
    }));
    assert_eq!(child.foreign_keys.len(), 1);
    let key = &child.foreign_keys[0];
    assert_eq!(key.columns, ["parent_id"]);
    assert_eq!(key.referenced, table(schema, "parent"));
    assert_eq!(key.referenced_columns, ["id"]);
    assert!(child.ddl.unwrap().to_lowercase().contains("child"));
    let view = block_on(session.structure(&table(schema, "parent_view"))).unwrap();
    assert_eq!(view.columns.len(), 2);
    assert!(view.ddl.unwrap().to_uppercase().contains("VIEW"));
    assert!(block_on(session.structure(&table(schema, "missing"))).is_err());
}

pub fn seed(session: &Arc<dyn Session>, schema: &str, count: usize) {
    let tuples: Vec<String> = (1..=count)
        .map(|n| format!("({n}, 'name {n:03}')"))
        .collect();
    let outcome = exec(
        session,
        &format!(
            "insert into {schema}.parent (id, name) values {}",
            tuples.join(", ")
        ),
    );
    assert_eq!(outcome, Outcome::Affected(count as u64));
}

pub fn truncation(session: &Arc<dyn Session>, schema: &str) {
    seed(session, schema, 50);
    let query = format!("select id, name from {schema}.parent order by id; -- trailing");
    let run = |max| match block_on(session.execute(None, &query, max))
        .unwrap()
        .outcome
    {
        Outcome::Rows(result) => result,
        outcome => panic!("{outcome:?}"),
    };
    let cut = run(10);
    assert_eq!((cut.rows.len(), cut.truncated), (10, true));
    assert_eq!(cut.rows[9][0], Cell::text("10"));
    let exact = run(50);
    assert_eq!((exact.rows.len(), exact.truncated), (50, false));
    let none = rows(
        session,
        &format!("select id, name from {schema}.parent where id < 0"),
    );
    assert_eq!(none.rows.len(), 0);
    assert_eq!(none.columns.len(), 2);
    assert_eq!(none.columns[0].name, "id");
}

pub fn paging(session: &Arc<dyn Session>, schema: &str) {
    seed(session, schema, 30);
    let mut request = PageRequest {
        table: table(schema, "parent"),
        filter: Some("id <= 25 and name like 'name%' -- note".into()),
        sort: vec![Sort {
            column: "id".into(),
            descending: true,
        }],
        offset: 5,
        limit: 10,
    };
    let page = block_on(session.fetch_page(&request)).unwrap();
    assert_eq!(page.rows.len(), 10);
    assert!(page.truncated);
    assert_eq!(page.rows[0][0], Cell::text("20"));
    assert_eq!(page.rows[9][0], Cell::text("11"));
    request.offset = 20;
    let last = block_on(session.fetch_page(&request)).unwrap();
    assert_eq!((last.rows.len(), last.truncated), (5, false));
    request.filter = Some(format!("1 = 1); delete from {schema}.parent; select (1"));
    assert!(block_on(session.fetch_page(&request)).is_err());
    request.filter = None;
    request.offset = 0;
    assert_eq!(
        block_on(session.fetch_page(&request)).unwrap().rows.len(),
        10
    );
    request.filter = Some("no_such_column = 1".into());
    let error = block_on(session.fetch_page(&request)).unwrap_err();
    assert!(error.to_string().contains("no_such_column"), "{error}");
}

pub fn apply(session: &Arc<dyn Session>, schema: &str) {
    seed(session, schema, 3);
    let parent = table(schema, "parent");
    let tricky = "O'Brien \\ \"x\"; -- ünï\n2";
    let changes = [
        RowChange::Update {
            key: values(&[("id", "1")]),
            values: values(&[("name", tricky)]),
        },
        RowChange::Insert {
            values: values(&[("id", "4"), ("name", "four")]),
        },
        RowChange::Delete {
            key: values(&[("id", "2")]),
        },
    ];
    assert_eq!(block_on(session.apply(&parent, &changes)).unwrap(), 3);
    let after = rows(
        session,
        &format!("select id, name from {schema}.parent order by id"),
    );
    assert_eq!(texts(&after, 0), ["1", "3", "4"]);
    assert_eq!(texts(&after, 1), [tricky, "name 003", "four"]);
    let unchanged = [RowChange::Update {
        key: values(&[("id", "3")]),
        values: values(&[("name", "name 003")]),
    }];
    assert_eq!(block_on(session.apply(&parent, &unchanged)).unwrap(), 1);

    let good = RowChange::Update {
        key: values(&[("id", "3")]),
        values: values(&[("name", "changed")]),
    };
    let missing = RowChange::Delete {
        key: values(&[("id", "99")]),
    };
    let ambiguous = RowChange::Update {
        key: vec![("name".to_string(), Cell::Null)],
        values: values(&[("name", "x")]),
    };
    let keyless = RowChange::Delete { key: Vec::new() };
    for bad in [missing, ambiguous, keyless] {
        let error = block_on(session.apply(&parent, &[good.clone(), bad])).unwrap_err();
        assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    }
    let duplicate = RowChange::Insert {
        values: values(&[("id", "4"), ("name", "dup")]),
    };
    let error = block_on(session.apply(&parent, &[good.clone(), duplicate])).unwrap_err();
    assert!(matches!(error, Error::Query(_)), "{error:?}");
    let two = rows(
        session,
        &format!("select name from {schema}.parent where id = 3"),
    );
    assert_eq!(texts(&two, 0), ["name 003"]);

    exec(
        session,
        &format!("update {schema}.parent set name = 'same' where id > 0"),
    );
    let wide = RowChange::Delete {
        key: values(&[("name", "same")]),
    };
    let error = block_on(session.apply(&parent, &[wide])).unwrap_err();
    assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    assert_eq!(
        rows(session, &format!("select id from {schema}.parent"))
            .rows
            .len(),
        3
    );
}

pub fn read_only(
    profile: &ConnectionProfile,
    password: Option<&str>,
    schema: &str,
    bypasses: &[&str],
) {
    let writer = connect(profile, password).unwrap();
    seed(&writer, schema, 2);
    let session = connect(
        &ConnectionProfile {
            read_only: true,
            ..profile.clone()
        },
        password,
    )
    .unwrap();
    let count = format!("select id from {schema}.parent");
    assert_eq!(rows(&session, &count).rows.len(), 2);
    let insert = format!("insert into {schema}.parent (id, name) values (9, 'x')");
    for statement in [insert.as_str()].iter().chain(bypasses) {
        let error = block_on(session.execute(None, statement, 10)).unwrap_err();
        assert_eq!(error, Error::ReadOnly, "{statement}");
    }
    let change = RowChange::Delete {
        key: values(&[("id", "1")]),
    };
    let error = block_on(session.apply(&table(schema, "parent"), &[change])).unwrap_err();
    assert_eq!(error, Error::ReadOnly);
    assert_eq!(rows(&session, &count).rows.len(), 2);

    block_on(session.set_read_only(false)).unwrap();
    assert!(!session.state().read_only);
    assert_eq!(exec(&session, &insert), Outcome::Affected(1));
    block_on(session.set_read_only(true)).unwrap();
    assert!(session.state().read_only);
    for statement in bypasses {
        let error = block_on(session.execute(None, statement, 10)).unwrap_err();
        assert_eq!(error, Error::ReadOnly, "{statement}");
    }
    assert_eq!(rows(&session, &count).rows.len(), 3);
}

pub fn errors(session: &Arc<dyn Session>) {
    let error =
        block_on(session.execute(None, "select * from definitely_missing_table", 10)).unwrap_err();
    assert!(
        matches!(error, Error::Query(_) | Error::QueryAt { .. }),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("definitely_missing_table"),
        "{error}"
    );
    assert!(block_on(session.execute(None, "selec 1", 10)).is_err());
    assert_eq!(texts(&rows(session, "select 1"), 0), ["1"]);
}

pub fn cancel_without_followup(session: &Arc<dyn Session>, slow: &str) {
    interrupt(session, slow, Duration::from_millis(400));
}

fn interrupt(session: &Arc<dyn Session>, slow: &str, delay: Duration) {
    let running = session.clone();
    let statement = slow.to_string();
    let started = Instant::now();
    let worker = thread::spawn(move || block_on(running.execute(None, &statement, 10)));
    thread::sleep(delay);
    block_on(session.cancel()).unwrap();
    let error = worker.join().unwrap().unwrap_err();
    assert_eq!(error, Error::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
}

pub fn cancel(session: &Arc<dyn Session>, slow: &str, delay: Duration) {
    interrupt(session, slow, delay);
    assert_eq!(texts(&rows(session, "select 1"), 0), ["1"]);
    block_on(session.cancel()).unwrap();
    assert_eq!(texts(&rows(session, "select 2"), 0), ["2"]);
}

fn visible(observer: &Arc<dyn Session>, schema: &str) -> Vec<String> {
    let result = rows(
        observer,
        &format!("select name from {schema}.parent order by id"),
    );
    texts(&result, 0)
}

fn rename(id: &str, name: &str) -> RowChange {
    RowChange::Update {
        key: values(&[("id", id)]),
        values: values(&[("name", name)]),
    }
}

fn open(writes: u32) -> TransactionState {
    TransactionState::Open { writes }
}

pub fn manual_commit(
    profile: &ConnectionProfile,
    password: Option<&str>,
    session: &Arc<dyn Session>,
    schema: &str,
) {
    seed(session, schema, 2);
    let observer = connect(profile, password).unwrap();
    assert_eq!(session.state().commit_mode, CommitMode::Auto);
    block_on(session.commit()).unwrap();
    block_on(session.rollback()).unwrap();
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    assert_eq!(session.state().commit_mode, CommitMode::Manual);
    assert_eq!(session.state().transaction, TransactionState::Idle);

    let update = format!("update {schema}.parent set name = 'mine' where id = 1");
    assert_eq!(exec(session, &update), Outcome::Affected(1));
    assert_eq!(session.state().transaction, open(1));
    assert_eq!(visible(session, schema), ["mine", "name 002"]);
    assert_eq!(visible(&observer, schema), ["name 001", "name 002"]);
    assert_eq!(session.state().transaction, open(1));
    let refused = block_on(session.set_commit_mode(CommitMode::Auto)).unwrap_err();
    assert_eq!(refused, Error::Refused(Refusal::OpenTransaction));
    let refused = block_on(session.set_read_only(true)).unwrap_err();
    assert_eq!(refused, Error::Refused(Refusal::OpenTransaction));
    block_on(session.rollback()).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(visible(session, schema), ["name 001", "name 002"]);
    block_on(session.commit()).unwrap();

    exec(session, &update);
    exec(
        session,
        &format!(
            "delete from {schema}.parent where id = 2; insert into {schema}.parent values (3, 'c')"
        ),
    );
    assert_eq!(session.state().transaction, open(3));
    block_on(session.commit()).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(visible(&observer, schema), ["mine", "c"]);

    exec(session, &format!("select name from {schema}.parent"));
    assert_eq!(session.state().transaction.pending_writes(), 0);
    block_on(session.set_commit_mode(CommitMode::Auto)).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(session.state().commit_mode, CommitMode::Auto);

    exec(session, "begin");
    assert_eq!(session.state().transaction, open(0));
    exec(session, &update.replace("'mine'", "'typed'"));
    assert_eq!(session.state().transaction, open(1));
    exec(session, "commit");
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(visible(&observer, schema), ["typed", "c"]);
}

pub fn manual_apply(
    profile: &ConnectionProfile,
    password: Option<&str>,
    session: &Arc<dyn Session>,
    schema: &str,
) {
    seed(session, schema, 3);
    let observer = connect(profile, password).unwrap();
    let parent = table(schema, "parent");
    let original = ["name 001", "name 002", "name 003"];
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();

    let bad = [rename("1", "a"), rename("99", "b")];
    let error = block_on(session.apply(&parent, &bad)).unwrap_err();
    assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(visible(session, schema), original);

    assert_eq!(
        block_on(session.apply(&parent, &[rename("1", "first")])).unwrap(),
        1
    );
    assert_eq!(session.state().transaction, open(1));
    assert_eq!(visible(&observer, schema), original);
    let error = block_on(session.apply(&parent, &bad)).unwrap_err();
    assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    let duplicate = RowChange::Insert {
        values: values(&[("id", "2"), ("name", "dup")]),
    };
    let error = block_on(session.apply(&parent, &[rename("3", "z"), duplicate])).unwrap_err();
    assert!(matches!(error, Error::Query(_)), "{error:?}");
    assert_eq!(session.state().transaction, open(1));
    assert_eq!(visible(session, schema), ["first", "name 002", "name 003"]);
    block_on(session.commit()).unwrap();
    assert_eq!(
        visible(&observer, schema),
        ["first", "name 002", "name 003"]
    );

    block_on(session.set_commit_mode(CommitMode::Auto)).unwrap();
    exec(session, "begin");
    assert_eq!(
        block_on(session.apply(&parent, &[rename("2", "second")])).unwrap(),
        1
    );
    assert_eq!(session.state().transaction, open(1));
    assert_eq!(
        visible(&observer, schema),
        ["first", "name 002", "name 003"]
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(visible(session, schema), ["first", "name 002", "name 003"]);
}

pub fn lost_work(
    profile: &ConnectionProfile,
    password: Option<&str>,
    session: &Arc<dyn Session>,
    schema: &str,
    identify: &str,
    end_own: &str,
    kill: impl Fn(&Arc<dyn Session>, &str),
) {
    seed(session, schema, 2);
    let killer = connect(profile, password).unwrap();
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    let update = format!("update {schema}.parent set name = 'gone' where id = 1");
    let parent = table(schema, "parent");

    let drop_connection = || {
        let id = texts(&rows(session, identify), 0).remove(0);
        kill(&killer, &id);
        thread::sleep(Duration::from_millis(300));
    };
    let lost = Error::Refused(Refusal::TransactionLost(1));

    exec(session, &update);
    drop_connection();
    assert_eq!(block_on(session.commit()).unwrap_err(), lost);
    assert_eq!(
        session.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    assert_eq!(
        block_on(session.execute(None, &update, 10)).unwrap_err(),
        lost
    );
    assert_eq!(
        block_on(session.apply(&parent, &[rename("2", "x")])).unwrap_err(),
        lost
    );
    assert_eq!(
        block_on(session.set_commit_mode(CommitMode::Auto)).unwrap_err(),
        lost
    );
    assert!(block_on(session.schemas()).is_ok());
    assert_eq!(
        session.state().transaction,
        TransactionState::Lost { writes: 1 }
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(session.state().commit_mode, CommitMode::Manual);
    assert_eq!(visible(&killer, schema), ["name 001", "name 002"]);

    exec(session, &update);
    drop_connection();
    assert_eq!(
        block_on(session.execute(None, &update, 10)).unwrap_err(),
        lost
    );
    assert_eq!(visible(&killer, schema), ["name 001", "name 002"]);
    block_on(session.rollback()).unwrap();

    exec(session, &update);
    assert_eq!(
        block_on(session.execute(None, end_own, 10)).unwrap_err(),
        lost
    );
    assert_eq!(visible(&killer, schema), ["name 001", "name 002"]);
    block_on(session.rollback()).unwrap();

    exec(session, &update);
    assert_eq!(session.state().transaction, open(1));
    block_on(session.commit()).unwrap();
    assert_eq!(visible(&killer, schema), ["gone", "name 002"]);
}

pub fn production_defaults(profile: &ConnectionProfile, password: Option<&str>) {
    let production = ConnectionProfile {
        environment: Environment::Prod,
        ..profile.clone()
    };
    let session = connect(&production, password).unwrap();
    assert_eq!(session.state().commit_mode, CommitMode::Safe);
    assert_eq!(session.state().transaction, TransactionState::Idle);
}

pub fn counting(session: &Arc<dyn Session>, schema: &str, slow: &str) {
    seed(session, schema, 30);
    let mut request = PageRequest {
        table: table(schema, "parent"),
        filter: Some("id > 10 -- note".into()),
        sort: vec![Sort {
            column: "id".into(),
            descending: true,
        }],
        offset: 25,
        limit: 1,
    };
    assert_eq!(block_on(session.count_rows(&request)).unwrap(), 20);
    request.filter = None;
    assert_eq!(block_on(session.count_rows(&request)).unwrap(), 30);
    request.filter = Some(format!("1 = 1); delete from {schema}.parent; select (1"));
    assert_eq!(
        block_on(session.count_rows(&request)).unwrap_err(),
        Error::Refused(Refusal::UnsafeFilter)
    );

    request.filter = Some(slow.to_string());
    let running = session.clone();
    let slow_request = request.clone();
    let started = Instant::now();
    let worker = thread::spawn(move || block_on(running.count_rows(&slow_request)));
    thread::sleep(Duration::from_millis(400));
    block_on(session.cancel()).unwrap();
    assert_eq!(worker.join().unwrap().unwrap_err(), Error::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(8));
    request.filter = None;
    assert_eq!(block_on(session.count_rows(&request)).unwrap(), 30);
}

pub fn references(session: &Arc<dyn Session>, schema: &str) {
    let parent = block_on(session.structure(&table(schema, "parent"))).unwrap();
    assert_eq!(parent.references.len(), 1, "{:?}", parent.references);
    let reference = &parent.references[0];
    assert_eq!(reference.table, table(schema, "child"));
    assert_eq!(reference.key.columns, ["parent_id"]);
    assert_eq!(reference.key.referenced, table(schema, "parent"));
    assert_eq!(reference.key.referenced_columns, ["id"]);
    let child = block_on(session.structure(&table(schema, "child"))).unwrap();
    assert!(child.references.is_empty());
    assert!(
        child
            .constraints
            .iter()
            .any(|constraint| constraint.kind == ConstraintKind::PrimaryKey
                && constraint.columns == ["id"])
    );
}

#[derive(Default)]
pub struct Poured {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

#[derive(Clone, Default)]
pub struct Collector {
    pub poured: Arc<Mutex<Poured>>,
    pub stop_after: Option<usize>,
}

impl RowSink for Collector {
    fn row(&mut self, _columns: &[Column], cells: Vec<Cell>) -> Result<()> {
        let mut poured = self.poured.lock().unwrap();
        if Some(poured.rows.len()) == self.stop_after {
            return Err(Error::Cancelled);
        }
        poured.rows.push(cells);
        Ok(())
    }

    fn finish(&mut self, columns: &[Column]) -> Result<()> {
        self.poured.lock().unwrap().columns =
            columns.iter().map(|column| column.name.clone()).collect();
        Ok(())
    }
}

pub fn stream(session: &Arc<dyn Session>, statement: &str) -> Result<Poured> {
    let collector = Collector::default();
    block_on(session.stream(None, statement, Box::new(collector.clone())))?;
    Ok(std::mem::take(&mut *collector.poured.lock().unwrap()))
}

pub fn streaming(session: &Arc<dyn Session>, schema: &str) {
    seed(session, schema, 700);
    exec(
        session,
        &format!(
            "insert into {schema}.parent select id + 700, name from {schema}.parent order by id"
        ),
    );
    exec(
        session,
        &format!(
            "insert into {schema}.parent select id + 1400, name from {schema}.parent order by id"
        ),
    );
    let query = format!("select id, name from {schema}.parent order by id; -- all");
    let all = stream(session, &query).unwrap();
    assert_eq!(all.columns, ["id", "name"]);
    assert_eq!(all.rows.len(), 2800);
    assert_eq!(all.rows[0][0], Cell::text("1"));
    assert_eq!(all.rows[2799][0], Cell::text("2800"));

    let none = stream(
        session,
        &format!("select id, name from {schema}.parent where id < 0"),
    )
    .unwrap();
    assert_eq!((none.columns.len(), none.rows.len()), (2, 0));

    for write in [
        format!("delete from {schema}.parent"),
        format!("update {schema}.parent set name = 'x' where id = 1"),
        format!("select 1; delete from {schema}.parent"),
    ] {
        assert_eq!(
            stream(session, &write).err(),
            Some(Error::Refused(Refusal::NotExportable)),
            "{write}"
        );
    }
    assert_eq!(rows(session, &query).rows.len(), 1000);

    let stopped = Collector {
        stop_after: Some(1500),
        ..Default::default()
    };
    let error = block_on(session.stream(None, &query, Box::new(stopped))).unwrap_err();
    assert_eq!(error, Error::Cancelled);
    assert_eq!(texts(&rows(session, "select 1"), 0), ["1"]);

    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(
        session,
        &format!("delete from {schema}.parent where id > 2"),
    );
    assert_eq!(stream(session, &query).unwrap().rows.len(), 2);
    assert!(stream(session, "select * from definitely_missing_table").is_err());
    assert_eq!(
        session.state().transaction,
        TransactionState::Open { writes: 1 }
    );
    exec(
        session,
        &format!("delete from {schema}.parent where id = 2"),
    );
    assert_eq!(stream(session, &query).unwrap().rows.len(), 1);
    block_on(session.rollback()).unwrap();
    block_on(session.set_commit_mode(CommitMode::Auto)).unwrap();
}

pub fn failed_at(session: &Arc<dyn Session>, statement: &str) -> Option<ErrorAt> {
    match block_on(session.execute(None, statement, 10)) {
        Err(Error::QueryAt { at, .. }) => Some(at),
        _ => None,
    }
}

pub fn objects(session: &Arc<dyn Session>, schema: &str) -> Vec<SchemaObject> {
    block_on(session.objects(schema)).unwrap()
}

pub fn definition(session: &Arc<dyn Session>, objects: &[SchemaObject], name: &str) -> String {
    let object = objects.iter().find(|object| object.name == name).unwrap();
    block_on(session.definition(object)).unwrap().unwrap()
}
