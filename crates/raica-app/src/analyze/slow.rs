use raica_domain::{
    Dialect, Engine, Error, Result, Session,
    sql::{quote_identifier, text_literal},
};

use crate::analyze::read::{Grid, grid, value};

pub const SHOWN: usize = 200;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    Calls,
    #[default]
    Total,
    Mean,
    Rows,
}

impl Measure {
    fn of(self, statement: &Statement) -> f64 {
        match self {
            Measure::Calls => statement.calls,
            Measure::Total => statement.total_ms,
            Measure::Mean => statement.mean_ms,
            Measure::Rows => statement.rows,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Statement {
    pub text: String,
    pub open: String,
    pub calls: f64,
    pub total_ms: f64,
    pub mean_ms: f64,
    pub rows: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    NoStatistics,
    Unsupported(Engine),
    ExtensionMissing,
    NotPreloaded,
    SchemaOff,
    ConsumerOff,
    NoAccess(String),
}

#[derive(Debug)]
pub enum Report {
    Listed {
        statements: Vec<Statement>,
        own_only: Option<String>,
    },
    Blocked(Blocked),
}

pub async fn read(session: &dyn Session, measure: Measure) -> Result<Report> {
    let capabilities = session.engine().capabilities();
    if !capabilities.slow_queries {
        let why = match capabilities.dialect {
            Dialect::Sqlite => Blocked::NoStatistics,
            Dialect::Postgres
            | Dialect::Mysql
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => Blocked::Unsupported(session.engine()),
        };
        return Ok(Report::Blocked(why));
    }
    let outcome = match capabilities.dialect {
        Dialect::Postgres => postgres(session, measure).await,
        Dialect::Mysql => mysql(session, measure).await,
        Dialect::Sqlite => Ok(Report::Blocked(Blocked::NoStatistics)),
        Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            Ok(Report::Blocked(Blocked::Unsupported(session.engine())))
        }
    };
    match outcome {
        Err(error) => blocked(&error).map(Report::Blocked).ok_or(error),
        report => report,
    }
}

fn blocked(error: &Error) -> Option<Blocked> {
    let message = error.to_string();
    if message.contains("shared_preload_libraries") {
        Some(Blocked::NotPreloaded)
    } else if message.contains("denied") {
        Some(Blocked::NoAccess(message))
    } else {
        None
    }
}

async fn postgres(session: &dyn Session, measure: Measure) -> Result<Report> {
    let facts = grid(
        session,
        "SELECT current_setting('server_version_num'), \
         pg_has_role(current_user, 'pg_read_all_stats', 'USAGE')::text, current_user::text, \
         (SELECT n.nspname FROM pg_extension e JOIN pg_namespace n ON n.oid = e.extnamespace \
         WHERE e.extname = 'pg_stat_statements')::text",
    )
    .await?;
    let Some(facts) = facts.first() else {
        return Ok(Report::Blocked(Blocked::ExtensionMissing));
    };
    let Some(schema) = facts.get(3).cloned().flatten() else {
        return Ok(Report::Blocked(Blocked::ExtensionMissing));
    };
    let renamed = value(facts, 0).parse().unwrap_or(0) >= 130_000;
    let (total, mean) = match renamed {
        true => ("total_exec_time", "mean_exec_time"),
        false => ("total_time", "mean_time"),
    };
    let order = match measure {
        Measure::Calls => "calls",
        Measure::Total => total,
        Measure::Mean => mean,
        Measure::Rows => "rows",
    };
    let rows = grid(
        session,
        &format!(
            "SELECT query, calls, {total}, {mean}, rows FROM {}.pg_stat_statements \
             WHERE dbid = (SELECT oid FROM pg_database WHERE datname = current_database()) \
             ORDER BY {order} DESC LIMIT {SHOWN}",
            quote_identifier(Dialect::Postgres, &schema)
        ),
    )
    .await?;
    Ok(Report::Listed {
        statements: statements(&rows, None),
        own_only: (value(facts, 1) != "true").then(|| value(facts, 2)),
    })
}

async fn mysql(session: &dyn Session, measure: Measure) -> Result<Report> {
    let enabled = grid(session, "SELECT @@performance_schema").await?;
    if enabled.first().is_none_or(|row| value(row, 0) == "0") {
        return Ok(Report::Blocked(Blocked::SchemaOff));
    }
    let consumer = grid(
        session,
        "SELECT enabled FROM performance_schema.setup_consumers \
         WHERE name = 'statements_digest'",
    )
    .await?;
    if consumer.first().is_some_and(|row| value(row, 0) == "NO") {
        return Ok(Report::Blocked(Blocked::ConsumerOff));
    }
    let sampled = grid(
        session,
        &format!(
            "SELECT COUNT(*) FROM information_schema.columns \
             WHERE table_schema = {} AND table_name = {} AND column_name = 'QUERY_SAMPLE_TEXT'",
            text_literal(Dialect::Mysql, "performance_schema"),
            text_literal(Dialect::Mysql, "events_statements_summary_by_digest"),
        ),
    )
    .await?;
    let sampled = sampled.first().is_some_and(|row| value(row, 0) != "0");
    let limit = match sampled {
        true => grid(session, "SELECT @@performance_schema_max_sql_text_length")
            .await?
            .first()
            .and_then(|row| value(row, 0).parse::<usize>().ok()),
        false => None,
    };
    let sample = if sampled { ", query_sample_text" } else { "" };
    let order = match measure {
        Measure::Calls => "count_star",
        Measure::Total => "sum_timer_wait",
        Measure::Mean => "avg_timer_wait",
        Measure::Rows => "sum_rows_sent + sum_rows_affected",
    };
    let rows = grid(
        session,
        &format!(
            "SELECT digest_text, count_star, sum_timer_wait / 1000000000, \
             avg_timer_wait / 1000000000, sum_rows_sent + sum_rows_affected{sample} \
             FROM performance_schema.events_statements_summary_by_digest \
             WHERE digest_text IS NOT NULL AND (DATABASE() IS NULL OR schema_name = DATABASE()) \
             ORDER BY {order} DESC LIMIT {SHOWN}"
        ),
    )
    .await?;
    let mut found = statements(&rows, limit);
    found.sort_by(|a, b| measure.of(b).total_cmp(&measure.of(a)));
    Ok(Report::Listed {
        statements: found,
        own_only: None,
    })
}

fn statements(rows: &Grid, sample_limit: Option<usize>) -> Vec<Statement> {
    let number = |row: &[Option<String>], index| value(row, index).parse().unwrap_or(0.0);
    rows.iter()
        .map(|row| {
            let text = value(row, 0);
            let complete = |sample: &String| {
                !sample.is_empty()
                    && !sample.ends_with("...")
                    && sample_limit.is_some_and(|limit| sample.len() + 4 < limit)
            };
            Statement {
                open: row
                    .get(5)
                    .cloned()
                    .flatten()
                    .filter(complete)
                    .unwrap_or_else(|| text.clone()),
                text,
                calls: number(row, 1),
                total_ms: number(row, 2),
                mean_ms: number(row, 3),
                rows: number(row, 4),
            }
        })
        .collect()
}
