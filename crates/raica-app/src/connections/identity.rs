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
        ai_access: new.ai_access,
        ..old.clone()
    };
    renamed != *new
}

pub fn unverified_risk(engine: Engine, environment: Environment, host: &str, ssl: SslMode) -> bool {
    engine.capabilities().on_a_server()
        && matches!(environment, Environment::Staging | Environment::Prod)
        && !host.trim().starts_with('/')
        && !ssl.verifies()
}

pub fn claims_local_remotely(profile: &ConnectionProfile) -> bool {
    profile.environment == Environment::Local && profile.is_remote()
}

pub fn opens_production_to_ai(saved: Option<&ConnectionProfile>, next: &ConnectionProfile) -> bool {
    let already = |saved: &ConnectionProfile| {
        saved.ai_access
            && saved.environment == Environment::Prod
            && saved.engine == next.engine
            && endpoint(saved) == endpoint(next)
    };
    next.ai_access && next.environment == Environment::Prod && !saved.is_some_and(already)
}

pub fn endpoint(profile: &ConnectionProfile) -> String {
    if !profile.engine.capabilities().on_a_server() {
        return profile.database.clone();
    }
    let port = profile
        .port
        .or(profile.engine.default_port())
        .unwrap_or_default();
    let user = Some(&profile.user)
        .filter(|user| !user.is_empty())
        .map(|user| format!("{user}@"))
        .unwrap_or_default();
    let direct = format!("{user}{}:{port}/{}", profile.host, profile.database);
    match &profile.ssh {
        Some(tunnel) => format!("{direct} · SSH {}", tunnel.host),
        None => direct,
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::{ConnectionProfile, Engine, Environment, SshTunnel};

    use super::{claims_local_remotely, endpoint, opens_production_to_ai, reconnects};

    #[test]
    fn opening_production_to_ai_tools_is_asked_once_per_server() {
        let closed = ConnectionProfile {
            host: "db".into(),
            environment: Environment::Prod,
            ..Default::default()
        };
        let open = ConnectionProfile {
            ai_access: true,
            ..closed.clone()
        };
        assert!(!opens_production_to_ai(None, &closed));
        assert!(opens_production_to_ai(None, &open));
        assert!(opens_production_to_ai(Some(&closed), &open));
        assert!(!opens_production_to_ai(Some(&open), &open));
        let staging = ConnectionProfile {
            environment: Environment::Staging,
            ..open.clone()
        };
        assert!(!opens_production_to_ai(None, &staging));
        assert!(opens_production_to_ai(Some(&staging), &open));
        let moved = ConnectionProfile {
            host: "db2".into(),
            ..open.clone()
        };
        assert!(opens_production_to_ai(Some(&open), &moved));
        assert!(!reconnects(&closed, &open));
    }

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
        let tunnelled = ConnectionProfile {
            ssh: Some(SshTunnel {
                host: "bastion".into(),
                ..Default::default()
            }),
            ..profile(Engine::Postgres, "localhost", Environment::Local)
        };
        assert!(claims_local_remotely(&tunnelled));
        assert_eq!(endpoint(&tunnelled), "localhost:5432/ · SSH bastion");
    }
}
