mod support;

use std::time::Duration;

use raica_domain::{
    ConnectionProfile, Engine, Error, Feature, Outcome, ReadLimits, Refusal, SslMode,
};
use raica_drivers::registry;
use support::*;

fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Oracle,
        host: host.into(),
        port: Some(1),
        user: "system".into(),
        database: database.into(),
        ssl,
        ..Default::default()
    }
}

fn limits() -> ReadLimits {
    ReadLimits {
        rows: 100,
        bytes: 64 * 1024,
        cell_bytes: 1024,
        time: Duration::from_secs(5),
    }
}

#[test]
fn the_registry_has_an_oracle_driver() {
    let driver = registry().driver(Engine::Oracle).expect("oracle driver");
    assert_eq!(driver.engine(), Engine::Oracle);
}

#[test]
fn tools_cannot_run_queries_on_oracle() {
    let driver = registry().driver(Engine::Oracle).unwrap();
    let profile = profile(SslMode::Disable, "127.0.0.1", "FREEPDB1");
    let outcome =
        block_on(driver.read_only_query(&profile, Some("pw"), "SELECT 1 FROM DUAL", limits()));
    assert!(matches!(
        outcome,
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Oracle,
            Feature::AiTools
        )))
    ));
}

#[test]
fn tls_modes_that_were_not_checked_are_refused() {
    let driver = registry().driver(Engine::Oracle).unwrap();
    for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
        let profile = profile(ssl, "127.0.0.1", "FREEPDB1");
        let outcome = block_on(driver.connect(&profile, Some("pw")));
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{ssl:?}: {:?}",
            outcome.err()
        );
    }
}

#[test]
fn bad_service_names_and_socket_hosts_are_refused() {
    let driver = registry().driver(Engine::Oracle).unwrap();
    for (host, database) in [
        ("127.0.0.1", ""),
        ("127.0.0.1", "pdb/service"),
        ("127.0.0.1", "pdb service"),
        ("/tmp/oracle.sock", "FREEPDB1"),
    ] {
        let profile = profile(SslMode::Disable, host, database);
        let outcome = block_on(driver.connect(&profile, Some("pw")));
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{host:?} {database:?}: {:?}",
            outcome.err()
        );
    }
}

#[test]
#[ignore = "needs Oracle Free on 127.0.0.1:1521 service FREEPDB1, see docs/develop.md"]
fn oracle_reads_and_refuses_writes() {
    let profile = ConnectionProfile {
        engine: Engine::Oracle,
        host: "127.0.0.1".into(),
        port: Some(1521),
        user: "system".into(),
        database: "FREEPDB1".into(),
        ssl: SslMode::Disable,
        ..Default::default()
    };
    let session = connect(&profile, Some("raica")).unwrap();
    assert!(session.state().read_only);
    let outcome = block_on(session.execute(None, "SELECT 1 FROM DUAL", 10)).unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0][0].as_text(), Some("1"));
    let write = block_on(session.execute(None, "CREATE TABLE raica_probe (id NUMBER)", 10));
    assert!(matches!(
        write,
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Oracle,
            Feature::Writes
        ))) | Err(Error::ReadOnly)
    ));
    let schemas = block_on(session.schemas()).unwrap();
    assert!(schemas.iter().any(|name| name == "SYSTEM"));
}
