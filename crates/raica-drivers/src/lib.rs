mod cancellation;
mod changes;
mod import;
mod lease;
mod ledger;
mod link;
mod mysql;
mod paths;
mod postgres;
mod read_only;
mod runtime;
mod safe_run;
mod session;
mod sqlite;
mod tls;
mod tunnel;
mod undo;

use std::{path::PathBuf, sync::Arc};

use raica_domain::DriverRegistry;

pub use tunnel::{close_own_tunnels, sweep_orphaned_tunnels};

pub fn registry() -> DriverRegistry {
    registry_with_ssh("ssh")
}

pub fn registry_with_ssh(ssh: impl Into<PathBuf>) -> DriverRegistry {
    let ssh = ssh.into();
    DriverRegistry::default()
        .with(Arc::new(postgres::PostgresDriver { ssh: ssh.clone() }))
        .with(Arc::new(mysql::MysqlDriver { ssh }))
        .with(Arc::new(sqlite::SqliteDriver))
}
