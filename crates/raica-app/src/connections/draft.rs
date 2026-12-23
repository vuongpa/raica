use raica_domain::{ConnectionId, ConnectionProfile, Engine, Environment, PasswordUpdate, SslMode};

pub const DEFAULT_HOST: &str = "localhost";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    MissingSqlitePath,
    InvalidPort,
    MissingRootCertificate,
    MissingEnvironment,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileDraft {
    pub id: ConnectionId,
    pub engine: Engine,
    pub ssl: Option<SslMode>,
    pub ssl_root_cert: String,
    pub ask_password: bool,
    pub environment: Option<Environment>,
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
        let environment = self.environment.ok_or(DraftError::MissingEnvironment)?;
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
            ask_password: networked && self.ask_password,
            environment,
            read_only: self.read_only,
            show_all_databases: self.show_all_databases && self.engine == Engine::Postgres,
        })
    }
}

pub fn password_update(
    ask_every_time: bool,
    stored: Option<&Option<String>>,
    typed: &str,
) -> PasswordUpdate {
    if ask_every_time {
        return PasswordUpdate::Clear;
    }
    let unchanged = match stored {
        Some(stored) => stored.as_deref().unwrap_or_default() == typed,
        None => typed.is_empty(),
    };
    if unchanged {
        PasswordUpdate::Keep
    } else if typed.is_empty() {
        PasswordUpdate::Clear
    } else {
        PasswordUpdate::Set(typed.into())
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::{Engine, Environment, PasswordUpdate, SslMode};

    use super::{DraftError, ProfileDraft, password_update};

    fn networked(host: &str) -> ProfileDraft {
        ProfileDraft {
            engine: Engine::Postgres,
            environment: Some(Environment::Dev),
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
    fn a_connection_is_not_saved_before_its_type_is_chosen() {
        let unclassified = ProfileDraft {
            environment: None,
            ..networked("db.internal")
        };
        assert_eq!(unclassified.build(), Err(DraftError::MissingEnvironment));
        assert_eq!(ProfileDraft::default().environment, None);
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
            environment: Some(Environment::Local),
            database: "app".into(),
            ..Default::default()
        };
        let profile = draft.build().unwrap();
        assert_eq!(profile.host, "localhost");
        assert_eq!(profile.name, "localhost/app");
    }

    #[test]
    fn a_password_the_user_did_not_touch_is_never_removed() {
        let stored = Some("kept".to_string());
        let none = None;
        assert_eq!(password_update(false, None, ""), PasswordUpdate::Keep);
        assert_eq!(
            password_update(false, Some(&stored), "kept"),
            PasswordUpdate::Keep
        );
        assert_eq!(
            password_update(false, Some(&none), ""),
            PasswordUpdate::Keep
        );
        assert_eq!(
            password_update(false, Some(&stored), ""),
            PasswordUpdate::Clear
        );
        assert_eq!(
            password_update(false, None, "typed"),
            PasswordUpdate::Set("typed".into())
        );
        assert_eq!(
            password_update(false, Some(&stored), "typed"),
            PasswordUpdate::Set("typed".into())
        );
        assert_eq!(
            password_update(true, Some(&stored), "kept"),
            PasswordUpdate::Clear
        );
    }
}
