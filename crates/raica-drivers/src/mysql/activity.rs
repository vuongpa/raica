use mysql_async::{Conn, Error, prelude::Queryable};
use raica_domain::{Refusal, ServerSession, ServerSessions, SessionAction};

use super::Server;

const SESSIONS: &str = "SELECT ID, COALESCE(USER, ''), COALESCE(DB, ''), COALESCE(HOST, ''), \
    COMMAND, COALESCE(STATE, ''), CAST(GREATEST(TIME, 0) AS UNSIGNED), \
    CAST(UNIX_TIMESTAMP() - TIME AS SIGNED), LEFT(INFO, 10000), ID = CONNECTION_ID() \
    FROM information_schema.PROCESSLIST WHERE COMMAND <> 'Daemon'";
const ONE_SESSION: &str = "SELECT COALESCE(HOST, ''), \
    CAST(UNIX_TIMESTAMP() - TIME AS SIGNED), LEFT(INFO, 10000) \
    FROM information_schema.PROCESSLIST WHERE ID = ?";
const ROW_LOCK_WAITS: &str = "SELECT waiting.PROCESSLIST_ID, COALESCE(blocking.PROCESSLIST_ID, 0) \
    FROM performance_schema.data_lock_waits w \
    JOIN performance_schema.threads waiting ON waiting.THREAD_ID = w.REQUESTING_THREAD_ID \
    LEFT JOIN performance_schema.threads blocking ON blocking.THREAD_ID = w.BLOCKING_THREAD_ID \
    WHERE waiting.PROCESSLIST_ID IS NOT NULL";
const METADATA_LOCK_WAITS: &str = "SELECT waiting.PROCESSLIST_ID, COALESCE(blocking.PROCESSLIST_ID, 0) \
    FROM performance_schema.metadata_locks pending \
    JOIN performance_schema.metadata_locks held \
    ON held.OBJECT_TYPE = pending.OBJECT_TYPE \
    AND held.OBJECT_SCHEMA <=> pending.OBJECT_SCHEMA \
    AND held.OBJECT_NAME <=> pending.OBJECT_NAME \
    AND held.LOCK_STATUS = 'GRANTED' \
    AND held.OWNER_THREAD_ID <> pending.OWNER_THREAD_ID \
    AND NOT (held.LOCK_TYPE = 'INTENTION_EXCLUSIVE' \
    AND pending.LOCK_TYPE = 'INTENTION_EXCLUSIVE') \
    JOIN performance_schema.threads waiting ON waiting.THREAD_ID = pending.OWNER_THREAD_ID \
    LEFT JOIN performance_schema.threads blocking ON blocking.THREAD_ID = held.OWNER_THREAD_ID \
    WHERE pending.LOCK_STATUS = 'PENDING' AND waiting.PROCESSLIST_ID IS NOT NULL";
const MARIADB_ROW_LOCK_WAITS: &str = "SELECT waiting.trx_mysql_thread_id, \
    blocking.trx_mysql_thread_id FROM information_schema.INNODB_LOCK_WAITS w \
    JOIN information_schema.INNODB_TRX waiting ON waiting.trx_id = w.requesting_trx_id \
    JOIN information_schema.INNODB_TRX blocking ON blocking.trx_id = w.blocking_trx_id";
const NEEDS_PROCESS: &str = "SELECT COUNT(*) FROM information_schema.INNODB_TRX";

type Listed = (
    u64,
    String,
    String,
    String,
    String,
    String,
    u64,
    i64,
    Option<String>,
    bool,
);

