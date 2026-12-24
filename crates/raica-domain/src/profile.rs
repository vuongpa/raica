use std::{fmt, net::IpAddr};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sql::Dialect;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    #[default]
    Postgres,
    Mysql,
    Sqlite,
}

impl Engine {
    pub const ALL: [Engine; 3] = [Engine::Postgres, Engine::Mysql, Engine::Sqlite];

    pub fn label(self) -> &'static str {
        match self {
            Engine::Postgres => "PostgreSQL",
            Engine::Mysql => "MySQL",
            Engine::Sqlite => "SQLite",
        }
    }

    pub fn dialect(self) -> Dialect {
        match self {
            Engine::Postgres => Dialect::Postgres,
            Engine::Mysql => Dialect::Mysql,
            Engine::Sqlite => Dialect::Sqlite,
        }
    }

    pub fn default_port(self) -> Option<u16> {
        match self {
            Engine::Postgres => Some(5432),
            Engine::Mysql => Some(3306),
            Engine::Sqlite => None,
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
        self.engine == saved.engine
            && self.host.eq_ignore_ascii_case(&saved.host)
            && port(self) == port(saved)
            && self.database == saved.database
            && (self.user.is_empty() || self.user == saved.user)
            && tunnel(self) == tunnel(saved)
    }

    pub fn is_remote(&self) -> bool {
        self.engine != Engine::Sqlite && (self.ssh.is_some() || !is_local_host(&self.host))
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
