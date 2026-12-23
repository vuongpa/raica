use raica_domain::{ConnectionId, ConnectionProfile, Engine, Environment, SslMode};

pub const DEFAULT_HOST: &str = "localhost";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    MissingSqlitePath,
    InvalidPort,
    MissingRootCertificate,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileDraft {
    pub id: ConnectionId,
    pub engine: Engine,
    pub ssl: Option<SslMode>,
    pub ssl_root_cert: String,
    pub environment: Environment,
    pub read_only: bool,
    pub show_all_databases: bool,
    pub name: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub database: String,
}

impl ProfileDraft {
    pub fn build(&self) -> Result<ConnectionProfile, DraftError> {
        let networked = self.engine != Engine::Sqlite;
        let database = self.database.trim();
        let host = match self.host.trim() {
            "" => DEFAULT_HOST,
            host => host,
        };
        if !networked && database.is_empty() {
            return Err(DraftError::MissingSqlitePath);
        }
        let port = match self.port.trim() {
            "" => None,
            port => Some(port.parse::<u16>().map_err(|_| DraftError::InvalidPort)?),
        };
        let name = match self.name.trim() {
            "" if networked => format!("{host}/{database}"),
            "" => database.rsplit('/').next().unwrap_or(database).to_string(),
            name => name.to_string(),
        };
        let ssl = self.ssl.unwrap_or_else(|| SslMode::default_for(host));
        let ssl_root_cert = self.ssl_root_cert.trim();
        if networked && ssl == SslMode::VerifyCa && ssl_root_cert.is_empty() {
            return Err(DraftError::MissingRootCertificate);
        }
        Ok(ConnectionProfile {
            id: self.id,
            name,
            engine: self.engine,
            host: if networked {
                host.into()
            } else {
                String::new()
            },
            port: port.filter(|_| networked),
            user: if networked {
                self.user.trim().into()
            } else {
                String::new()
            },
            database: database.into(),
            ssl: if networked { ssl } else { SslMode::Prefer },
            ssl_root_cert: if networked && ssl.verifies() {
                ssl_root_cert.into()
            } else {
                String::new()
            },
            environment: self.environment,
            read_only: self.read_only,
            show_all_databases: self.show_all_databases && self.engine == Engine::Postgres,
        })
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::{Engine, SslMode};

    use super::{DraftError, ProfileDraft};

    fn networked(host: &str) -> ProfileDraft {
        ProfileDraft {
            engine: Engine::Postgres,
            host: host.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_new_remote_connection_asks_for_tls_unless_told_otherwise() {
        assert_eq!(networked("").build().unwrap().ssl, SslMode::Prefer);
        assert_eq!(
            networked("db.internal").build().unwrap().ssl,
            SslMode::Require
        );
        let chosen = ProfileDraft {
            ssl: Some(SslMode::Disable),
            ..networked("db.internal")
        };
        assert_eq!(chosen.build().unwrap().ssl, SslMode::Disable);
    }

    #[test]
    fn verify_ca_cannot_be_saved_without_an_authority_file() {
        let mut draft = ProfileDraft {
            ssl: Some(SslMode::VerifyCa),
            ssl_root_cert: "  ".into(),
            ..networked("db.internal")
        };
        assert_eq!(draft.build(), Err(DraftError::MissingRootCertificate));
        draft.ssl_root_cert = " /etc/ca.pem ".into();
        assert_eq!(draft.build().unwrap().ssl_root_cert, "/etc/ca.pem");
        draft.ssl = Some(SslMode::VerifyFull);
        draft.ssl_root_cert = String::new();
        assert!(draft.build().is_ok());
    }

    #[test]
    fn an_untouched_host_means_localhost() {
        let draft = ProfileDraft {
            engine: Engine::Postgres,
            database: "app".into(),
            ..Default::default()
        };
        let profile = draft.build().unwrap();
        assert_eq!(profile.host, "localhost");
        assert_eq!(profile.name, "localhost/app");
    }
}
