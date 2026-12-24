mod support;

use std::{sync::mpsc, thread, time::Duration};

use raica_domain::{CommitMode, ConnectionProfile, Engine, Error, Refusal, TransactionState};
use support::*;

const PASSWORD: Option<&str> = Some("raica");
const PATIENCE: Duration = Duration::from_secs(20);

fn profile(engine: Engine, port: u16) -> ConnectionProfile {
    let user = match engine {
        Engine::Mysql => "root",
        _ => "postgres",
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

fn within<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, finished) = mpsc::channel();
    thread::spawn(move || done.send(work()));
    finished
        .recv_timeout(PATIENCE)
        .expect("still waiting on a connection that can no longer answer")
}

fn reconnects_after_silence(engine: Engine, server: u16) {
    let relay = Relay::to(server);
    let session = connect(&profile(engine, relay.port), PASSWORD).unwrap();
    assert_eq!(texts(&rows(&session, "select 1"), 0), ["1"]);

    relay.go_silent();

    let again = session.clone();
    assert_eq!(within(move || texts(&rows(&again, "select 2"), 0)), ["2"]);
}

fn reports_work_lost_to_silence(engine: Engine, server: u16) {
    let relay = Relay::to(server);
    let session = connect(&profile(engine, relay.port), PASSWORD).unwrap();
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(&session, "create temporary table raica_silence (a int)");
    exec(&session, "insert into raica_silence values (1)");

    relay.go_silent();

    let again = session.clone();
    let failed = within(move || block_on(again.commit()).unwrap_err());
    assert!(matches!(
        failed,
        Error::Refused(Refusal::TransactionLost(_))
    ));
    assert!(matches!(
        session.state().transaction,
        TransactionState::Lost { .. }
    ));
}

#[test]
fn postgres_reconnects_after_the_network_goes_silent() {
    reconnects_after_silence(Engine::Postgres, 55433);
}

#[test]
fn mysql_reconnects_after_the_network_goes_silent() {
    reconnects_after_silence(Engine::Mysql, 53306);
}

#[test]
fn postgres_reports_work_lost_when_the_network_goes_silent() {
    reports_work_lost_to_silence(Engine::Postgres, 55433);
}

#[test]
fn mysql_reports_work_lost_when_the_network_goes_silent() {
    reports_work_lost_to_silence(Engine::Mysql, 53306);
}
