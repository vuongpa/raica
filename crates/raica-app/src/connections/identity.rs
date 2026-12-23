use gpui::SharedString;
use raica_domain::{ConnectionProfile, Engine, Environment, SslMode, is_local_host};

#[derive(Clone)]
pub struct Target {
    pub name: SharedString,
    pub environment: Environment,
    pub endpoint: SharedString,
}

impl From<&ConnectionProfile> for Target {
    fn from(profile: &ConnectionProfile) -> Self {
        Self {
            name: profile.name.clone().into(),
            environment: profile.environment,
            endpoint: endpoint(profile).into(),
        }
    }
}

pub fn reconnects(old: &ConnectionProfile, new: &ConnectionProfile) -> bool {
    let renamed = ConnectionProfile {
        name: new.name.clone(),
        ..old.clone()
    };
    renamed != *new
}

pub fn unverified_risk(engine: Engine, environment: Environment, host: &str, ssl: SslMode) -> bool {
    engine != Engine::Sqlite
        && matches!(environment, Environment::Staging | Environment::Prod)
        && !host.trim().starts_with('/')
        && !ssl.verifies()
}

pub fn claims_local_remotely(profile: &ConnectionProfile) -> bool {
    profile.environment == Environment::Local
        && profile.engine != Engine::Sqlite
        && !is_local_host(&profile.host)
}

pub fn endpoint(profile: &ConnectionProfile) -> String {
    if profile.engine == Engine::Sqlite {
        return profile.database.clone();
    }
    let port = profile
        .port
        .or(profile.engine.default_port())
        .unwrap_or_default();
    format!(
        "{}@{}:{port}/{}",
        profile.user, profile.host, profile.database
    )
}

#[cfg(test)]
mod tests {
    use raica_domain::{ConnectionProfile, Engine, Environment};

    use super::{claims_local_remotely, reconnects};

    #[test]
    fn only_a_change_to_how_the_session_is_opened_drops_it() {
        let saved = ConnectionProfile {
            name: "orders".into(),
            host: "db".into(),
            ..Default::default()
        };
        let renamed = ConnectionProfile {
            name: "orders replica".into(),
            ..saved.clone()
        };
        assert!(!reconnects(&saved, &saved.clone()));
        assert!(!reconnects(&saved, &renamed));
        let moved = ConnectionProfile {
            host: "db2".into(),
            ..saved.clone()
        };
        assert!(reconnects(&saved, &moved));
        let promoted = ConnectionProfile {
            environment: Environment::Prod,
            ..saved.clone()
        };
        assert!(reconnects(&saved, &promoted));
    }

    #[test]
    fn only_a_server_elsewhere_marked_local_is_questioned() {
        let profile = |engine, host: &str, environment| ConnectionProfile {
            engine,
            host: host.into(),
            environment,
            ..Default::default()
        };
        let questioned =
            |engine, host, environment| claims_local_remotely(&profile(engine, host, environment));
        assert!(questioned(
            Engine::Postgres,
            "db.internal",
            Environment::Local
        ));
        assert!(questioned(Engine::Mysql, "10.1.2.3", Environment::Local));
        assert!(!questioned(
            Engine::Postgres,
            "localhost",
            Environment::Local
        ));
        assert!(!questioned(
            Engine::Postgres,
            "/run/postgresql",
            Environment::Local
        ));
        assert!(!questioned(
            Engine::Sqlite,
            "db.internal",
            Environment::Local
        ));
        assert!(!questioned(
            Engine::Postgres,
            "db.internal",
            Environment::Dev
        ));
    }
}
