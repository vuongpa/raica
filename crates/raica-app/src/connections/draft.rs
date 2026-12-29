use raica_domain::{
    ConnectionId, ConnectionProfile, ConnectionUrl, Dialect, Engine, Environment, Feature,
    PasswordUpdate, SshFault, SshTunnel, SslMode,
};

pub const DEFAULT_HOST: &str = "localhost";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    MissingSqlitePath,
    InvalidPort,
    MissingRootCertificate,
    MissingEnvironment,
    InvalidSshPort,
    Ssh(SshFault),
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
    pub ai_access: bool,
    pub name: String,
    pub host: String,
    pub port: String,
    pub user: String,
    pub database: String,
    pub auth_source: String,
    pub replica_set: String,
    pub tunnel: bool,
    pub ssh_host: String,
    pub ssh_port: String,
    pub ssh_user: String,
    pub ssh_key: String,
}

fn optional_port(text: &str, problem: DraftError) -> Result<Option<u16>, DraftError> {
    match text.trim() {
        "" => Ok(None),
        port => port.parse().map(Some).map_err(|_| problem),
    }
}

impl From<&ConnectionProfile> for ProfileDraft {
    fn from(profile: &ConnectionProfile) -> Self {
        let text = |port: Option<u16>| port.map(|port| port.to_string()).unwrap_or_default();
        let tunnel = profile.ssh.clone().unwrap_or_default();
        Self {
            id: profile.id,
            engine: profile.engine,
            ssl: Some(profile.ssl),
            ssl_root_cert: profile.ssl_root_cert.clone(),
            ask_password: profile.ask_password,
            environment: Some(profile.environment),
            read_only: profile.read_only,
            show_all_databases: profile.show_all_databases,
            ai_access: profile.ai_access,
            name: profile.name.clone(),
            host: profile.host.clone(),
            port: text(profile.port),
            user: profile.user.clone(),
            database: profile.database.clone(),
            auth_source: profile.auth_source.clone().unwrap_or_default(),
            replica_set: profile.replica_set.clone().unwrap_or_default(),
            tunnel: profile.ssh.is_some(),
            ssh_host: tunnel.host,
            ssh_port: text(tunnel.port),
            ssh_user: tunnel.user,
            ssh_key: tunnel.key_path,
        }
    }
}

impl ProfileDraft {
    fn ssh(&self, database_host: &str) -> Result<Option<SshTunnel>, DraftError> {
        if !self.engine.capabilities().on_a_server() || !self.tunnel {
            return Ok(None);
        }
        let tunnel = SshTunnel {
            host: self.ssh_host.trim().into(),
            port: optional_port(&self.ssh_port, DraftError::InvalidSshPort)?,
            user: self.ssh_user.trim().into(),
            key_path: self.ssh_key.trim().into(),
        };
        tunnel.check().map_err(DraftError::Ssh)?;
        if database_host.starts_with('/') {
            return Err(DraftError::Ssh(SshFault::SocketTarget));
        }
        Ok(Some(tunnel))
    }

    fn target(&self) -> (Engine, String, String, String) {
        let host = match self.host.trim() {
            "" => DEFAULT_HOST,
            host => host,
        };
        (
            self.engine,
            host.into(),
            self.port.trim().into(),
            self.user.trim().into(),
        )
    }

    pub fn fill(&mut self, url: &ConnectionUrl) -> Option<String> {
        let before = self.target();
        self.engine = url.engine;
        self.host = url.host.clone();
        self.port = url.port.map(|port| port.to_string()).unwrap_or_default();
        self.user = url.user.clone();
        self.database = url.database.clone();
        let default = SslMode::default_for_engine(url.engine, &url.host);
        self.ssl = url.ssl.or(self.ssl.filter(|mode| *mode >= default));
        if url.ssl.is_some() {
            self.ssl_root_cert = url.ssl_root_cert.clone();
        }
        self.read_only |= url.read_only;
        match &url.password {
            Some(password) => Some(password.clone()),
            None => (before != self.target()).then(String::new),
        }
    }

