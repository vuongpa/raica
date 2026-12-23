use raica_domain::{ConnectionId, ConnectionProfile, Engine, Environment, SslMode};

pub const DEFAULT_HOST: &str = "localhost";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftError {
    MissingSqlitePath,
    InvalidPort,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileDraft {
    pub id: ConnectionId,
    pub engine: Engine,
    pub ssl: SslMode,
    pub environment: Environment,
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
            ssl: self.ssl,
            environment: self.environment,
            read_only: self.read_only,
            show_all_databases: self.show_all_databases && self.engine == Engine::Postgres,
        })
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Engine;

    use super::ProfileDraft;

    #[test]
    fn an_untouched_host_means_localhost() {
        let draft = ProfileDraft {
            engine: Engine::Postgres,
            database: "app".into(),
            ..Default::default()
        };
        let profile = draft.build().unwrap();
        assert_eq!(profile.host, "localhost");
        assert_eq!(profile.name, "localhost/app");
    }
}
