mod support;

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use raica_domain::{CommitMode, ConnectionProfile, Engine, Error, Refusal, TransactionState};
use support::*;

const PASSWORD: Option<&str> = Some("raica");
const PATIENCE: Duration = Duration::from_secs(20);

type Lines = Arc<Mutex<Vec<(TcpStream, Arc<AtomicBool>)>>>;

struct Relay {
    port: u16,
    lines: Lines,
}

impl Relay {
    fn to(server: u16) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let lines: Lines = Arc::default();
        let accepted = lines.clone();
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
                );
                forward(upstream, client, silent);
            }
        });
        Self { port, lines }
    }

    fn go_silent(&self) {
        for (upstream, silent) in self.lines.lock().unwrap().drain(..) {
            silent.store(true, Ordering::SeqCst);
            upstream.shutdown(Shutdown::Both).ok();
        }
    }
}

fn forward(mut from: TcpStream, mut to: TcpStream, silent: Arc<AtomicBool>) {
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
            if !muted && to.write_all(&buffer[..read]).is_err() {
                break;
            }
        }
    });
}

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