pub(super) async fn list(connection: &mut Conn, server: Server) -> Result<ServerSessions, Error> {
    let found = match server {
        Server::Mariadb => mariadb_waits(connection).await,
        Server::Mysql | Server::Tidb => waits(connection).await,
    };
    let (waits, blockers_unknown) = match found {
        Ok(found) => found,
        Err(Error::Server(server)) => (Vec::new(), Some(server.message)),
        Err(error) => return Err(error),
    };
    let listed: Vec<Listed> = connection.query(SESSIONS).await?;
    let mut sessions: Vec<ServerSession> = listed
        .into_iter()
        .map(
            |(id, user, database, host, command, state, seconds, began, statement, own)| {
                ServerSession {
                    id,
                    user,
                    database,
                    client: host.clone(),
                    state: if state.is_empty() {
                        command
                    } else {
                        format!("{command} · {state}")
                    },
                    seconds: Some(seconds),
                    busy: statement.is_some(),
                    statement,
                    blocked_by: Vec::new(),
                    opened: Some(host),
                    statement_opened: Some(began.to_string()),
                    own,
                }
            },
        )
        .collect();
    let others_hidden = connection
        .query_first::<u64, _>(NEEDS_PROCESS)
        .await
        .is_err();
    for (waiting, blocking) in waits {
        if let Some(session) = sessions
            .iter_mut()
            .find(|session| session.id == waiting && session.busy)
            && !session.blocked_by.contains(&blocking)
        {
            session.blocked_by.push(blocking);
            session.blocked_by.sort_unstable();
        }
    }
    Ok(ServerSessions {
        sessions,
        others_hidden,
        blockers_unknown,
    })
}

type Waits = (Vec<(u64, u64)>, Option<String>);

async fn records_waits(connection: &mut Conn) -> Result<bool, Error> {
    let recorded: Option<u8> = connection
        .query_first("SELECT @@performance_schema")
        .await?;
    Ok(recorded == Some(1))
}

async fn waits(connection: &mut Conn) -> Result<Waits, Error> {
    if !records_waits(connection).await? {
        return Ok((Vec::new(), Some("performance_schema = OFF".to_string())));
    }
    let mut waits: Vec<(u64, u64)> = connection.query(ROW_LOCK_WAITS).await?;
    waits.extend(
        connection
            .query::<(u64, u64), _>(METADATA_LOCK_WAITS)
            .await?,
    );
    Ok((waits, None))
}

async fn mariadb_waits(connection: &mut Conn) -> Result<Waits, Error> {
    let mut waits: Vec<(u64, u64)> = connection.query(MARIADB_ROW_LOCK_WAITS).await?;
    if !records_waits(connection).await? {
        let unknown = "metadata_locks: performance_schema = OFF".to_string();
        return Ok((waits, Some(unknown)));
    }
    waits.extend(
        connection
            .query::<(u64, u64), _>(METADATA_LOCK_WAITS)
            .await?,
    );
    Ok((waits, None))
}

pub(super) async fn end(
    connection: &mut Conn,
    seen: &ServerSession,
    action: SessionAction,
) -> Result<Option<Refusal>, Error> {
    let own: Option<u64> = connection.query_first("SELECT CONNECTION_ID()").await?;
    if own == Some(seen.id) {
        return Ok(Some(Refusal::OwnSession));
    }
    let now: Option<(String, i64, Option<String>)> =
        connection.exec_first(ONE_SESSION, (seen.id,)).await?;
    let Some((host, began, statement)) = now else {
        return Ok(Some(Refusal::SessionChanged));
    };
    if seen.opened.as_deref() != Some(host.as_str()) {
        return Ok(Some(Refusal::SessionChanged));
    }
    let same_statement = || {
        statement.is_some()
            && statement == seen.statement
            && seen
                .statement_opened
                .as_deref()
                .and_then(|seen| seen.parse::<i64>().ok())
                .is_some_and(|seen| seen.abs_diff(began) <= 1)
    };
    let kill = match action {
        SessionAction::Cancel if !same_statement() => return Ok(Some(Refusal::SessionChanged)),
        SessionAction::Cancel => "KILL QUERY",
        SessionAction::Terminate => "KILL",
    };
    connection.query_drop(format!("{kill} {}", seen.id)).await?;
    Ok(None)
}
