use super::{
    lex::{Kind, Token, tokens},
    risk::{Risk, risk_of},
    split::statements,
    wrapped::unwrap,
};
use crate::Dialect;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hazard {
    DeleteAllRows(String),
    UpdateAllRows(String),
    Truncate(String),
    Drop { kind: String, name: String },
    AlterDrop(String),
    Other,
}

pub fn hazards(statement: &str, dialect: Dialect) -> Vec<Hazard> {
    statements(statement, dialect)
        .into_iter()
        .map(|range| &statement[range])
        .filter(|single| risk_of(single, dialect) == Risk::Destructive)
        .map(|single| Reader::new(unwrap(single, dialect).inner, dialect).hazard())
        .collect()
}

pub(super) struct Reader<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    next: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn new(source: &'a str, dialect: Dialect) -> Self {
        Self {
            source,
            tokens: tokens(source, dialect),
            next: 0,
        }
    }

    fn hazard(mut self) -> Hazard {
        let hazard = if self.skip("DELETE") {
            self.skip("FROM");
            self.skip("ONLY");
            self.name().map(Hazard::DeleteAllRows)
        } else if self.skip("UPDATE") {
            self.skip("ONLY");
            self.name().map(Hazard::UpdateAllRows)
        } else if self.skip("TRUNCATE") {
            self.skip("TABLE");
            self.skip("ONLY");
            self.name().map(Hazard::Truncate)
        } else if self.skip("DROP") {
            self.dropped()
        } else if self.skip("ALTER") {
            self.skip("TABLE");
            self.skip_condition();
            self.skip("ONLY");
            self.name().map(Hazard::AlterDrop)
        } else {
            None
        };
        hazard.unwrap_or(Hazard::Other)
    }

    fn dropped(&mut self) -> Option<Hazard> {
        self.skip("TEMPORARY");
        let materialized = self.skip("MATERIALIZED");
        let word = self.take()?.to_ascii_uppercase();
        let kind = if materialized {
            format!("MATERIALIZED {word}")
        } else {
            word
        };
        self.skip("CONCURRENTLY");
        self.skip_condition();
        let mut names = vec![self.name()?];
        while self.skip(",") {
            names.push(self.name()?);
        }
        Some(Hazard::Drop {
            kind,
            name: names.join(", "),
        })
    }

    pub(super) fn seek(&mut self, index: usize) {
        self.next = index;
    }

    fn peek(&self) -> Option<&'a str> {
        let source = self.source;
        self.tokens
            .get(self.next)
            .map(|token| &source[token.range.clone()])
    }

    fn take(&mut self) -> Option<&'a str> {
        let text = self.peek()?;
        self.next += 1;
        Some(text)
    }

    pub(super) fn skip(&mut self, expected: &str) -> bool {
        let found = self
            .peek()
            .is_some_and(|text| text.eq_ignore_ascii_case(expected));
        if found {
            self.next += 1;
        }
        found
    }

    fn skip_condition(&mut self) {
        if self.skip("IF") {
            self.skip("NOT");
            self.skip("EXISTS");
        }
    }

    fn part(&mut self) -> Option<&'a str> {
        let kind = self.tokens.get(self.next)?.kind;
        if !matches!(kind, Kind::Word | Kind::Quoted) {
            return None;
        }
        let text = self.take()?;
        Some(text.trim_matches(['"', '`', '[', ']']))
    }

    pub(super) fn name(&mut self) -> Option<String> {
        let mut name = self.part()?.to_string();
        while self.skip(".") {
            name.push('.');
            name.push_str(self.part()?);
        }
        Some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_what_each_destructive_statement_would_destroy() {
        let cases = [
            (
                "delete from demo.audit_log",
                Hazard::DeleteAllRows("demo.audit_log".into()),
            ),
            (
                "UPDATE ONLY \"Demo\".\"Users\" SET a = 1",
                Hazard::UpdateAllRows("Demo.Users".into()),
            ),
            ("truncate table orders", Hazard::Truncate("orders".into())),
            (
                "drop table if exists a, public.b",
                Hazard::Drop {
                    kind: "TABLE".into(),
                    name: "a, public.b".into(),
                },
            ),
            (
                "drop materialized view v",
                Hazard::Drop {
                    kind: "MATERIALIZED VIEW".into(),
                    name: "v".into(),
                },
            ),
            (
                "alter table if exists t drop column c",
                Hazard::AlterDrop("t".into()),
            ),
            ("with a as (select 1) delete from t", Hazard::Other),
        ];
        for (statement, expected) in cases {
            assert_eq!(
                hazards(statement, Dialect::Postgres),
                vec![expected],
                "{statement}"
            );
        }
    }

    #[test]
    fn a_wrapped_statement_names_what_it_would_destroy() {
        for statement in [
            "set statement max_statement_time=1 for delete from shop.t",
            "analyze format=json delete from shop.t",
            "desc analyze delete from shop.t",
        ] {
            assert_eq!(
                hazards(statement, Dialect::Mysql),
                vec![Hazard::DeleteAllRows("shop.t".into())],
                "{statement}"
            );
        }
    }

    #[test]
    fn safe_statements_carry_no_hazard() {
        assert!(hazards("delete from t where id = 1; select 1", Dialect::Postgres).is_empty());
        assert_eq!(
            hazards("delete from `a`; drop table b", Dialect::Mysql).len(),
            2
        );
    }

    #[test]
    fn names_what_an_oracle_statement_would_destroy() {
        assert_eq!(
            hazards("delete from \"Shop\".\"Orders\"", Dialect::Oracle),
            vec![Hazard::DeleteAllRows("Shop.Orders".into())]
        );
        assert_eq!(
            hazards("update \"Orders\" set a = 1", Dialect::Oracle),
            vec![Hazard::UpdateAllRows("Orders".into())]
        );
        assert_eq!(
            hazards("truncate table \"Orders\"", Dialect::Oracle),
            vec![Hazard::Truncate("Orders".into())]
        );
        assert_eq!(
            hazards("drop table \"Orders\"", Dialect::Oracle),
            vec![Hazard::Drop {
                kind: "TABLE".into(),
                name: "Orders".into(),
            }]
        );
        assert_eq!(
            hazards(
                "alter table \"Orders\" drop column \"note\"",
                Dialect::Oracle
            ),
            vec![Hazard::AlterDrop("Orders".into())]
        );
        assert!(hazards("select 1 from dual", Dialect::Oracle).is_empty());
    }

    #[test]
    fn mongo_and_redis_hazards_name_only_destructive_shapes() {
        for (dialect, statement) in [
            (Dialect::Mongo, r#"{"collection":"users"}"#),
            (
                Dialect::Mongo,
                r#"{"collection":"users","pipeline":[{"$match":{"a":1}}]}"#,
            ),
            (Dialect::Redis, "GET key"),
            (Dialect::Redis, "HGETALL hash"),
            (Dialect::Redis, "GET a\nGET b"),
        ] {
            assert!(
                hazards(statement, dialect).is_empty(),
                "{dialect:?} {statement}"
            );
        }
        for (dialect, statement) in [
            (Dialect::Mongo, r#"{"collection":"users","delete":{}}"#),
            (
                Dialect::Mongo,
                r#"{"collection":"users","pipeline":[{"$out":"x"}]}"#,
            ),
            (
                Dialect::Mongo,
                r#"{"collection":"users","pipeline":[{"$merge":{"into":"x"}}]}"#,
            ),
            (Dialect::Redis, "DEL key"),
            (Dialect::Redis, "FLUSHALL"),
            (Dialect::Redis, "GET a\nDEL key"),
        ] {
            assert!(
                !hazards(statement, dialect).is_empty(),
                "{dialect:?} {statement}"
            );
        }
    }
}
