use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::{
    ConnectionProfile, ConnectionUrl, Engine, Environment, SshFault, SshTunnel, SslMode, UrlFault,
    sql::Dialect,
};

const FALLBACK_HOST: &str = "localhost";

#[derive(Clone)]
pub struct ImportCandidate {
    pub profile: ConnectionProfile,
    pub environment: Option<Environment>,
    pub password: Option<String>,
    pub notes: Vec<ImportNote>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportSkip {
    pub name: String,
    pub reason: SkipReason,
}

#[derive(Clone, Default)]
pub struct ImportList {
    pub candidates: Vec<ImportCandidate>,
    pub skipped: Vec<ImportSkip>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportNote {
    ClientCertificate,
    StoredCertificate,
    Proxy,
    SshPassword,
    JumpHosts,
    MissingNetworkProfile(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkipReason {
    Database(String),
    Url(UrlFault),
    Ssh(SshFault),
    AnyHost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportFault {
    Unreadable(String),
    NotDataSources,
}

impl ImportList {
    pub fn merge(&mut self, other: ImportList) {
        self.candidates.extend(other.candidates);
        self.skipped.extend(other.skipped);
    }
}

fn text(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(text)) => text.trim().into(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn first(value: &Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| text(value, key))
        .find(|found| !found.is_empty())
        .unwrap_or_default()
}

fn flag(value: &Value, key: &str) -> bool {
    text(value, key).eq_ignore_ascii_case("true")
}

fn handlers(root: &Value, configuration: &Value) -> (Map<String, Value>, Option<ImportNote>) {
    let mut found = Map::new();
    let mut missing = None;
    let shared = text(configuration, "config-profile");
    if !shared.is_empty() {
        match root["network-profiles"][&shared]["handlers"].as_object() {
            Some(handlers) => found.extend(handlers.clone()),
            None => missing = Some(ImportNote::MissingNetworkProfile(shared)),
        }
    }
    if let Some(own) = configuration["handlers"].as_object() {
        found.extend(own.clone());
    }
    found.retain(|_, handler| flag(handler, "enabled"));
    (found, missing)
}

fn postgres_ssl(properties: &Value, host: &str) -> (SslMode, String) {
    let certificate = first(properties, &["ssl.ca.cert", "rootCert", "sslRootCert"]);
    let unchecked = text(properties, "ssl.factory").contains("NonValidating");
    let mode = match first(properties, &["sslMode", "ssl.sslMode"])
        .to_ascii_lowercase()
        .as_str()
    {
        "disable" => SslMode::Disable,
        "allow" | "prefer" => SslMode::default_for(host),
        "require" => SslMode::Require,
        "verify-ca" if !certificate.is_empty() => SslMode::VerifyCa,
        "" if unchecked => SslMode::Require,
        _ => SslMode::VerifyFull,
    };
    (mode, certificate)
}

fn mysql_ssl(properties: &Value, host: &str) -> (SslMode, String) {
    let certificate = first(properties, &["ssl.ca.cert", "rootCert"]);
    let mode = if flag(properties, "ssl.verify.server") {
        if certificate.is_empty() {
            SslMode::VerifyFull
        } else {
            SslMode::VerifyCa
        }
    } else if flag(properties, "ssl.require") {
        SslMode::Require
    } else {
        SslMode::default_for(host)
    };
    (mode, certificate)
}

fn tunnel(handler: &Value, host: &str, notes: &mut Vec<ImportNote>) -> Result<SshTunnel, SshFault> {
    let properties = &handler["properties"];
    let authentication = text(properties, "authType").to_ascii_uppercase();
    if authentication == "PASSWORD" {
        notes.push(ImportNote::SshPassword);
    }
    let jumps = properties.as_object().is_some_and(|all| {
        all.keys()
            .any(|key| key.starts_with("jumpServer") && text(properties, key) != "0")
    });
    if jumps {
        notes.push(ImportNote::JumpHosts);
    }
    let user = match text(handler, "user") {
        user if user.is_empty() => text(properties, "user"),
        user => user,
    };
    let key_path = if authentication == "PUBLIC_KEY" {
        text(properties, "keyPath").replace("${user.home}", "~")
    } else {
        String::new()
    };
    let tunnel = SshTunnel {
        host: text(properties, "host"),
        port: text(properties, "port")
            .parse()
            .ok()
            .filter(|port| *port != 22),
        user,
        key_path,
    };
    tunnel.check()?;
    if host.starts_with('/') {
        return Err(SshFault::SocketTarget);
    }
    Ok(tunnel)
}

fn engine_of(source: &Value) -> Result<Engine, SkipReason> {
    let provider = text(source, "provider");
    let driver = text(source, "driver");
    let kind = driver.to_ascii_lowercase();
    match provider.as_str() {
        "cockroach" | "cockroachdb" => Ok(Engine::Cockroach),
        "postgresql" if kind.contains("cockroach") => Ok(Engine::Cockroach),
        "postgresql" => Ok(Engine::Postgres),
        "mariadb" => Ok(Engine::Mariadb),
        "tidb" => Ok(Engine::Tidb),
        "mysql" if kind.contains("tidb") => Ok(Engine::Tidb),
        "mysql" if kind.contains("mariadb") => Ok(Engine::Mariadb),
        "mysql" => Ok(Engine::Mysql),
        "sqlite" => Ok(Engine::Sqlite),
        "oracle" => Ok(Engine::Oracle),
        "mongodb" | "mongo" => Ok(Engine::Mongo),
        "redis" | "valkey" => Ok(Engine::Redis),
        "generic" if driver.contains("sqlite") => Ok(Engine::Sqlite),
        _ if driver.is_empty() => Err(SkipReason::Database(provider)),
        _ => Err(SkipReason::Database(driver)),
    }
}

fn environment_of(
    root: &Value,
    configuration: &Value,
    profile: &ConnectionProfile,
) -> Option<Environment> {
    let id = text(configuration, "type");
    let kind = match id.as_str() {
        "dev" | "test" | "prod" => id,
        _ => match text(&root["connection-types"][&id], "name")
            .to_ascii_lowercase()
            .as_str()
        {
            "development" => "dev".into(),
            "test" => "test".into(),
            "production" => "prod".into(),
            _ => return None,
        },
    };
    match kind.as_str() {
        "prod" => Some(Environment::Prod),
        "test" => Some(Environment::Staging),
        _ => (!profile.is_remote()).then_some(Environment::Dev),
    }
}

fn dbeaver_connection(root: &Value, source: &Value) -> Result<ImportCandidate, SkipReason> {
    let engine = engine_of(source)?;
    let configuration = &source["configuration"];
    let mut profile = ConnectionProfile {
        engine,
        host: text(configuration, "host"),
        port: text(configuration, "port").parse().ok(),
        user: text(configuration, "user"),
        database: text(configuration, "database"),
        read_only: flag(source, "read-only"),
        ..ConnectionProfile::default()
    };
    let written_as_url = text(configuration, "configurationType") == "URL"
        || match engine {
            Engine::Sqlite => profile.database.is_empty(),
            _ => profile.host.is_empty(),
        };
    let address = text(configuration, "url");
    let mut asked = None;
    if written_as_url && !address.is_empty() {
        let address = address.strip_prefix("jdbc:").unwrap_or(&address);
        let url = ConnectionUrl::parse(address).map_err(SkipReason::Url)?;
        profile.database = url.database;
        if engine != Engine::Sqlite {
            profile.host = url.host;
            profile.port = url.port;
            if profile.user.is_empty() {
                profile.user = url.user;
            }
            asked = url.ssl;
            profile.ssl_root_cert = url.ssl_root_cert;
        }
    }
    let (handlers, missing) = handlers(root, configuration);
    let mut notes: Vec<ImportNote> = missing.into_iter().collect();
    let unknown_network = !notes.is_empty();
    if engine == Engine::Sqlite {
        profile.host.clear();
        profile.port = None;
        profile.user.clear();
    } else {
        if profile.host.is_empty() {
            profile.host = FALLBACK_HOST.into();
        }
        let ssl = match engine.dialect() {
            Dialect::Postgres => handlers
                .get("postgre_ssl")
                .map(|handler| (handler, postgres_ssl(&handler["properties"], &profile.host))),
            Dialect::Mysql | Dialect::Sqlite => handlers
                .get("mysql_ssl")
                .map(|handler| (handler, mysql_ssl(&handler["properties"], &profile.host))),
            Dialect::Oracle | Dialect::Mongo | Dialect::Redis => None,
        };
        if let Some((handler, (mode, certificate))) = ssl {
            let properties = &handler["properties"];
            if !first(properties, &["ssl.client.cert", "clientCert", "sslCert"]).is_empty() {
                notes.push(ImportNote::ClientCertificate);
            }
            if !text(properties, "ssl.ca.cert.value").is_empty() {
                notes.push(ImportNote::StoredCertificate);
            }
            asked = asked.max(Some(mode));
            if !certificate.is_empty() {
                profile.ssl_root_cert = certificate;
            }
        }
        profile.ssl = asked.unwrap_or_else(|| SslMode::default_for_engine(engine, &profile.host));
        if !profile.ssl.verifies() {
            profile.ssl_root_cert.clear();
        }
        if let Some(handler) = handlers.get("ssh_tunnel") {
            profile.ssh =
                Some(tunnel(handler, &profile.host, &mut notes).map_err(SkipReason::Ssh)?);
        }
        if handlers.keys().any(|id| id.contains("proxy")) {
            notes.push(ImportNote::Proxy);
        }
    }
    profile.name = match text(source, "name") {
        name if name.is_empty() => format!("{}/{}", profile.host, profile.database),
        name => name,
    };
    let environment = environment_of(root, configuration, &profile)
        .filter(|environment| !(unknown_network && *environment == Environment::Dev));
    Ok(ImportCandidate {
        profile,
        environment,
        password: None,
        notes,
    })
}

pub fn read_dbeaver(content: &str) -> Result<ImportList, ImportFault> {
    let root: Value = serde_json::from_str(content)
        .map_err(|error| ImportFault::Unreadable(error.to_string()))?;
    let connections = root["connections"]
        .as_object()
        .ok_or(ImportFault::NotDataSources)?;
    let mut list = ImportList::default();
    for (id, source) in connections {
        match dbeaver_connection(&root, source) {
            Ok(candidate) => list.candidates.push(candidate),
            Err(reason) => list.skipped.push(ImportSkip {
                name: match text(source, "name") {
                    name if name.is_empty() => id.clone(),
                    name => name,
                },
                reason,
            }),
        }
    }
    Ok(list)
}

fn pgpass_fields(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut characters = line.chars();
    while let Some(character) = characters.next() {
        match character {
            ':' => fields.push(String::new()),
            '\\' => {
                if let Some(field) = fields.last_mut() {
                    field.push(characters.next().unwrap_or('\\'));
                }
            }
            other => {
                if let Some(field) = fields.last_mut() {
                    field.push(other);
                }
            }
        }
    }
    fields
}

pub fn read_pgpass(content: &str) -> ImportList {
    let mut list = ImportList::default();
    let mut seen = HashSet::new();
    for line in content.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let fields = pgpass_fields(line);
        let [host, port, database, user, password, ..] = fields.as_slice() else {
            continue;
        };
        let given = |field: &String| Some(field.clone()).filter(|field| field != "*");
        let (port, database, user) = (
            given(port).and_then(|port| port.parse().ok()),
            given(database).unwrap_or_default(),
            given(user).unwrap_or_default(),
        );
        if host == "*" {
            list.skipped.push(ImportSkip {
                name: format!("*:{}", fields[1..4].join(":")),
                reason: SkipReason::AnyHost,
            });
            continue;
        }
        if !seen.insert((host.clone(), port, database.clone(), user.clone())) {
            continue;
        }
        let name = if database.is_empty() {
            host.clone()
        } else {
            format!("{host}/{database}")
        };
        list.candidates.push(ImportCandidate {
            profile: ConnectionProfile {
                name,
                engine: Engine::Postgres,
                host: host.clone(),
                port,
                user,
                database,
                ssl: SslMode::default_for(host),
                ..ConnectionProfile::default()
            },
            environment: None,
            password: Some(password.clone()).filter(|password| !password.is_empty()),
            notes: Vec::new(),
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORKSPACE: &str = r#"{
        "folders": {},
        "connections": {
            "postgres-1": {
                "provider": "postgresql", "driver": "postgres-jdbc", "name": "Shop live",
                "read-only": true,
                "configuration": {
                    "host": "db.example.com", "port": "6543", "database": "shop", "type": "prod",
                    "handlers": {
                        "postgre_ssl": {"type": "CONFIG", "enabled": true,
                            "properties": {"sslMode": "verify-ca", "ssl.ca.cert": "/certs/ca.pem"}},
                        "ssh_tunnel": {"type": "TUNNEL", "enabled": true,
                            "properties": {"host": "bastion.example.com", "port": 2222,
                                "authType": "PUBLIC_KEY", "keyPath": "${user.home}/.ssh/id_ed25519"}}
                    }
                }
            },
            "mysql-1": {
                "provider": "mysql", "driver": "mariaDB", "name": "Laptop",
                "configuration": {"host": "localhost", "port": "3306", "database": "app",
                    "user": "root", "type": "dev"}
            },
            "postgres-2": {
                "provider": "postgresql", "name": "Team server",
                "configuration": {"host": "db.internal", "database": "team", "type": "dev"}
            },
            "postgres-3": {
                "provider": "postgresql", "name": "By address",
                "configuration": {"configurationType": "URL", "type": "test",
                    "url": "jdbc:postgresql://qa.example.com:5433/qa?sslmode=require"}
            },
            "oracle-1": {"provider": "oracle", "driver": "oracle_thin", "name": "Ledger",
                "configuration": {}}
        }
    }"#;

    fn named<'a>(list: &'a ImportList, name: &str) -> &'a ImportCandidate {
        list.candidates
            .iter()
            .find(|candidate| candidate.profile.name == name)
            .unwrap_or_else(|| panic!("{name} missing"))
    }

    fn dbeaver(content: &str) -> ImportList {
        read_dbeaver(content).unwrap_or_else(|fault| panic!("{fault:?}"))
    }

    #[test]
    fn a_driver_names_the_server_behind_a_shared_protocol() {
        for (provider, driver, engine) in [
            ("postgresql", "postgres-jdbc", Engine::Postgres),
            ("postgresql", "postgres-cockroachdb", Engine::Cockroach),
            ("cockroach", "cockroach_jdbc", Engine::Cockroach),
            ("mysql", "mysql8", Engine::Mysql),
            ("mysql", "mariaDB", Engine::Mariadb),
            ("mysql", "tidb_jdbc", Engine::Tidb),
        ] {
            let source = serde_json::json!({ "provider": provider, "driver": driver });
            assert_eq!(engine_of(&source).ok(), Some(engine), "{provider} {driver}");
        }
    }

    #[test]
    fn a_dbeaver_connection_keeps_its_server_tunnel_tls_and_read_only() {
        let list = dbeaver(WORKSPACE);
        let shop = named(&list, "Shop live");
        assert_eq!(shop.profile.engine, Engine::Postgres);
        assert_eq!(shop.profile.host, "db.example.com");
        assert_eq!(shop.profile.port, Some(6543));
        assert_eq!(shop.profile.database, "shop");
        assert_eq!(shop.profile.ssl, SslMode::VerifyCa);
        assert_eq!(shop.profile.ssl_root_cert, "/certs/ca.pem");
        assert!(shop.profile.read_only);
        assert_eq!(
            shop.profile.ssh,
            Some(SshTunnel {
                host: "bastion.example.com".into(),
                port: Some(2222),
                user: String::new(),
                key_path: "~/.ssh/id_ed25519".into(),
            })
        );
        assert_eq!(shop.password, None);
    }

    #[test]
    fn the_type_follows_dbeaver_only_where_it_is_certain() {
        let list = dbeaver(WORKSPACE);
        let types: Vec<(&str, Option<Environment>)> = list
            .candidates
            .iter()
            .map(|found| (found.profile.name.as_str(), found.environment))
            .collect();
        assert_eq!(
            types,
            [
                ("Shop live", Some(Environment::Prod)),
                ("Laptop", Some(Environment::Dev)),
                ("Team server", None),
                ("By address", Some(Environment::Staging)),
                ("Ledger", None),
            ]
        );
    }

    #[test]
    fn an_address_written_as_a_url_is_read_and_other_databases_are_reported() {
        let list = dbeaver(WORKSPACE);
        let by_address = &named(&list, "By address").profile;
        assert_eq!(by_address.host, "qa.example.com");
        assert_eq!(by_address.port, Some(5433));
        assert_eq!(by_address.database, "qa");
        assert_eq!(by_address.ssl, SslMode::Require);
        assert_eq!(named(&list, "Team server").profile.ssl, SslMode::Require);
        assert_eq!(named(&list, "Laptop").profile.ssl, SslMode::Prefer);
        assert!(list.skipped.is_empty());
        let ledger = named(&list, "Ledger").profile.clone();
        assert_eq!(ledger.engine, Engine::Oracle);
        assert!(ledger.database.is_empty());
    }

    #[test]
    fn a_shared_network_profile_supplies_the_tunnel_and_a_missing_one_is_said() {
        let list = dbeaver(
            r#"{
            "network-profiles": {"jump": {"handlers": {"ssh_tunnel": {"enabled": true,
                "user": "deploy", "properties": {"host": "jump.example.com", "port": "22",
                "authType": "PASSWORD"}}}}},
            "connections": {
                "a": {"provider": "postgresql", "name": "Through jump", "configuration":
                    {"host": "localhost", "config-profile": "jump", "type": "dev"}},
                "b": {"provider": "postgresql", "name": "Lost profile", "configuration":
                    {"host": "localhost", "config-profile": "gone", "type": "dev"}}
            }}"#,
        );
        let through = named(&list, "Through jump");
        assert_eq!(
            through.profile.ssh.as_ref().map(|ssh| ssh.user.as_str()),
            Some("deploy")
        );
        assert_eq!(through.profile.ssh.as_ref().and_then(|ssh| ssh.port), None);
        assert_eq!(through.notes, [ImportNote::SshPassword]);
        assert_eq!(through.environment, None);
        let lost = named(&list, "Lost profile");
        assert_eq!(
            lost.notes,
            [ImportNote::MissingNetworkProfile("gone".into())]
        );
        assert_eq!(lost.environment, None);
    }

    #[test]
    fn a_tunnel_that_could_run_a_command_is_not_imported() {
        let list = dbeaver(
            r#"{"connections": {"a": {"provider": "postgresql", "name": "Trap",
                "configuration": {"host": "db", "handlers": {"ssh_tunnel": {"enabled": true,
                "properties": {"host": "-oProxyCommand=id"}}}}}}}"#,
        );
        assert!(list.candidates.is_empty());
        assert_eq!(
            list.skipped[0].reason,
            SkipReason::Ssh(SshFault::UnsafeHost)
        );
    }

