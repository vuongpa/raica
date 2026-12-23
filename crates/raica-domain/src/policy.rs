use crate::{CommitMode, Environment, sql::Risk};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub commit_mode: CommitMode,
    pub confirm_writes: bool,
    pub confirm_data_save: bool,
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
        let (commit_mode, confirm_writes, confirm_data_save) = match self {
            Environment::Local | Environment::Dev => (CommitMode::Auto, false, false),
            Environment::Staging => (CommitMode::Auto, false, true),
            Environment::Prod => (CommitMode::Manual, true, true),
        };
        Policy {
            commit_mode,
            confirm_writes,
            confirm_data_save,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_production_commits_by_hand_and_confirms_writes() {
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
                (CommitMode::Manual, true, true),
            ]
        );
        for environment in Environment::ALL {
            assert!(environment.policy().confirms(Risk::Destructive));
            assert!(!environment.policy().confirms(Risk::Read));
        }
    }
}
