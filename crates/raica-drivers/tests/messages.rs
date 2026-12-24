mod support;

use std::{sync::Arc, thread, time::Duration};

use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Failure, KEPT_MESSAGES, SafeRun, ServerMessages,
    Session, Severity, Work,
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");
const HOLD: Duration = Duration::from_secs(30);

fn profile(engine: Engine) -> ConnectionProfile {
    let (port, user) = match engine {
        Engine::Postgres => (55433, "postgres"),
        _ => (53306, "root"),
    };
    ConnectionProfile {
        engine,
        host: "127.0.0.1".into(),
        port: Some(port),
        user: user.into(),
        database: "raica".into(),
        ..Default::default()
    }
}

fn session(engine: Engine) -> Arc<dyn Session> {
    connect(&profile(engine), PASSWORD).unwrap()
}

fn said(session: &Arc<dyn Session>, statement: &str) -> ServerMessages {
    block_on(session.execute_reporting(None, statement, 100, false))
        .unwrap_or_else(|failure| panic!("{statement}: {}", failure.error))
        .messages
}

fn failed(session: &Arc<dyn Session>, statement: &str) -> Failure {
    block_on(session.execute_reporting(None, statement, 100, false)).expect_err(statement)
}

fn texts_of(messages: &ServerMessages) -> Vec<(Severity, &str)> {
    messages
        .kept
        .iter()
        .map(|message| (message.severity, message.text.as_str()))
        .collect()
}

fn safe_run(
    session: &Arc<dyn Session>,
    scripts: &[&str],
) -> std::result::Result<Arc<dyn SafeRun>, Failure> {
    let scripts = scripts.iter().map(|script| script.to_string()).collect();
    block_on(session.safe_run_reporting(None, Work::Script(scripts), 100, HOLD))
}

fn name() -> String {
    format!("it_{}", ConnectionId::new().0.simple())
}

fn raise(level: &str, text: &str) -> String {
    format!("do $$ begin raise {level} '{text}'; end $$")
}

#[test]
fn postgres_notices_belong_to_the_statement_that_raised_them() {
    let session = session(Engine::Postgres);
    let both =
        "do $$ begin raise notice 'first'; raise warning 'second' using hint = 'look'; end $$";
    assert_eq!(
        texts_of(&said(&session, both)),
        [
            (Severity::Notice, "first"),
            (Severity::Warning, "second\nHINT: look")
        ]
    );
    assert!(said(&session, "select 1").is_empty());
    let dropped = said(&session, &format!("drop table if exists {}", name()));
    assert_eq!(dropped.kept.len(), 1);
    assert!(dropped.kept[0].text.ends_with("does not exist, skipping"));
}

#[test]
fn postgres_notices_arrive_when_the_statement_fails() {
    let session = session(Engine::Postgres);
    let failure = failed(
        &session,
        "do $$ begin raise notice 'before the failure'; raise exception 'broken'; end $$",
    );
    assert!(failure.error.to_string().contains("broken"));
    assert_eq!(
        texts_of(&failure.messages),
        [(Severity::Notice, "before the failure")]
    );
    assert!(said(&session, "select 1").is_empty());
}

#[test]
fn postgres_notices_from_a_read_through_a_cursor() {
    let session = session(Engine::Postgres);
    let function = name();
    exec(
        &session,
        &format!(
            "create function {function}() returns int language plpgsql stable as \
             $$ begin raise notice 'read'; return 1; end $$"
        ),
    );
    let messages = said(&session, &format!("select {function}()"));
    exec(&session, &format!("drop function {function}()"));
    assert_eq!(texts_of(&messages), [(Severity::Notice, "read")]);
}

