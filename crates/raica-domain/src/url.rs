use percent_encoding::percent_decode_str;
use url::Url;

use crate::{Engine, SslMode};

#[derive(Clone, PartialEq, Eq)]
pub struct ConnectionUrl {
    pub engine: Engine,
    pub host: String,
    pub port: Option<u16>,
    pub user: String,
    pub password: Option<String>,
    pub database: String,
    pub ssl: Option<SslMode>,
    pub ssl_root_cert: String,
    pub read_only: bool,
    pub ignored: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlFault {
    Unreadable,
    Scheme(String),
    Ssl(String),
    SeveralHosts,
    MissingPath,
}

pub fn looks_like_url(text: &str) -> bool {
    let text = text.trim().to_ascii_lowercase();
    text.contains("://") || text.starts_with("sqlite:")
}

pub fn url_example(engine: Engine) -> &'static str {
    match engine {
        Engine::Postgres => "postgres://user:password@host:5432/database",
        Engine::Cockroach => "cockroach://user:password@host:26257/database",
        Engine::Mysql => "mysql://user:password@host:3306/database",
        Engine::Mariadb => "mariadb://user:password@host:3306/database",
        Engine::Tidb => "tidb://user:password@host:4000/database",
        Engine::Sqlite => "sqlite:///path/to/database.db",
        Engine::Oracle => "oracle://user:password@host:1521/service",
        Engine::Mongo => "mongodb://user:password@host:27017/database",
        Engine::Redis => "redis://user:password@host:6379/0",
    }
}

fn decode(text: &str) -> Result<String, UrlFault> {
    percent_decode_str(text)
        .decode_utf8()
        .map(Into::into)
        .map_err(|_| UrlFault::Unreadable)
}

fn parameters(query: &str) -> Result<Vec<(String, String)>, UrlFault> {
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            Ok((decode(key)?, decode(value)?))
        })
        .collect()
}

fn ssl_mode(value: &str) -> Result<SslMode, UrlFault> {
    match value.to_ascii_lowercase().replace('_', "-").as_str() {
        "disable" | "disabled" => Ok(SslMode::Disable),
        "prefer" | "preferred" => Ok(SslMode::Prefer),
        "require" | "required" => Ok(SslMode::Require),
        "verify-ca" => Ok(SslMode::VerifyCa),
        "verify-full" | "verify-identity" => Ok(SslMode::VerifyFull),
        _ => Err(UrlFault::Ssl(format!("sslmode={value}"))),
    }
}

impl ConnectionUrl {
    pub fn parse(text: &str) -> Result<Self, UrlFault> {
        let text = text.trim();
        let (scheme, rest) = text.split_once(':').ok_or(UrlFault::Unreadable)?;
        let lower = scheme.to_ascii_lowercase();
        let secure = matches!(lower.as_str(), "rediss" | "valkeys");
        let engine = match lower.as_str() {
            "sqlite" => return Self::file(rest),
            "postgres" | "postgresql" => Engine::Postgres,
            "cockroach" | "cockroachdb" => Engine::Cockroach,
            "mysql" => Engine::Mysql,
            "mariadb" => Engine::Mariadb,
            "tidb" => Engine::Tidb,
            "oracle" => Engine::Oracle,
            "mongodb" => Engine::Mongo,
            "redis" | "rediss" | "valkey" | "valkeys" => Engine::Redis,
            _ if rest.starts_with("//") => return Err(UrlFault::Scheme(scheme.into())),
            _ => return Err(UrlFault::Unreadable),
        };
        let mut found = Self::server(engine, text, rest)?;
        if secure {
            found.demand(SslMode::Require);
        }
        Ok(found)
    }

    fn empty(engine: Engine) -> Self {
        Self {
            engine,
            host: String::new(),
            port: None,
            user: String::new(),
            password: None,
            database: String::new(),
            ssl: None,
            ssl_root_cert: String::new(),
            read_only: false,
            ignored: Vec::new(),
        }
    }

    fn file(rest: &str) -> Result<Self, UrlFault> {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut found = Self::empty(Engine::Sqlite);
        found.database = decode(path.strip_prefix("//").unwrap_or(path))?;
        if found.database.is_empty() {
            return Err(UrlFault::MissingPath);
        }
        for (key, value) in parameters(query)? {
            if key == "mode" && value == "ro" {
                found.read_only = true;
            } else {
                found.ignored.push(key);
            }
        }
        Ok(found)
    }

