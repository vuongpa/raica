mod command;
mod session;

use std::{path::PathBuf, sync::Arc};

use async_trait::async_trait;
use raica_domain::{
    Address, ConnectionProfile, Driver, Engine, Error, Feature, ReadLimits, Refusal, Result,
    ResultSet, Session, SslMode,
};

use crate::{
    lease::declared,
    runtime::on_runtime,
    tunnel::{self, Forward},
};

pub(crate) struct RedisDriver {
    pub(crate) ssh: PathBuf,
}

#[async_trait]
impl Driver for RedisDriver {
    fn engine(&self) -> Engine {
        Engine::Redis
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let target = connector(profile, password)?;
        let forward = Forward::of(&self.ssh, profile)?;
        let session =
            on_runtime(async move { session::RedisSession::open(target, forward).await }).await?;
        let session: Arc<dyn Session> = session;
        Ok(session)
    }

    async fn read_only_query(
        &self,
        _profile: &ConnectionProfile,
        _password: Option<&str>,
        _statement: &str,
        _limits: ReadLimits,
    ) -> Result<ResultSet> {
        declared(
            self.engine(),
            self.engine().capabilities(),
            Feature::AiTools,
        )?;
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Redis,
            Feature::AiTools,
        )))
    }

    async fn test_tunnel(&self, profile: &ConnectionProfile) -> Result<()> {
        tunnel::probe(&self.ssh, profile).await
    }
}

fn standard_address() -> (u16, &'static str) {
    match Engine::Redis.capabilities().address {
        Address::Server { port, user } => (port, user),
        Address::File => (6379, "default"),
    }
}

pub(super) struct RedisTarget {
    pub(super) host: String,
    pub(super) port: u16,
    pub(super) user: String,
    pub(super) password: Option<String>,
    pub(super) db: u32,
}

pub(super) fn parse_db_index(text: &str) -> Result<u32> {
    let trimmed = text.trim();
    let digits = match trimmed.get(..2) {
        Some(prefix) if prefix.eq_ignore_ascii_case("db") => &trimmed[2..],
        _ => trimmed,
    };
    if digits.is_empty() {
        return Err(Error::Refused(Refusal::Driver(format!(
            "Redis database index \"{text}\" is not a non-negative number"
        ))));
    }
    digits.parse::<u32>().map_err(|_| {
        Error::Refused(Refusal::Driver(format!(
            "Redis database index \"{text}\" is not a non-negative number"
        )))
    })
}

fn connector(profile: &ConnectionProfile, password: Option<&str>) -> Result<RedisTarget> {
    let (default_port, default_user) = standard_address();
    if !matches!(profile.ssl, SslMode::Disable | SslMode::Prefer) {
        return Err(Error::Refused(Refusal::Driver(format!(
            "Redis TLS with sslmode={} is not supported yet; use sslmode=disable or prefer",
            profile.ssl.label()
        ))));
    }
    let host = profile.host.trim();
    if host.starts_with('/') {
        return Err(Error::Refused(Refusal::Driver(
            "Redis does not support Unix socket paths; use a host name".to_string(),
        )));
    }
    if host
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#'))
    {
        return Err(Error::Refused(Refusal::Driver(
            "Redis host name contains characters that are not allowed".to_string(),
        )));
    }
    let host = if host.is_empty() {
        "localhost".to_string()
    } else {
        host.strip_prefix('[')
            .and_then(|inner| inner.strip_suffix(']'))
            .unwrap_or(host)
            .to_string()
    };
    let database = profile.database.trim();
    let db = if database.is_empty() {
        0
    } else {
        parse_db_index(database)?
    };
    let user = match profile.user.trim() {
        "" => default_user.to_string(),
        user => user.to_string(),
    };
    let password = password
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    Ok(RedisTarget {
        host,
        port: profile.port.unwrap_or(default_port),
        user,
        password,
        db,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
        ConnectionProfile {
            engine: Engine::Redis,
            host: host.to_string(),
            database: database.to_string(),
            ssl,
            ..ConnectionProfile::default()
        }
    }

    #[test]
    fn refuses_tls_modes_that_were_not_checked() {
        for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
            let error = connector(&profile(ssl, "db", "0"), None).err().unwrap();
            assert!(matches!(error, Error::Refused(Refusal::Driver(_))));
        }
    }

    #[test]
    fn accepts_plain_modes_and_default_user() {
        for ssl in [SslMode::Disable, SslMode::Prefer] {
            let built = connector(&profile(ssl, "", ""), Some("pw")).ok().unwrap();
            assert_eq!(built.host, "localhost");
            assert_eq!(built.port, 6379);
            assert_eq!(built.user, "default");
            assert_eq!(built.password.as_deref(), Some("pw"));
            assert_eq!(built.db, 0);
        }
        let built = connector(&profile(SslMode::Disable, "[::1]", "3"), Some(""))
            .ok()
            .unwrap();
        assert_eq!(built.host, "::1");
        assert_eq!(built.db, 3);
        assert_eq!(built.password, None);
        let custom = ConnectionProfile {
            engine: Engine::Redis,
            host: "db".into(),
            port: Some(7000),
            user: "app".into(),
            database: "db4".into(),
            ssl: SslMode::Disable,
            ..ConnectionProfile::default()
        };
        let built = connector(&custom, None).ok().unwrap();
        assert_eq!(built.port, 7000);
        assert_eq!(built.user, "app");
        assert_eq!(built.db, 4);
        assert_eq!(built.password, None);
    }

    #[test]
    fn refuses_bad_hosts_and_database_indices() {
        for host in ["/tmp/redis.sock", "a b", "a/b", "a@b", "a?b", "a#b"] {
            let error = connector(&profile(SslMode::Disable, host, "0"), None)
                .err()
                .unwrap();
            assert!(
                matches!(error, Error::Refused(Refusal::Driver(_))),
                "{host}"
            );
        }
        for database in ["abc", "-1", "1.5", "dbx", "db"] {
            let error = connector(&profile(SslMode::Disable, "127.0.0.1", database), None)
                .err()
                .unwrap();
            assert!(
                matches!(error, Error::Refused(Refusal::Driver(_))),
                "{database}"
            );
        }
    }

    #[test]
    fn parses_database_indices() {
        assert_eq!(parse_db_index("0").ok(), Some(0));
        assert_eq!(parse_db_index(" db2 ").ok(), Some(2));
        assert_eq!(parse_db_index("DB3").ok(), Some(3));
        assert_eq!(parse_db_index("12").ok(), Some(12));
        for bad in ["", "db", "x", "-1", "1.5"] {
            assert!(matches!(
                parse_db_index(bad),
                Err(Error::Refused(Refusal::Driver(_)))
            ));
        }
    }
}
