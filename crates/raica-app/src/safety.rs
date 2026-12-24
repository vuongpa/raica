use raica_domain::{
    Engine, Environment, Refusal,
    sql::{Hazard, Risk, hazards, risk_of},
};

use crate::{i18n::Strings, sql::Segment};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Direct,
    SafeRun,
    Irreversible,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub irreversible: bool,
    pub not_transactional: Option<String>,
    pub environment: Environment,
    pub statements: Vec<String>,
    pub hazards: Vec<Hazard>,
    pub cut_before: Option<String>,
}

pub fn review(
    environment: Environment,
    engine: Engine,
    segments: &[Segment],
    how: How,
) -> Option<Warning> {
    let mut flagged = Vec::new();
    let mut found = Vec::new();
    let mut cut_before = None;
    for segment in segments {
        let risk = risk_of(&segment.text, engine.dialect());
        let cut = segment.cut_before.as_ref().filter(|_| risk != Risk::Read);
        let confirmed = match how {
            How::Direct => environment.policy().confirms(risk),
            How::SafeRun => risk == Risk::Destructive,
            How::Irreversible => risk != Risk::Read,
        };
        if confirmed || cut.is_some() {
            found.extend(hazards(&segment.text, engine.dialect()));
            flagged.push(segment.text.clone());
            cut_before = cut_before.or_else(|| cut.cloned());
        }
    }
    (!flagged.is_empty()).then_some(Warning {
        irreversible: how == How::Irreversible,
        not_transactional: None,
        environment,
        statements: flagged,
        hazards: found,
        cut_before,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action<'a> {
    DeleteAll(&'a str),
    UpdateAll(&'a str),
    Drop(&'a str),
    AlterStructure(&'a str),
    Unnamed,
}

fn short_name(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

fn action(hazard: &Hazard) -> Action<'_> {
    match hazard {
        Hazard::DeleteAllRows(table) | Hazard::Truncate(table) => {
            Action::DeleteAll(short_name(table))
        }
        Hazard::UpdateAllRows(table) => Action::UpdateAll(short_name(table)),
        Hazard::Drop { name, .. } if !name.contains(',') => Action::Drop(short_name(name)),
        Hazard::AlterDrop(table) => Action::AlterStructure(short_name(table)),
        Hazard::Drop { .. } | Hazard::Other => Action::Unnamed,
    }
}

impl Warning {
    fn prod(&self) -> bool {
        self.environment == Environment::Prod
    }

    fn only_cut(&self) -> bool {
        self.cut_before.is_some() && self.hazards.is_empty() && !self.prod() && !self.irreversible
    }

    pub fn title(&self, strings: &dyn Strings) -> String {
        if self.only_cut() {
            return strings.cut_title().into();
        }
        if self.irreversible {
            return strings.irreversible_title().into();
        }
        match (self.hazards.is_empty(), self.prod()) {
            (true, _) => strings.write_prod_title(),
            (false, true) => strings.destructive_prod_title(),
            (false, false) => strings.destructive_title(),
        }
        .into()
    }

    pub fn message(&self, strings: &dyn Strings) -> String {
        let mut lines: Vec<String> = self
            .hazards
            .iter()
            .map(|hazard| strings.hazard(hazard))
            .collect();
        if let Some(table) = &self.not_transactional {
            lines.push(strings.refusal(&Refusal::NotTransactional(table.clone())));
        }
        if self.irreversible {
            lines.push(strings.irreversible_message().into());
        } else if self.hazards.is_empty() && self.prod() {
            lines.push(strings.writes_to_prod(self.statements.len() as u64));
        }
        if let Some(word) = &self.cut_before {
            lines.push(strings.cut_message(word));
        }
        lines.join("\n")
    }

    pub fn ok_text(&self, strings: &dyn Strings) -> String {
        if self.only_cut() {
            return strings.run_cut().into();
        }
        if self.irreversible {
            return strings.run_irreversible().into();
        }
        match self.hazards.as_slice() {
            [] => strings.write_to_prod().into(),
            [hazard] => strings.action(action(hazard)),
            many => strings.run_destructive(many.len() as u64),
        }
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::*;
    use crate::{
        i18n::strings,
        sql::{RunScope, plan},
    };

    fn review_one(environment: Environment, statement: &str) -> Option<Warning> {
        let segments = plan(statement, Engine::Postgres, 0..0, 0, RunScope::Current);
        review(environment, Engine::Postgres, &segments, How::Direct)
    }

    #[test]
    fn a_delete_without_where_names_the_table_on_the_button() {
        let english = strings(Language::English);
        let warning = review_one(Environment::Local, "delete from demo.audit_log").unwrap();
        assert_eq!(warning.ok_text(english), "Delete all of audit_log");
        assert_eq!(
            warning.message(english),
            "DELETE without WHERE removes every row of demo.audit_log"
        );
        assert_eq!(warning.title(english), "Destructive statement");
    }

    #[test]
    fn a_filtered_write_is_only_confirmed_on_prod() {
        let english = strings(Language::English);
        let statement = "update t set a = 1 where id = 1";
        assert_eq!(review_one(Environment::Staging, statement), None);
        let warning = review_one(Environment::Prod, statement).unwrap();
        assert_eq!(warning.ok_text(english), "Write to prod");
        assert_eq!(warning.title(english), "Run a write on PROD?");
    }

    #[test]
    fn a_safe_run_replaces_the_write_confirmation_but_not_the_destructive_one() {
        let reviewed = |statement: &str, how| {
            let segments = plan(statement, Engine::Mysql, 0..0, 0, RunScope::Current);
            review(Environment::Prod, Engine::Mysql, &segments, how)
        };
        assert_eq!(
            reviewed("update t set a = 1 where id = 1", How::SafeRun),
            None
        );
        let destructive = reviewed("delete from t", How::SafeRun).unwrap();
        assert!(!destructive.irreversible);
        let english = strings(Language::English);
        let lasting = reviewed("truncate table t", How::Irreversible).unwrap();
        assert_eq!(lasting.title(english), "This cannot be rolled back");
        assert_eq!(lasting.ok_text(english), "Run, cannot undo");
        assert_eq!(
            lasting.message(english),
            "TRUNCATE removes every row of t\nThe server applies it at once. There is no preview and no undo."
        );
    }

    #[test]
    fn a_write_cut_at_a_blank_line_is_confirmed_on_any_connection() {
        let english = strings(Language::English);
        let script = "delete from t where a = 1\n\n  and b = 2";
        let warning = review_one(Environment::Local, script).unwrap();
        assert_eq!(warning.statements, ["delete from t where a = 1"]);
        assert_eq!(warning.title(english), "Statement cut at a blank line");
        assert_eq!(
            warning.message(english),
            "The blank line ends the statement. The block starting with AND will not be part of it."
        );
        let read = "select * from t\n\nwhere a = 1";
        assert_eq!(review_one(Environment::Local, read), None);
    }
}
