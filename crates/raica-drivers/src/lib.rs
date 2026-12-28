mod cancellation;
mod changes;
mod import;
mod lease;
mod ledger;
mod link;
mod mongo;
mod mysql;
mod oracle;
mod paths;
mod postgres;
mod reach;
mod read_only;
mod redis;
mod runtime;
mod safe_run;
mod session;
mod sqlite;
mod tls;
mod tunnel;
mod undo;

use std::{path::PathBuf, sync::Arc};

use raica_domain::{DriverRegistry, Engine, sql::Dialect};

pub use tunnel::{close_own_tunnels, sweep_orphaned_tunnels};

pub fn registry() -> DriverRegistry {
    registry_with_ssh("ssh")
}

pub fn registry_with_ssh(ssh: impl Into<PathBuf>) -> DriverRegistry {
    tls::install_crypto_provider();
    let ssh = ssh.into();
    Engine::ALL
        .into_iter()
        .fold(DriverRegistry::default(), |registry, engine| {
            let ssh = ssh.clone();
            registry.with(match engine.dialect() {
                Dialect::Postgres => Arc::new(postgres::PostgresDriver { ssh, engine }),
                Dialect::Mysql => Arc::new(mysql::MysqlDriver { ssh, engine }),
                Dialect::Sqlite => Arc::new(sqlite::SqliteDriver),
                Dialect::Oracle => Arc::new(oracle::OracleDriver { ssh }),
                Dialect::Mongo => Arc::new(mongo::MongoDriver { ssh }),
                Dialect::Redis => Arc::new(redis::RedisDriver { ssh }),
            })
        })
}
