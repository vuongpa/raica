use std::time::Duration;

use crate::{CommitMode, Environment, sql::Risk};

pub const SAFE_RUN_HOLD: Duration = Duration::from_secs(30);
pub const IDLE_ROLLBACK: Duration = Duration::from_secs(300);
pub const IDLE_WARNING: Duration = Duration::from_secs(240);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub commit_mode: CommitMode,
    pub confirm_writes: bool,
    pub confirm_data_save: bool,
    pub idle_rollback: Option<Duration>,
}

impl Policy {
    pub fn confirms(&self, risk: Risk) -> bool {
        match risk {
            Risk::Read => false,
            Risk::Write => self.confirm_writes,
            Risk::Destructive => true,
        }
    }
}

impl Environment {
    pub fn policy(self) -> Policy {
        let (commit_mode, confirm_writes, confirm_data_save, idle_rollback) = match self {
            Environment::Local | Environment::Dev => (CommitMode::Auto, false, false, None),
            Environment::Staging => (CommitMode::Auto, false, true, None),
            Environment::Prod => (CommitMode::Safe, true, true, Some(IDLE_ROLLBACK)),
        };
        Policy {
            commit_mode,
            confirm_writes,
            confirm_data_save,
            idle_rollback,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_production_tries_writes_first_and_confirms_them() {
        let row = |environment: Environment| {
            let policy = environment.policy();
            (
                policy.commit_mode,
                policy.confirms(Risk::Write),
                policy.confirm_data_save,
            )
        };
        assert_eq!(
            Environment::ALL.map(row),
            [
                (CommitMode::Auto, false, false),
                (CommitMode::Auto, false, false),
                (CommitMode::Auto, false, true),
                (CommitMode::Safe, true, true),
            ]
        );
        for environment in Environment::ALL {
            assert!(environment.policy().confirms(Risk::Destructive));
            assert!(!environment.policy().confirms(Risk::Read));
        }
    }
}
