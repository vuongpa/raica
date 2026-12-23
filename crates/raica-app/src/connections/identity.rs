use gpui::SharedString;
use raica_domain::{ConnectionProfile, Engine, Environment, SslMode};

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
    use raica_domain::{ConnectionProfile, Environment};

    use super::reconnects;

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
}