    pub fn build(&self) -> Result<ConnectionProfile, DraftError> {
        let networked = self.engine.capabilities().on_a_server();
        let database = self.database.trim();
        let mongo = self.engine.capabilities().dialect == Dialect::Mongo;
        let auth_source = if mongo { self.auth_source.trim() } else { "" };
        let replica_set = if mongo { self.replica_set.trim() } else { "" };
        let host = match self.host.trim() {
            "" => DEFAULT_HOST,
            host => host,
        };
        if !networked && database.is_empty() {
            return Err(DraftError::MissingSqlitePath);
        }
        let port = optional_port(&self.port, DraftError::InvalidPort)?;
        let name = match self.name.trim() {
            "" if networked => format!("{host}/{database}"),
            "" => database.rsplit('/').next().unwrap_or(database).to_string(),
            name => name.to_string(),
        };
        let ssl = self
            .ssl
            .unwrap_or_else(|| SslMode::default_for_engine(self.engine, host));
        let ssl_root_cert = self.ssl_root_cert.trim();
        if networked && ssl == SslMode::VerifyCa && ssl_root_cert.is_empty() {
            return Err(DraftError::MissingRootCertificate);
        }
        let ssh = self.ssh(host)?;
        let environment = self.environment.ok_or(DraftError::MissingEnvironment)?;
        Ok(ConnectionProfile {
            ssh,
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
            show_all_databases: self.show_all_databases
                && self.engine.capabilities().session_per_database(),
            ai_access: self.ai_access && self.engine.capabilities().allows(Feature::AiTools),
            auth_source: (!auth_source.is_empty()).then(|| auth_source.to_string()),
            replica_set: (!replica_set.is_empty()).then(|| replica_set.to_string()),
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
    use raica_domain::{
        ConnectionUrl, Engine, Environment, PasswordUpdate, SshFault, SshTunnel, SslMode,
    };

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
    fn engines_without_tls_start_unencrypted_on_another_machine() {
        for engine in [Engine::Mongo, Engine::Redis, Engine::Oracle] {
            let draft = ProfileDraft {
                engine,
                ..networked("db.internal")
            };
            assert_eq!(draft.build().unwrap().ssl, SslMode::Disable, "{engine:?}");
        }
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
    fn a_tunnel_is_saved_only_when_switched_on_and_complete() {
        let mut draft = ProfileDraft {
            ssh_host: " bastion ".into(),
            ssh_port: "2222".into(),
            ssh_user: "deploy".into(),
            ..networked("localhost")
        };
        assert_eq!(draft.build().unwrap().ssh, None);
        draft.tunnel = true;
        let saved = draft.build().unwrap();
        assert_eq!(
            saved.ssh,
            Some(SshTunnel {
                host: "bastion".into(),
                port: Some(2222),
                user: "deploy".into(),
                key_path: String::new(),
            })
        );
        assert_eq!(ProfileDraft::from(&saved).build(), Ok(saved.clone()));
        draft.ssh_port = "22x".into();
        assert_eq!(draft.build(), Err(DraftError::InvalidSshPort));
        draft.ssh_port = String::new();
        draft.ssh_host = "-oProxyCommand=x".into();
        assert_eq!(draft.build(), Err(DraftError::Ssh(SshFault::UnsafeHost)));
        draft.ssh_host = "bastion".into();
        draft.host = "/run/postgresql".into();
        assert_eq!(draft.build(), Err(DraftError::Ssh(SshFault::SocketTarget)));
        draft.engine = Engine::Sqlite;
        draft.database = "/tmp/a.db".into();
        assert_eq!(draft.build().unwrap().ssh, None);
    }

    #[test]
    fn mongo_auth_source_and_replica_set_are_saved_only_for_mongo() {
        let mut draft = ProfileDraft {
            engine: Engine::Mongo,
            environment: Some(Environment::Dev),
            database: "app".into(),
            auth_source: " audit ".into(),
            replica_set: " rs0 ".into(),
            ..Default::default()
        };
        let saved = draft.build().unwrap();
        assert_eq!(saved.auth_source.as_deref(), Some("audit"));
        assert_eq!(saved.replica_set.as_deref(), Some("rs0"));
        assert_eq!(ProfileDraft::from(&saved).build(), Ok(saved.clone()));

        draft.auth_source = String::new();
        draft.replica_set = "   ".into();
        let saved = draft.build().unwrap();
        assert_eq!(saved.auth_source, None);
        assert_eq!(saved.replica_set, None);

        draft.engine = Engine::Postgres;
        draft.auth_source = "audit".into();
        draft.replica_set = "rs0".into();
        let saved = draft.build().unwrap();
        assert_eq!(saved.auth_source, None);
        assert_eq!(saved.replica_set, None);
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

    fn url(text: &str) -> ConnectionUrl {
        ConnectionUrl::parse(text).unwrap_or_else(|fault| panic!("{text}: {fault:?}"))
    }

    #[test]
    fn a_pasted_url_replaces_the_server_and_keeps_name_type_and_tunnel() {
        let mut draft = ProfileDraft {
            name: "Shop".into(),
            tunnel: true,
            ssh_host: "bastion".into(),
            ..networked("localhost")
        };
        let password = draft.fill(&url("mysql://app:pw@db.example.com/shop"));
        assert_eq!(password.as_deref(), Some("pw"));
        let profile = draft.build().unwrap();
        assert_eq!(profile.engine, Engine::Mysql);
        assert_eq!(profile.host, "db.example.com");
        assert_eq!(profile.name, "Shop");
        assert_eq!(profile.environment, Environment::Dev);
        assert_eq!(profile.ssh.map(|ssh| ssh.host).as_deref(), Some("bastion"));
    }

    #[test]
    fn a_url_without_a_password_clears_it_only_for_another_server() {
        let mut draft = networked("db.example.com");
        draft.user = "app".into();
        assert_eq!(
            draft.fill(&url("postgres://app@db.example.com/other")),
            None
        );
        assert_eq!(
            draft.fill(&url("postgres://app@elsewhere.example.com/other")),
            Some(String::new())
        );
    }

    #[test]
    fn a_url_never_leaves_a_weaker_tls_level_than_it_needs() {
        let filled = |before: Option<SslMode>, text: &str| {
            let mut draft = networked("localhost");
            draft.ssl = before;
            draft.fill(&url(text));
            draft.build().unwrap().ssl
        };
        let remote = "postgres://db.example.com/d";
        assert_eq!(filled(Some(SslMode::Prefer), remote), SslMode::Require);
        assert_eq!(
            filled(Some(SslMode::VerifyFull), remote),
            SslMode::VerifyFull
        );
        assert_eq!(
            filled(
                Some(SslMode::VerifyFull),
                "postgres://db.example.com/d?sslmode=disable"
            ),
            SslMode::Disable
        );
        assert_eq!(filled(None, "postgres://localhost/d"), SslMode::Prefer);
    }
}