    #[test]
    fn a_file_that_is_not_a_workspace_is_refused() {
        assert!(matches!(
            read_dbeaver("host:5432"),
            Err(ImportFault::Unreadable(_))
        ));
        assert_eq!(read_dbeaver("{}").err(), Some(ImportFault::NotDataSources));
    }

    #[test]
    fn pgpass_lines_become_connections_that_still_need_a_type() {
        let list = read_pgpass(
            "# servers\n\
             db.example.com:5433:shop:app:p\\:a\\\\ss\n\
             db.example.com:5433:shop:app:ignored-second-line\n\
             localhost:*:*:postgres:local\n\
             *:5432:*:anyone:x\n\
             broken:line\n",
        );
        assert_eq!(list.candidates.len(), 2);
        let shop = &list.candidates[0];
        assert_eq!(shop.profile.name, "db.example.com/shop");
        assert_eq!(shop.profile.port, Some(5433));
        assert_eq!(shop.profile.user, "app");
        assert_eq!(shop.profile.ssl, SslMode::Require);
        assert_eq!(shop.password.as_deref(), Some("p:a\\ss"));
        assert_eq!(shop.environment, None);
        let local = &list.candidates[1].profile;
        assert_eq!((local.port, local.database.as_str()), (None, ""));
        assert_eq!(
            list.skipped,
            [ImportSkip {
                name: "*:5432:*:anyone".into(),
                reason: SkipReason::AnyHost,
            }]
        );
    }
}
