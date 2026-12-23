mod catalog;
mod rows;

use std::sync::Arc;

use async_trait::async_trait;
use mysql_async::{
    Conn, DriverError, Error as MysqlError, Opts, OptsBuilder, SslOpts, consts::StatusFlags,
    prelude::Queryable,
};
use raica_domain::{
    ConnectionProfile, Driver, Engine, Error, Outcome, Result, Session, SslMode, TableRef,
    TableStructure, TableSummary, Transport,
    sql::{Risk, quote_identifier, risk_of, statements},
};

use crate::{
    link::{Connector, Interrupter, Link, LinkTransaction, Opened},
    session::ManagedSession,
    tls,
};

const READ_ONLY_VIOLATION: u16 = 1792;
const NAME_THAT_TRIPS_THE_SKIP: &str = "NotValidForName";

pub(crate) struct MysqlDriver;

#[async_trait]
impl Driver for MysqlDriver {
    fn engine(&self) -> Engine {
        Engine::Mysql
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let connector = MysqlConnector {
            options: options(profile, password),
            host: profile.host.trim().to_string(),
            ssl: profile.ssl,
            root_cert: profile.ssl_root_cert.clone(),
        };
        ManagedSession::connect(connector, profile).await
    }
}

fn options(profile: &ConnectionProfile, password: Option<&str>) -> OptsBuilder {
    let given = |value: &str| Some(value.trim().to_string()).filter(|value| !value.is_empty());
    OptsBuilder::default()
        .ip_or_hostname(given(&profile.host).unwrap_or_else(|| "localhost".into()))
        .tcp_port(profile.port.unwrap_or(3306))
        .user(Some(given(&profile.user).unwrap_or_else(|| "root".into())))
        .pass(password)
        .db_name(given(&profile.database))
        .prefer_socket(false)
        .client_found_rows(true)
}

struct MysqlConnector {
    options: OptsBuilder,
    host: String,
    ssl: SslMode,
    root_cert: String,
}

impl MysqlConnector {
    fn tls_options(&self) -> Result<SslOpts> {
        if !self.ssl.verifies() {
            return Ok(SslOpts::default()
                .with_danger_accept_invalid_certs(true)
                .with_danger_skip_domain_validation(true));
        }
        let roots = tls::root_certificates(self.ssl, &self.root_cert)?
            .into_iter()
            .map(|certificate| certificate.to_vec().into())
            .collect();
        let verified = SslOpts::default()
            .with_disable_built_in_roots(true)
            .with_root_certs(roots);
        Ok(if self.ssl == SslMode::VerifyCa {
            verified
                .with_danger_skip_domain_validation(true)
                .with_danger_tls_hostname_override(Some(NAME_THAT_TRIPS_THE_SKIP))
        } else {
            verified
        })
    }

    fn transport(&self, options: &Opts) -> Transport {
        if options.ssl_opts().is_none() {
            Transport::Plain
        } else if self.ssl.verifies() {
            Transport::Verified
        } else {
            Transport::Encrypted
        }
    }

    async fn dial(&self, tls: Option<SslOpts>) -> std::result::Result<(Conn, Opts), MysqlError> {
        let plain = || Opts::from(self.options.clone());
        let preferred = match tls {
            Some(tls) => self.options.clone().ssl_opts(tls).into(),
            None => plain(),
        };
        match Conn::new(preferred.clone()).await {
            Err(MysqlError::Driver(DriverError::NoClientSslFlagFromServer))
                if self.ssl == SslMode::Prefer =>
            {
                Ok((Conn::new(plain()).await?, plain()))
            }
            connected => Ok((connected?, preferred)),
        }
    }

    async fn configure(&self, connection: &mut Conn) -> std::result::Result<(), MysqlError> {
        connection
            .query_drop("SET SESSION sql_mode = REPLACE(@@sql_mode, 'NO_BACKSLASH_ESCAPES', '')")
            .await
    }
}

#[async_trait]
impl Connector for MysqlConnector {
    fn engine(&self) -> Engine {
        Engine::Mysql
    }

    async fn open(&self) -> Result<Opened> {
        let failed = |error: MysqlError| {
            tls::rejection(&error, &self.host)
                .unwrap_or_else(|| Error::Connection(describe(&error)))
        };
        let tls = match self.ssl {
            SslMode::Disable => None,
            _ => Some(self.tls_options()?),
        };
        let (mut connection, options) = self.dial(tls).await.map_err(failed)?;
        self.configure(&mut connection).await.map_err(failed)?;
        let transport = Some(self.transport(&options));
        let interrupter = Arc::new(MysqlInterrupter {
            options,
            thread: connection.id(),
        });
        let link = Box::new(MysqlLink {
            connection,
            read_only: false,
            broken: false,
        });
        Ok(Opened {
            link,
            interrupter,
            transport,
        })
    }
}

