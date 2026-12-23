mod support;

use std::{path::PathBuf, sync::Arc, thread, time::Duration};

use raica_domain::{
    CertificateFault, ConnectionProfile, Engine, Error, Refusal, Result, Session, SslMode,
    Transport,
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");

fn certificate(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/tls-test")
        .join(name);
    assert!(path.exists(), "run scripts/tls-servers.sh up first");
    path.display().to_string()
}

fn server(engine: Engine, port: u16, host: &str, ssl: SslMode, ca: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine,
        host: host.into(),
        port: Some(port),
        user: if engine == Engine::Postgres {
            "postgres".into()
        } else {
            "root".into()
        },
        database: "raica".into(),
        ssl,
        ssl_root_cert: if ca.is_empty() {
            String::new()
        } else {
            certificate(ca)
        },
        ..Default::default()
    }
}

const TLS_SERVERS: [(Engine, u16); 2] = [(Engine::Postgres, 55434), (Engine::Mysql, 53307)];

fn transport(profile: &ConnectionProfile) -> Result<Option<Transport>> {
    connect(profile, PASSWORD).map(|session| session.transport())
}

fn fault(profile: &ConnectionProfile) -> CertificateFault {
    match transport(profile) {
        Err(Error::Refused(Refusal::Certificate { host, fault })) => {
            assert_eq!(host, profile.host);
            fault
        }
        other => panic!("{:?} {}: {other:?}", profile.engine, profile.ssl.label()),
    }
}

#[test]
fn the_right_authority_verifies_the_server() {
    for (engine, port) in TLS_SERVERS {
        for mode in [SslMode::VerifyCa, SslMode::VerifyFull] {
            let profile = server(engine, port, "127.0.0.1", mode, "ca.pem");
            assert_eq!(
                transport(&profile),
                Ok(Some(Transport::Verified)),
                "{engine:?} {}",
                mode.label()
            );
        }
    }
}

#[test]
fn another_authority_is_rejected_with_the_reason() {
    for (engine, port) in TLS_SERVERS {
        for mode in [SslMode::VerifyCa, SslMode::VerifyFull] {
            for host in ["127.0.0.1", "localhost"] {
                let profile = server(engine, port, host, mode, "other-ca.pem");
                assert_eq!(fault(&profile), CertificateFault::UnknownIssuer);
            }
        }
    }
}

#[test]
fn only_verify_full_checks_the_host_name() {
    for (engine, port) in TLS_SERVERS {
        let full = server(engine, port, "localhost", SslMode::VerifyFull, "ca.pem");
        assert_eq!(fault(&full), CertificateFault::NameMismatch, "{engine:?}");
        let chain = server(engine, port, "localhost", SslMode::VerifyCa, "ca.pem");
        assert_eq!(
            transport(&chain),
            Ok(Some(Transport::Verified)),
            "{engine:?}"
        );
    }
}

#[test]
fn verify_full_without_a_file_trusts_only_the_system_store() {
    for (engine, port) in TLS_SERVERS {
        let profile = server(engine, port, "127.0.0.1", SslMode::VerifyFull, "");
        assert_eq!(fault(&profile), CertificateFault::UnknownIssuer);
    }
}

#[test]
fn verify_ca_needs_a_readable_authority_file() {
    for (engine, port) in TLS_SERVERS {
        let missing = server(engine, port, "127.0.0.1", SslMode::VerifyCa, "");
        assert_eq!(
            transport(&missing),
            Err(Error::Refused(Refusal::MissingRootCertificate))
        );
        for file in ["server.key", "no-such-file.pem"] {
            let mut unreadable = missing.clone();
            unreadable.ssl_root_cert = certificate("ca.pem").replace("ca.pem", file);
            assert!(
                matches!(
                    transport(&unreadable),
                    Err(Error::Refused(Refusal::CertificateFile { .. }))
                ),
                "{engine:?} {file}"
            );
        }
    }
}

#[test]
fn the_transport_reports_what_happened_not_what_was_asked() {
    for (engine, port) in TLS_SERVERS {
        for mode in [SslMode::Prefer, SslMode::Require] {
            let profile = server(engine, port, "127.0.0.1", mode, "");
            assert_eq!(transport(&profile), Ok(Some(Transport::Encrypted)));
        }
    }
    let without_tls = server(Engine::Postgres, 55433, "127.0.0.1", SslMode::Prefer, "");
    assert_eq!(transport(&without_tls), Ok(Some(Transport::Plain)));
    let demanded = server(Engine::Postgres, 55433, "127.0.0.1", SslMode::Require, "");
    assert!(matches!(transport(&demanded), Err(Error::Connection(_))));
    let verified = server(
        Engine::Postgres,
        55433,
        "127.0.0.1",
        SslMode::VerifyFull,
        "ca.pem",
    );
    assert!(matches!(transport(&verified), Err(Error::Connection(_))));
    let off = server(Engine::Mysql, 53306, "127.0.0.1", SslMode::Disable, "");
    assert_eq!(transport(&off), Ok(Some(Transport::Plain)));
}

fn cancels(session: &Arc<dyn Session>, sleep: &str) {
    let worker = session.clone();
    let statement = sleep.to_string();
    let running = thread::spawn(move || block_on(worker.execute(None, &statement, 10)));
    thread::sleep(Duration::from_millis(700));
    block_on(session.cancel()).unwrap();
    assert_eq!(running.join().unwrap(), Err(Error::Cancelled));
}

#[test]
fn cancelling_and_reconnecting_keep_the_same_tls_settings() {
    for (engine, port) in TLS_SERVERS {
        let session = connect(
            &server(engine, port, "localhost", SslMode::VerifyCa, "ca.pem"),
            PASSWORD,
        )
        .unwrap();
        let (sleep, kill) = match engine {
            Engine::Postgres => (
                "select pg_sleep(20)",
                "select pg_terminate_backend(pg_backend_pid())",
            ),
            _ => ("select sleep(20)", "kill connection_id()"),
        };
        cancels(&session, sleep);
        assert!(block_on(session.execute(None, kill, 1)).is_err());
        exec(&session, "select 1");
        assert_eq!(session.transport(), Some(Transport::Verified));
    }
}