    fn server(engine: Engine, text: &str, rest: &str) -> Result<Self, UrlFault> {
        let rest = rest.strip_prefix("//").ok_or(UrlFault::Unreadable)?;
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let hosts = authority.rsplit('@').next().unwrap_or_default();
        if hosts.contains(',') {
            return Err(UrlFault::SeveralHosts);
        }
        let url = Url::parse(text).map_err(|_| UrlFault::Unreadable)?;
        let query = url.query().unwrap_or_default();
        let password_cut_short = url.fragment().is_some()
            || url.path().contains('@')
            || query
                .split('&')
                .any(|pair| pair.split('=').next().unwrap_or_default().contains('@'));
        if password_cut_short {
            return Err(UrlFault::Unreadable);
        }
        let mut found = Self::empty(engine);
        let host = url.host_str().unwrap_or_default();
        found.host = decode(host.trim_start_matches('[').trim_end_matches(']'))?;
        found.port = url.port();
        found.user = decode(url.username())?;
        found.password = url.password().map(decode).transpose()?;
        found.database = decode(url.path().trim_start_matches('/'))?;
        for (key, value) in parameters(query)? {
            found.parameter(key, value)?;
        }
        found.apply_root_cert();
        Ok(found)
    }

    fn parameter(&mut self, key: String, value: String) -> Result<(), UrlFault> {
        match key.to_ascii_lowercase().as_str() {
            "host" => self.host = value,
            "port" => self.port = Some(value.parse().map_err(|_| UrlFault::Unreadable)?),
            "user" => self.user = value,
            "password" => self.password = Some(value),
            "dbname" => self.database = value,
            "sslmode" | "ssl-mode" | "ssl_mode" => self.demand(ssl_mode(&value)?),
            "ssl" | "tls" | "requiressl" | "usessl" => match value.to_ascii_lowercase().as_str() {
                "true" | "1" => self.demand(SslMode::Require),
                "false" | "0" => self.ignored.push(key),
                _ => return Err(UrlFault::Ssl(format!("{key}={value}"))),
            },
            "sslaccept" if value.eq_ignore_ascii_case("strict") => self.demand(SslMode::VerifyFull),
            "sslrootcert" | "ssl-ca" | "ssl_ca" => self.ssl_root_cert = value,
            _ => self.ignored.push(key),
        }
        Ok(())
    }

    fn demand(&mut self, mode: SslMode) {
        self.ssl = self.ssl.max(Some(mode));
    }

