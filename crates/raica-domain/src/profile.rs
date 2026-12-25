use std::{fmt, net::IpAddr};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sql::{Dialect, assistant_gate, switches_database};

macro_rules! engines {
    ($($(#[$attribute:meta])* $engine:ident),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "lowercase")]
        pub enum Engine {
            $($(#[$attribute])* $engine),+
        }

        impl Engine {
            pub const ALL: [Engine; [$(Engine::$engine),+].len()] = [$(Engine::$engine),+];
        }
    };
}

engines! {
    #[default]
    Postgres,
    Cockroach,
    Mysql,
    Mariadb,
    Tidb,
    Sqlite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Address {
    Server { port: u16, user: &'static str },
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    DatabasesOfSchemas,
    Databases,
    Files,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    ByServer { ai_tools: bool },
    ByTextCheck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rollback {
    AllButListed,
    RowWritesOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Writes {
    pub rollback: Rollback,
    pub editing: bool,
    pub undo: bool,
    pub import: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Writes,
    Editing,
    Undo,
    Import,
    Sessions,
    AiTools,
}

impl Feature {
    pub const ALL: [Feature; 6] = [
        Feature::Writes,
        Feature::Editing,
        Feature::Undo,
        Feature::Import,
        Feature::Sessions,
        Feature::AiTools,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    pub name: &'static str,
    pub dialect: Dialect,
    pub address: Address,
    pub layout: Layout,
    pub read_only: ReadOnly,
    pub writes: Option<Writes>,
    pub sessions: bool,
    pub explain: bool,
    pub schema_compare: bool,
    pub data_compare: bool,
    pub slow_queries: bool,
}

const POSTGRES: Capabilities = Capabilities {
    name: "PostgreSQL",
    dialect: Dialect::Postgres,
    address: Address::Server {
        port: 5432,
        user: "postgres",
    },
    layout: Layout::DatabasesOfSchemas,
    read_only: ReadOnly::ByServer { ai_tools: true },
    writes: Some(Writes {
        rollback: Rollback::AllButListed,
        editing: true,
        undo: true,
        import: true,
    }),
    sessions: true,
    explain: true,
    schema_compare: true,
    data_compare: true,
    slow_queries: true,
};

const COCKROACH: Capabilities = Capabilities {
    name: "CockroachDB",
    dialect: Dialect::Postgres,
    address: Address::Server {
        port: 26257,
        user: "root",
    },
    layout: Layout::DatabasesOfSchemas,
    read_only: ReadOnly::ByServer { ai_tools: true },
    writes: Some(Writes {
        rollback: Rollback::RowWritesOnly,
        editing: true,
        undo: false,
        import: true,
    }),
    sessions: false,
    explain: false,
    schema_compare: false,
    data_compare: false,
    slow_queries: false,
};

const MYSQL: Capabilities = Capabilities {
    name: "MySQL",
    dialect: Dialect::Mysql,
    address: Address::Server {
        port: 3306,
        user: "root",
    },
    layout: Layout::Databases,
    read_only: ReadOnly::ByServer { ai_tools: true },
    writes: Some(Writes {
        rollback: Rollback::RowWritesOnly,
        editing: true,
        undo: true,
        import: true,
    }),
    sessions: true,
    explain: true,
    schema_compare: true,
    data_compare: true,
    slow_queries: true,
};

const MARIADB: Capabilities = Capabilities {
    name: "MariaDB",
    dialect: Dialect::Mysql,
    address: Address::Server {
        port: 3306,
        user: "root",
    },
    layout: Layout::Databases,
    read_only: ReadOnly::ByServer { ai_tools: true },
    writes: Some(Writes {
        rollback: Rollback::RowWritesOnly,
        editing: true,
        undo: true,
        import: true,
    }),
    sessions: true,
    explain: false,
    schema_compare: true,
    data_compare: true,
    slow_queries: false,
};

const TIDB: Capabilities = Capabilities {
    name: "TiDB",
    dialect: Dialect::Mysql,
    address: Address::Server {
        port: 4000,
        user: "root",
    },
    layout: Layout::Databases,
    read_only: ReadOnly::ByTextCheck,
    writes: Some(Writes {
        rollback: Rollback::RowWritesOnly,
        editing: true,
        undo: false,
        import: true,
    }),
    sessions: false,
    explain: false,
    schema_compare: false,
    data_compare: false,
    slow_queries: false,
};

const SQLITE: Capabilities = Capabilities {
    name: "SQLite",
    dialect: Dialect::Sqlite,
    address: Address::File,
    layout: Layout::Files,
    read_only: ReadOnly::ByServer { ai_tools: true },
    writes: Some(Writes {
        rollback: Rollback::AllButListed,
        editing: true,
        undo: true,
        import: true,
    }),
    sessions: false,
    explain: true,
    schema_compare: true,
    data_compare: true,
    slow_queries: false,
};

impl Capabilities {
    pub fn allows(&self, feature: Feature) -> bool {
        match feature {
            Feature::Writes => self.writes.is_some(),
            Feature::Editing => self.writes.is_some_and(|writes| writes.editing),
            Feature::Undo => self.writes.is_some_and(|writes| writes.undo),
            Feature::Import => self.writes.is_some_and(|writes| writes.import),
            Feature::Sessions => self.sessions,
            Feature::AiTools => match self.read_only {
                ReadOnly::ByServer { ai_tools } => ai_tools,
                ReadOnly::ByTextCheck => false,
            },
        }
    }

    pub fn passes_text_check(&self, statement: &str) -> bool {
        match self.read_only {
            ReadOnly::ByServer { .. } => true,
            ReadOnly::ByTextCheck => {
                assistant_gate(statement, self.dialect).is_ok()
                    || switches_database(statement, self.dialect)
            }
        }
    }

    pub fn rollback(&self) -> Rollback {
        self.writes
            .map_or(Rollback::RowWritesOnly, |writes| writes.rollback)
    }

    pub fn on_a_server(&self) -> bool {
        match self.address {
            Address::Server { .. } => true,
            Address::File => false,
        }
    }

    pub fn database_is_schema(&self) -> bool {
        match self.layout {
            Layout::Databases => true,
            Layout::DatabasesOfSchemas | Layout::Files => false,
        }
    }

    pub fn has_databases(&self) -> bool {
        match self.layout {
            Layout::DatabasesOfSchemas | Layout::Databases => true,
            Layout::Files => false,
        }
    }

    pub fn session_per_database(&self) -> bool {
        match self.layout {
            Layout::DatabasesOfSchemas => true,
            Layout::Databases | Layout::Files => false,
        }
    }
}

impl Engine {
    pub const fn capabilities(self) -> &'static Capabilities {
        match self {
            Engine::Postgres => &POSTGRES,
            Engine::Cockroach => &COCKROACH,
            Engine::Mysql => &MYSQL,
            Engine::Mariadb => &MARIADB,
            Engine::Tidb => &TIDB,
            Engine::Sqlite => &SQLITE,
        }
    }

    pub fn label(self) -> &'static str {
        self.capabilities().name
    }

    pub fn dialect(self) -> Dialect {
        self.capabilities().dialect
    }

    pub fn default_port(self) -> Option<u16> {
        match self.capabilities().address {
            Address::Server { port, .. } => Some(port),
            Address::File => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Environment {
    #[default]
    Local,
    Dev,
    Staging,
    Prod,
}

impl Environment {
    pub const ALL: [Environment; 4] = [
        Environment::Local,
        Environment::Dev,
        Environment::Staging,
        Environment::Prod,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Environment::Local => "local",
            Environment::Dev => "dev",
            Environment::Staging => "staging",
            Environment::Prod => "prod",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, Ord, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SslMode {
    Disable,
    #[default]
    Prefer,
    Require,
    #[serde(rename = "verify-ca")]
    VerifyCa,
    #[serde(rename = "verify-full")]
    VerifyFull,
}

impl SslMode {
    pub const ALL: [SslMode; 5] = [
        SslMode::Disable,
        SslMode::Prefer,
        SslMode::Require,
        SslMode::VerifyCa,
        SslMode::VerifyFull,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SslMode::Disable => "disable",
            SslMode::Prefer => "prefer",
            SslMode::Require => "require",
            SslMode::VerifyCa => "verify-ca",
            SslMode::VerifyFull => "verify-full",
        }
    }

    pub fn verifies(self) -> bool {
        matches!(self, SslMode::VerifyCa | SslMode::VerifyFull)
    }

    pub fn default_for(host: &str) -> SslMode {
        if is_local_host(host) {
            SslMode::Prefer
        } else {
            SslMode::Require
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Plain,
    Encrypted,
    Verified,
}

pub fn is_local_host(host: &str) -> bool {
    let host = host.trim();
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    host.is_empty()
        || host.starts_with('/')
        || host.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshTunnel {
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub key_path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshFault {
    MissingHost,
    UnsafeHost,
    UnsafeUser,
    SocketTarget,
}

impl fmt::Display for SshFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SshFault::MissingHost => "Enter the SSH host",
            SshFault::UnsafeHost => {
                "The SSH host cannot start with - or contain spaces or shell characters"
            }
            SshFault::UnsafeUser => {
                "The SSH user cannot start with - or contain spaces or shell characters"
            }
            SshFault::SocketTarget => "A socket path cannot be reached through an SSH tunnel",
        })
    }
}

fn harmless(value: &str, refused: &str) -> bool {
    !value.starts_with('-')
        && !value.chars().any(|character| {
            character.is_control() || character.is_whitespace() || refused.contains(character)
        })
}

impl SshTunnel {
    pub fn check(&self) -> Result<(), SshFault> {
        if self.host.is_empty() {
            return Err(SshFault::MissingHost);
        }
        if !harmless(&self.host, "'`\";&<>|(){}$\\") {
            return Err(SshFault::UnsafeHost);
        }
        if !harmless(&self.user, "'`\";&<>|(){}$") {
            return Err(SshFault::UnsafeUser);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ConnectionId(pub Uuid);

impl ConnectionId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for ConnectionId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConnectionProfile {
    pub id: ConnectionId,
    pub name: String,
    pub engine: Engine,
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub database: String,
    pub ssl: SslMode,
    pub ssl_root_cert: String,
    pub ask_password: bool,
    pub environment: Environment,
    pub read_only: bool,
    pub show_all_databases: bool,
    pub ai_access: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ssh: Option<SshTunnel>,
}

impl ConnectionProfile {
    pub fn already_covered_by(&self, saved: &ConnectionProfile) -> bool {
        let port = |profile: &ConnectionProfile| profile.port.or(profile.engine.default_port());
        let tunnel = |profile: &ConnectionProfile| profile.ssh.as_ref().map(|ssh| ssh.host.clone());
        self.engine.dialect() == saved.engine.dialect()
            && self.host.eq_ignore_ascii_case(&saved.host)
            && port(self) == port(saved)
            && self.database == saved.database
            && (self.user.is_empty() || self.user == saved.user)
            && tunnel(self) == tunnel(saved)
    }

    pub fn is_remote(&self) -> bool {
        self.engine.capabilities().on_a_server()
            && (self.ssh.is_some() || !is_local_host(&self.host))
    }

    pub fn for_database(&self, database: &str) -> Self {
        let mut profile = self.clone();
        if !database.is_empty() {
            profile.database = database.to_string();
        }
        profile
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_only_connection_checked_by_text_can_still_change_database() {
        let tidb = Engine::Tidb.capabilities();
        for statement in ["use shop", "USE `shop` ;", "  use shop;"] {
            assert!(tidb.passes_text_check(statement), "{statement}");
        }
        for statement in [
            "use shop; delete from t",
            "use shop delete",
            "use /*! shop */",
            "use 'shop'",
            "use",
            "set @x = 1",
        ] {
            assert!(!tidb.passes_text_check(statement), "{statement}");
        }
    }

    #[test]
    fn a_tunnelled_connection_never_counts_as_local() {
        let mut profile = ConnectionProfile {
            host: "localhost".into(),
            ..Default::default()
        };
        assert!(!profile.is_remote());
        profile.ssh = Some(SshTunnel {
            host: "bastion".into(),
            ..Default::default()
        });
        assert!(profile.is_remote());
    }

    #[test]
    fn ssh_settings_that_could_be_read_as_options_or_shell_text_are_refused() {
        let tunnel = |host: &str, user: &str| SshTunnel {
            host: host.into(),
            user: user.into(),
            ..Default::default()
        };
        for host in ["bastion", "10.0.0.5", "fe80::1%eth0", "my_alias.prod"] {
            assert_eq!(tunnel(host, "deploy").check(), Ok(()), "{host}");
        }
        assert_eq!(tunnel("", "").check(), Err(SshFault::MissingHost));
        for host in ["-oProxyCommand=sh", "a;b", "a b", "$(x)", "a`b`", "a\\b"] {
            assert_eq!(
                tunnel(host, "").check(),
                Err(SshFault::UnsafeHost),
                "{host}"
            );
        }
        for user in ["-l", "a;b", "a b", "$x"] {
            assert_eq!(
                tunnel("bastion", user).check(),
                Err(SshFault::UnsafeUser),
                "{user}"
            );
        }
        assert_eq!(tunnel("bastion", "corp\\deploy").check(), Ok(()));
    }

    #[test]
    fn only_this_machine_counts_as_local() {
        for host in [
            "",
            "localhost",
            "LocalHost",
            " 127.0.0.1 ",
            "127.8.9.10",
            "::1",
            "[::1]",
            "/var/run/postgresql",
        ] {
            assert!(is_local_host(host), "{host}");
            assert_eq!(SslMode::default_for(host), SslMode::Prefer, "{host}");
        }
        for host in [
            "db.internal",
            "10.0.0.5",
            "192.168.1.2",
            "0.0.0.0",
            "localhost.evil.example",
            "127.0.0.1.nip.io",
            "2001:db8::1",
        ] {
            assert!(!is_local_host(host), "{host}");
            assert_eq!(SslMode::default_for(host), SslMode::Require, "{host}");
        }
    }

    #[test]
    fn a_connection_is_recognised_as_already_saved_by_what_it_reaches() {
        let saved = ConnectionProfile {
            host: "db.example.com".into(),
            port: Some(5432),
            user: "app".into(),
            database: "shop".into(),
            ..ConnectionProfile::default()
        };
        let found = ConnectionProfile {
            name: "another name".into(),
            host: "DB.example.com".into(),
            port: None,
            user: String::new(),
            ..saved.clone()
        };
        assert!(found.already_covered_by(&saved));
        let elsewhere = ConnectionProfile {
            database: "other".into(),
            ..found.clone()
        };
        assert!(!elsewhere.already_covered_by(&saved));
        let tunnelled = ConnectionProfile {
            ssh: Some(SshTunnel {
                host: "bastion".into(),
                ..SshTunnel::default()
            }),
            ..found
        };
        assert!(!tunnelled.already_covered_by(&saved));
    }
}