#[test]
fn postgres_notices_do_not_cross_sessions() {
    let sessions = [session(Engine::Postgres), session(Engine::Postgres)];
    let workers: Vec<_> = sessions
        .into_iter()
        .enumerate()
        .map(|(worker, session)| {
            thread::spawn(move || {
                for round in 0..20 {
                    let text = format!("worker {worker} round {round}");
                    let messages = said(&session, &raise("notice", &text));
                    assert_eq!(texts_of(&messages), [(Severity::Notice, text.as_str())]);
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
}

#[test]
fn only_the_first_messages_are_kept_and_the_rest_are_counted() {
    let session = session(Engine::Postgres);
    let messages = said(
        &session,
        "do $$ begin for i in 1..500 loop raise notice '%', i; end loop; end $$",
    );
    assert_eq!(messages.kept.len(), KEPT_MESSAGES);
    assert_eq!(messages.dropped, 500 - KEPT_MESSAGES as u64);
}

#[test]
fn postgres_safe_run_keeps_messages_with_their_statement() {
    let session = session(Engine::Postgres);
    let (first, second) = (raise("notice", "one"), raise("warning", "two"));
    let run = safe_run(&session, &[&first, "select 1", &second]).map_err(|f| f.error);
    let run = run.unwrap();
    let messages: Vec<_> = run
        .report()
        .executions
        .iter()
        .map(|execution| texts_of(&execution.messages))
        .collect();
    assert_eq!(
        messages,
        [
            vec![(Severity::Notice, "one")],
            vec![],
            vec![(Severity::Warning, "two")]
        ]
    );
    run.decide(false);
    block_on(run.verdict()).unwrap();

    let broken = "do $$ begin raise notice 'three'; raise exception 'no'; end $$";
    let failure = safe_run(&session, &[&first, broken]).err().unwrap();
    assert_eq!(texts_of(&failure.messages), [(Severity::Notice, "three")]);
    assert!(said(&session, "select 1").is_empty());
}

#[test]
fn mysql_warnings_belong_to_the_statement_that_raised_them() {
    let session = session(Engine::Mysql);
    let read = said(&session, "select cast('abc' as signed) as n");
    assert_eq!(read.kept.len(), 1, "{read:?}");
    assert_eq!(read.kept[0].severity, Severity::Warning);
    assert_eq!(read.kept[0].code, "1292");
    assert!(read.kept[0].text.contains("abc"));
    assert!(said(&session, "select 1").is_empty());
    let dropped = said(&session, &format!("drop table if exists {}", name()));
    assert_eq!(dropped.kept.len(), 1);
    assert_eq!(dropped.kept[0].severity, Severity::Notice);
}

#[test]
fn mysql_warnings_arrive_when_the_statement_fails_without_repeating_the_error() {
    let session = session(Engine::Mysql);
    let table = name();
    exec(&session, "set session sql_mode = ''");
    exec(
        &session,
        &format!("create table {table} (id int primary key)"),
    );
    let failure = failed(
        &session,
        &format!("insert into {table} values (cast('1x' as signed)), (1)"),
    );
    exec(&session, &format!("drop table {table}"));
    assert!(failure.error.to_string().starts_with("Duplicate entry"));
    assert_eq!(
        texts_of(&failure.messages),
        [(Severity::Warning, "Truncated incorrect INTEGER value: '1x'")]
    );
    let syntax = failed(&session, "select from");
    assert!(syntax.messages.is_empty(), "{:?}", syntax.messages);
}

#[test]
fn mysql_safe_run_keeps_warnings_with_their_statement() {
    let session = session(Engine::Mysql);
    let table = name();
    exec(
        &session,
        &format!("create table {table} (id int primary key, n int)"),
    );
    exec(&session, &format!("insert into {table} values (1, 1)"));
    let ignored = format!("insert ignore into {table} values (1, 2)");
    let plain = format!("update {table} set n = 3 where id = 1");
    let run = safe_run(&session, &[&ignored, &plain]).map_err(|f| f.error);
    let run = run.unwrap();
    let counts: Vec<usize> = run
        .report()
        .executions
        .iter()
        .map(|execution| execution.messages.kept.len())
        .collect();
    let first = run.report().executions[0].messages.kept[0].code.clone();
    run.decide(false);
    block_on(run.verdict()).unwrap();
    exec(&session, &format!("drop table {table}"));
    assert_eq!(counts, [1, 0]);
    assert_eq!(first, "1062");
}