struct MysqlInterrupter {
    options: Opts,
    thread: u32,
}

#[async_trait]
impl Interrupter for MysqlInterrupter {
    async fn interrupt(&self) {
        if let Ok(mut killer) = Conn::new(self.options.clone()).await {
            let _ = killer
                .query_drop(format!("KILL QUERY {}", self.thread))
                .await;
            let _ = killer.disconnect().await;
        }
    }
}

fn describe(error: &MysqlError) -> String {
    match error {
        MysqlError::Server(server) => server.message.clone(),
        other => other.to_string(),
    }
}

struct MysqlLink {
    connection: Conn,
    read_only: bool,
    broken: bool,
}

impl MysqlLink {
    fn failure(&mut self, error: MysqlError) -> Error {
        self.broken |= error.is_fatal();
        match &error {
            MysqlError::Server(server) if self.read_only && server.code == READ_ONLY_VIOLATION => {
                Error::ReadOnly
            }
            _ if error.is_fatal() => Error::Connection(describe(&error)),
            _ => Error::Query(describe(&error)),
        }
    }

    async fn command(&mut self, statement: &str) -> Result<()> {
        self.connection
            .query_drop(statement)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn read(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        rows::read(&mut self.connection, statement, max_rows)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn bounded(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        let limit = u64::try_from(max_rows)
            .unwrap_or(u64::MAX)
            .saturating_add(1);
        self.command(&format!("SET SESSION sql_select_limit = {limit}"))
            .await?;
        let outcome = self.read(statement, max_rows).await;
        if self
            .command("SET SESSION sql_select_limit = DEFAULT")
            .await
            .is_err()
        {
            self.broken = true;
        }
        outcome
    }
}

fn selects(statement: &str) -> bool {
    let ranges = statements(statement, Engine::Mysql);
    let [range] = ranges.as_slice() else {
        return false;
    };
    let head = statement[range.clone()]
        .trim_start_matches(|c: char| c == '(' || c.is_whitespace())
        .to_ascii_uppercase();
    (head.starts_with("SELECT") || head.starts_with("WITH"))
        && risk_of(statement, Engine::Mysql) == Risk::Read
}

#[async_trait]
impl Link for MysqlLink {
    async fn is_alive(&mut self) -> bool {
        !self.broken && self.connection.ping().await.is_ok()
    }

    async fn databases(&mut self) -> Result<Vec<String>> {
        self.schemas().await
    }

    async fn schemas(&mut self) -> Result<Vec<String>> {
        catalog::schemas(&mut self.connection)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn tables(&mut self, schema: &str) -> Result<Vec<TableSummary>> {
        catalog::tables(&mut self.connection, schema)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn structure(&mut self, table: &TableRef) -> Result<TableStructure> {
        catalog::structure(&mut self.connection, table)
            .await
            .map_err(|error| self.failure(error))?
            .ok_or_else(|| {
                Error::Query(format!(
                    "Table '{}.{}' doesn't exist",
                    table.schema, table.name
                ))
            })
    }

    async fn query(&mut self, statement: &str, max_rows: usize) -> Result<Outcome> {
        if selects(statement) {
            self.bounded(statement, max_rows).await
        } else {
            self.read(statement, max_rows).await
        }
    }

    async fn run(&mut self, statement: &str) -> Result<u64> {
        self.command(statement).await?;
        Ok(self.connection.affected_rows())
    }

    async fn unwritable_columns(&mut self, table: &TableRef) -> Result<Vec<String>> {
        catalog::bit_columns(&mut self.connection, table)
            .await
            .map_err(|error| self.failure(error))
    }

    async fn transaction_status(
        &mut self,
        _expected: LinkTransaction,
        _failed: bool,
    ) -> Result<LinkTransaction> {
        self.connection
            .ping()
            .await
            .map_err(|error| self.failure(error))?;
        let inside = self.connection.last_ok_packet().is_some_and(|packet| {
            packet
                .status_flags()
                .contains(StatusFlags::SERVER_STATUS_IN_TRANS)
        });
        Ok(if inside {
            LinkTransaction::Active
        } else {
            LinkTransaction::Idle
        })
    }

    async fn set_read_only(&mut self, read_only: bool) -> Result<()> {
        let access = if read_only { "ONLY" } else { "WRITE" };
        self.command(&format!("SET SESSION TRANSACTION READ {access}"))
            .await?;
        self.read_only = read_only;
        Ok(())
    }

    async fn use_schema(&mut self, schema: &str) -> Result<()> {
        let schema = quote_identifier(Engine::Mysql, schema);
        self.command(&format!("USE {schema}")).await
    }

    async fn current_schema(&mut self) -> Result<Option<String>> {
        self.connection
            .query_first::<Option<String>, _>("SELECT DATABASE()")
            .await
            .map(Option::flatten)
            .map_err(|error| self.failure(error))
    }
}
