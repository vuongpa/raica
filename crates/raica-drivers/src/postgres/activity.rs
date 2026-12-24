use raica_domain::{Error, Refusal, ServerSession, ServerSessions, SessionAction};
use tokio_postgres::Client;

const SESSIONS: &str = "WITH activity AS (\
    SELECT *, pg_blocking_pids(pid) AS blockers FROM pg_stat_activity) \
    SELECT pid, coalesce(usename::text, ''), coalesce(datname::text, ''), \
    coalesce(concat_ws(' · ', nullif(application_name, ''), host(client_addr)), ''), \
    state::text, CASE WHEN wait_event_type = 'Lock' THEN wait_event::text END, \
    extract(epoch FROM backend_start)::text, extract(epoch FROM query_start)::text, \
    floor(extract(epoch FROM clock_timestamp() - \
    CASE WHEN state = 'active' THEN query_start ELSE state_change END))::int8, \
    nullif(left(query, 10000), ''), blockers, pid = pg_backend_pid() \
    FROM activity \
    WHERE (datname IS NOT NULL AND coalesce(backend_type, 'client backend') = 'client backend') \
    OR pid IN (SELECT unnest(blockers) FROM activity)";
const SEES_EVERYTHING: &str = "SELECT pg_has_role(current_user, 'pg_read_all_stats', 'USAGE')";
const OWN: &str = "SELECT pg_backend_pid()";
const CANCEL: &str = "SELECT pg_cancel_backend(pid) FROM pg_stat_activity \
    WHERE pid = $1 AND extract(epoch FROM backend_start)::text IS NOT DISTINCT FROM $2 \
    AND extract(epoch FROM query_start)::text IS NOT DISTINCT FROM $3 \
    AND coalesce(state, 'active') = 'active'";
const TERMINATE: &str = "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
    WHERE pid = $1 AND extract(epoch FROM backend_start)::text IS NOT DISTINCT FROM $2";

pub(super) async fn list(client: &Client) -> Result<ServerSessions, tokio_postgres::Error> {
    let sees_everything: bool = client.query_one(SEES_EVERYTHING, &[]).await?.get(0);
    let sessions = client
        .query(SESSIONS, &[])
        .await?
        .iter()
        .map(|row| {
            let state: Option<String> = row.get(4);
            let waiting: Option<String> = row.get(5);
            let blockers: Option<Vec<i32>> = row.get(10);
            let mut blocked_by: Vec<u64> = blockers
                .unwrap_or_default()
                .into_iter()
                .filter_map(|pid| u64::try_from(pid).ok())
                .collect();
            blocked_by.sort_unstable();
            blocked_by.dedup();
            ServerSession {
                id: u64::try_from(row.get::<_, i32>(0)).unwrap_or_default(),
                user: row.get(1),
                database: row.get(2),
                client: row.get(3),
                busy: state.as_deref().is_none_or(|state| state == "active"),
                state: match (state, waiting) {
                    (Some(state), Some(lock)) => format!("{state} · lock: {lock}"),
                    (state, _) => state.unwrap_or_default(),
                },
                seconds: row
                    .get::<_, Option<i64>>(8)
                    .map(|seconds| u64::try_from(seconds).unwrap_or_default()),
                statement: row.get(9),
                blocked_by,
                opened: row.get(6),
                statement_opened: row.get(7),
                own: row.get(11),
            }
        })
        .collect();
    Ok(ServerSessions {
        sessions,
        others_hidden: !sees_everything,
        blockers_unknown: None,
    })
}

pub(super) async fn end(
    client: &Client,
    seen: &ServerSession,
    action: SessionAction,
) -> Result<raica_domain::Result<()>, tokio_postgres::Error> {
    let gone = || Ok(Err(Error::Refused(Refusal::SessionChanged)));
    let Ok(pid) = i32::try_from(seen.id) else {
        return gone();
    };
    let own: i32 = client.query_one(OWN, &[]).await?.get(0);
    if pid == own {
        return Ok(Err(Error::Refused(Refusal::OwnSession)));
    }
    let found = match action {
        SessionAction::Cancel => {
            client
                .query(CANCEL, &[&pid, &seen.opened, &seen.statement_opened])
                .await?
        }
        SessionAction::Terminate => client.query(TERMINATE, &[&pid, &seen.opened]).await?,
    };
    match found.first() {
        Some(row) if row.get(0) => Ok(Ok(())),
        _ => gone(),
    }
}