    fn apply_root_cert(&mut self) {
        if self.ssl_root_cert == "system" {
            self.ssl_root_cert.clear();
            self.demand(SslMode::VerifyFull);
        } else if !self.ssl_root_cert.is_empty() {
            match self.ssl {
                None | Some(SslMode::Require) => self.ssl = Some(SslMode::VerifyCa),
                Some(mode) if mode.verifies() => {}
                Some(_) => {
                    self.ssl_root_cert.clear();
                    self.ignored.push("sslrootcert".into());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> ConnectionUrl {
        match ConnectionUrl::parse(text) {
            Ok(url) => url,
            Err(fault) => panic!("{text}: {fault:?}"),
        }
    }

    fn fault(text: &str) -> Option<UrlFault> {
        ConnectionUrl::parse(text).err()
    }

    #[test]
    fn a_url_fills_every_part_of_a_connection() {
        let url = parse("postgres://app:s%40c%3Aret@db.example.com:6543/shop?sslmode=require");
        assert_eq!(url.engine, Engine::Postgres);
        assert_eq!(url.host, "db.example.com");
        assert_eq!(url.port, Some(6543));
        assert_eq!(url.user, "app");
        assert_eq!(url.password.as_deref(), Some("s@c:ret"));
        assert_eq!(url.database, "shop");
        assert_eq!(url.ssl, Some(SslMode::Require));
        assert!(url.ignored.is_empty());
    }

    #[test]
    fn the_sample_url_of_every_engine_reads_back_as_that_engine() {
        for engine in Engine::ALL {
            let url = parse(url_example(engine));
            assert_eq!(url.engine, engine);
            assert_eq!(url.port, engine.default_port(), "{engine:?}");
        }
    }

    #[test]
    fn every_listed_scheme_is_understood() {
        assert_eq!(parse("postgresql://h/d").engine, Engine::Postgres);
        assert_eq!(parse("mysql://h/d").engine, Engine::Mysql);
        assert_eq!(parse("MariaDB://h/d").engine, Engine::Mariadb);
        assert_eq!(parse("cockroach://h/d").engine, Engine::Cockroach);
        assert_eq!(parse("tidb://h/d").engine, Engine::Tidb);
        assert_eq!(parse("cockroachdb://h/d").engine, Engine::Cockroach);
        assert_eq!(parse("sqlite:///tmp/a%20b.db").database, "/tmp/a b.db");
        assert_eq!(parse("sqlite:data/app.db").database, "data/app.db");
        assert_eq!(parse("sqlite:/srv/app.db").database, "/srv/app.db");
        assert!(parse("sqlite:app.db?mode=ro").read_only);
    }

    #[test]
    fn ipv6_socket_and_query_addresses_are_read() {
        assert_eq!(parse("postgres://u@[::1]:5433/d").host, "::1");
        assert_eq!(
            parse("postgres://%2Fvar%2Frun%2Fpostgresql/d").host,
            "/var/run/postgresql"
        );
        let url = parse("postgresql:///d?host=db.example.com&user=a+b%40corp&password=x+y");
        assert_eq!(url.host, "db.example.com");
        assert_eq!(url.user, "a+b@corp");
        assert_eq!(url.password.as_deref(), Some("x+y"));
    }

    #[test]
    fn the_tls_level_a_url_asks_for_is_never_lowered() {
        let ssl = |query: &str| parse(&format!("mysql://h/d?{query}")).ssl;
        assert_eq!(ssl("ssl-mode=VERIFY_IDENTITY"), Some(SslMode::VerifyFull));
        assert_eq!(ssl("sslmode=verify-ca"), Some(SslMode::VerifyCa));
        assert_eq!(ssl("sslmode=disable"), Some(SslMode::Disable));
        assert_eq!(ssl("sslmode=disable&ssl=true"), Some(SslMode::Require));
        assert_eq!(
            ssl("sslmode=verify-full&sslmode=prefer"),
            Some(SslMode::VerifyFull)
        );
        assert_eq!(ssl("sslaccept=strict"), Some(SslMode::VerifyFull));
        assert_eq!(ssl("sslrootcert=/ca.crt"), Some(SslMode::VerifyCa));
        assert_eq!(
            ssl("sslmode=require&sslrootcert=/ca.crt"),
            Some(SslMode::VerifyCa)
        );
        assert_eq!(
            ssl("sslmode=prefer&sslrootcert=system"),
            Some(SslMode::VerifyFull)
        );
        assert_eq!(ssl(""), None);
    }

    #[test]
    fn what_cannot_be_honoured_is_refused_or_listed() {
        assert_eq!(
            fault("postgres://h/d?sslmode=allow"),
            Some(UrlFault::Ssl("sslmode=allow".into()))
        );
        assert_eq!(
            fault("mysql://h/d?ssl=%7B%7D"),
            Some(UrlFault::Ssl("ssl={}".into()))
        );
        assert_eq!(
            fault("memcached://h/0"),
            Some(UrlFault::Scheme("memcached".into()))
        );
        assert_eq!(parse("redis://h/0").engine, Engine::Redis);
        assert_eq!(
            fault("postgres://a:5432,b:5432/d"),
            Some(UrlFault::SeveralHosts)
        );
        assert_eq!(fault("sqlite:"), Some(UrlFault::MissingPath));
        assert_eq!(fault("db.example.com:5432"), Some(UrlFault::Unreadable));
        let url = parse("postgres://h/d?channel_binding=require&sslpassword=hidden");
        assert_eq!(url.ignored, ["channel_binding", "sslpassword"]);
    }

    #[test]
    fn an_unencoded_password_is_never_read_as_an_address() {
        for password in ["12#x", "12?x", "12/x", "pa#ss", "pa?ss", "pa/ss"] {
            let text = format!("postgres://app:{password}@db.example.com/shop");
            assert_eq!(fault(&text), Some(UrlFault::Unreadable), "{password}");
        }
        assert_eq!(
            parse("postgres://app:a@b@h/d").password.as_deref(),
            Some("a@b")
        );
    }

    #[test]
    fn only_text_with_a_scheme_is_taken_for_a_url() {
        assert!(looks_like_url(" postgres://h/d "));
        assert!(looks_like_url("SQLite:app.db"));
        assert!(!looks_like_url("db.example.com"));
        assert!(!looks_like_url("::1"));
    }
}
