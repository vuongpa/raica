mod support;

use std::{
    io::ErrorKind,
    net::TcpListener,
    os::unix::fs::PermissionsExt as _,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use raica_domain::{
    CertificateFault, ConnectionProfile, Engine, Error, Refusal, Result, Session, SshTunnel,
    SslMode, Transport,
};
use raica_drivers::registry_with_ssh;
use support::{block_on, exec, rows, texts};

const PASSWORD: Option<&str> = Some("raica");
const SSH_PORT: u16 = 52222;

fn alone() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn built(path: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target")
        .join(path);
    assert!(
        path.exists(),
        "run scripts/ssh-server.sh up and scripts/tls-servers.sh up first"
    );
    path
}

fn profile(engine: Engine, host: &str, port: u16) -> ConnectionProfile {
    ConnectionProfile {
        engine,
        host: host.into(),
        port: Some(port),
        user: if engine == Engine::Postgres {
            "postgres".into()
        } else {
            "root".into()
        },
        database: if engine == Engine::Postgres {
            "postgres".into()
        } else {
            String::new()
        },
        ssh: Some(SshTunnel {
            host: "127.0.0.1".into(),
            port: Some(SSH_PORT),
            user: "tunnel".into(),
            key_path: String::new(),
        }),
        ..Default::default()
    }
}

fn verified(engine: Engine, host: &str, port: u16, ssl: SslMode) -> ConnectionProfile {
    ConnectionProfile {
        ssl,
        ssl_root_cert: built("tls-test/ca.pem").display().to_string(),
        database: "raica".into(),
        ..profile(engine, host, port)
    }
}

fn open_with(ssh: &str, profile: &ConnectionProfile) -> Result<Arc<dyn Session>> {
    let driver = registry_with_ssh(built(ssh))
        .driver(profile.engine)
        .expect("driver");
    block_on(driver.connect(profile, PASSWORD))
}

fn open(profile: &ConnectionProfile) -> Result<Arc<dyn Session>> {
    open_with("ssh-test/bin/ssh", profile)
}

fn test_tunnel(profile: &ConnectionProfile) -> Result<()> {
    let driver = registry_with_ssh(built("ssh-test/bin/ssh"))
        .driver(profile.engine)
        .expect("driver");
    block_on(driver.test_tunnel(profile))
}

fn tunnels() -> Vec<u32> {
    let marker = format!(
        "LocalCommand=echo raica-tunnel-ready:{} ",
        std::process::id()
    );
    let listing = Command::new("ps")
        .args(["-A", "-ww", "-o", "pid=,args="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listing.stdout)
        .lines()
        .filter(|line| line.contains(&marker))
        .filter_map(|line| line.split_whitespace().next()?.parse().ok())
        .collect()
}

fn settled(expected: usize) -> Vec<u32> {
    let started = Instant::now();
    loop {
        let found = tunnels();
        if found.len() == expected || started.elapsed() > Duration::from_secs(3) {
            assert_eq!(found.len(), expected, "{found:?}");
            return found;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn postgres_and_mysql_are_reached_through_the_tunnel() {
    let _alone = alone();
    for (engine, port, asked) in [
        (Engine::Postgres, 55433, "select inet_server_port()"),
        (Engine::Mysql, 53306, "select @@port"),
    ] {
        let session = open(&profile(engine, "db.tunnel.test", port)).unwrap();
        let answer = texts(&rows(&session, asked), 0);
        assert_eq!(answer.len(), 1, "{engine:?}");
        assert_eq!(settled(1).len(), 1);
        drop(session);
        settled(0);
    }
}

#[test]
fn an_unknown_host_key_is_refused_with_the_command_to_run() {
    let _alone = alone();
    let refused = open_with(
        "ssh-test/bin/ssh-stranger",
        &profile(Engine::Postgres, "127.0.0.1", 55433),
    );
    match refused {
        Err(Error::Refused(Refusal::SshTunnel { detail, command })) => {
            assert!(detail.contains("Host key verification failed"), "{detail}");
            assert_eq!(command.as_deref(), Some("ssh -p 52222 tunnel@127.0.0.1"));
        }
        other => panic!("{:?}", other.map(|_| ())),
    }
    settled(0);
    let known = std::fs::read_to_string(built("ssh-test/no_hosts")).unwrap();
    assert_eq!(known, "");
}

#[test]
fn disconnecting_leaves_no_ssh_behind() {
    let _alone = alone();
    let session = open(&profile(Engine::Postgres, "127.0.0.1", 55433)).unwrap();
    exec(&session, "select 1");
    settled(1);
    session.close_tunnel();
    settled(0);
    assert!(block_on(session.execute(None, "select 1", 1)).is_err());
    settled(0);
}

#[test]
fn a_dead_tunnel_is_rebuilt_on_the_next_statement() {
    let _alone = alone();
    let session = open(&profile(Engine::Postgres, "127.0.0.1", 55433)).unwrap();
    let before = settled(1)[0];
    Command::new("kill")
        .args(["-9", &before.to_string()])
        .status()
        .unwrap();
    settled(0);
    assert_eq!(texts(&rows(&session, "select 1"), 0), ["1"]);
    assert_ne!(settled(1)[0], before);
}

#[test]
fn verify_full_checks_the_typed_host_not_the_loopback_end_of_the_tunnel() {
    let _alone = alone();
    for (engine, port) in [(Engine::Postgres, 55434), (Engine::Mysql, 53307)] {
        let named = verified(engine, "db.tunnel.test", port, SslMode::VerifyFull);
        assert_eq!(
            open(&named).map(|session| session.transport()),
            Ok(Some(Transport::Verified)),
            "{engine:?}"
        );
        match open(&verified(engine, "localhost", port, SslMode::VerifyFull)) {
            Err(Error::Refused(Refusal::Certificate { host, fault })) => {
                assert_eq!(host, "localhost");
                assert_eq!(fault, CertificateFault::NameMismatch, "{engine:?}");
            }
            other => panic!("{engine:?} {:?}", other.map(|_| ())),
        }
        let chain_only = verified(engine, "localhost", port, SslMode::VerifyCa);
        assert_eq!(
            open(&chain_only).map(|session| session.transport()),
            Ok(Some(Transport::Verified)),
            "{engine:?}"
        );
    }
    settled(0);
}

#[test]
fn cancelling_goes_through_the_tunnel_with_the_same_tls_settings() {
    let _alone = alone();
    let session = open(&verified(
        Engine::Postgres,
        "db.tunnel.test",
        55434,
        SslMode::VerifyFull,
    ))
    .unwrap();
    let worker = session.clone();
    let started = Instant::now();
    let running = thread::spawn(move || block_on(worker.execute(None, "select pg_sleep(20)", 10)));
    thread::sleep(Duration::from_millis(700));
    block_on(session.cancel()).unwrap();
    assert_eq!(running.join().unwrap(), Err(Error::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn testing_the_tunnel_tells_whether_the_database_port_is_reachable() {
    let _alone = alone();
    for (engine, port) in [(Engine::Postgres, 55433), (Engine::Mysql, 53306)] {
        assert_eq!(test_tunnel(&profile(engine, "127.0.0.1", port)), Ok(()));
    }
    let closed = profile(Engine::Postgres, "127.0.0.1", 1);
    for outcome in [test_tunnel(&closed), open(&closed).map(drop)] {
        match outcome {
            Err(Error::Refused(Refusal::SshTarget { target, detail })) => {
                assert_eq!(target, "127.0.0.1:1");
                assert!(detail.contains("open failed"), "{detail}");
            }
            other => panic!("{other:?}"),
        }
    }
    settled(0);
}

#[test]
fn nothing_is_sent_to_the_local_port_before_ssh_says_it_is_forwarding() {
    let _alone = alone();
    let folder = std::env::temp_dir().join(format!("raica-access-fake-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let seen = folder.join("arguments");
    let fake = folder.join("ssh");
    let script = format!(
        "#!/bin/sh\necho \"$@\" > {0}.part\nmv {0}.part {0}\nsleep 3\necho gone >&2\nexit 255\n",
        seen.display()
    );
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o700)).unwrap();
    let driver = registry_with_ssh(&fake).driver(Engine::Postgres).unwrap();
    let target = profile(Engine::Postgres, "127.0.0.1", 55433);
    let connecting = thread::spawn(move || block_on(driver.connect(&target, PASSWORD)).map(drop));
    let started = Instant::now();
    while !seen.exists() {
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(20));
    }
    let arguments = std::fs::read_to_string(&seen).unwrap();
    let port: u16 = arguments
        .split("-L 127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split(':').next())
        .and_then(|port| port.parse().ok())
        .unwrap();
    let impostor = TcpListener::bind(("127.0.0.1", port)).unwrap();
    impostor.set_nonblocking(true).unwrap();
    let outcome = connecting.join().unwrap();
    assert_eq!(
        outcome,
        Err(Error::Refused(Refusal::SshTunnel {
            detail: "gone".into(),
            command: None,
        }))
    );
    assert_eq!(impostor.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    std::fs::remove_dir_all(&folder).unwrap();
}
