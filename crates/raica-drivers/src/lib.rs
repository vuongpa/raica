mod cancellation;
mod changes;
mod lease;
mod ledger;
mod link;
mod mysql;
mod paths;
mod postgres;
mod runtime;
mod safe_run;
mod session;
mod sqlite;
mod tls;

use std::sync::Arc;

use raica_domain::DriverRegistry;

pub fn registry() -> DriverRegistry {
    DriverRegistry::default()
        .with(Arc::new(postgres::PostgresDriver))
        .with(Arc::new(mysql::MysqlDriver))
        .with(Arc::new(sqlite::SqliteDriver))
}
