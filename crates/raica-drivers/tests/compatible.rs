mod support;

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use raica_domain::{
    Capture, Cell, CommitMode, ConnectionId, ConnectionProfile, CsvFormat, CsvImport, Engine,
    Environment, Error, ImportColumn, NoUndo, ObjectKind, Outcome, PageRequest, ReadLimits,
    Refusal, Reversibility, RowChange, RowEffect, RowsDone, SafeRun, Session, TransactionState,
    Uncounted, Verdict, Work,
    sql::{Dialect, Hazard, Risk, hazards, risk_of},
};
use raica_drivers::registry;
use support::*;

const HOLD: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Server {
    Postgres,
    Cockroach,
    Mysql,
    Mariadb,
    Tidb,
}

impl Server {
    fn engine(self) -> Engine {
        match self {
            Server::Postgres => Engine::Postgres,
            Server::Cockroach => Engine::Cockroach,
            Server::Mysql => Engine::Mysql,
            Server::Tidb => Engine::Tidb,
            Server::Mariadb => Engine::Mariadb,
        }
    }

    fn profile(self) -> ConnectionProfile {
        let (port, user, database) = match self {
            Server::Postgres => (55433, "postgres", "raica"),
            Server::Cockroach => (53311, "root", "defaultdb"),
            Server::Mysql => (53306, "root", "raica"),
            Server::Mariadb => (53310, "root", "raica"),
            Server::Tidb => (53312, "root", "test"),
        };
        ConnectionProfile {
            engine: self.engine(),
            host: "127.0.0.1".into(),
            port: Some(port),
            user: user.into(),
            database: database.into(),
            ..Default::default()
        }
    }

    fn password(self) -> Option<&'static str> {
        match self {
            Server::Postgres | Server::Mysql | Server::Mariadb => Some("raica"),
            Server::Cockroach | Server::Tidb => None,
        }
    }
}

fn one_schema_change_at_a_time(server: Server) -> Option<MutexGuard<'static, ()>> {
    static COCKROACH: Mutex<()> = Mutex::new(());
    (server == Server::Cockroach).then(|| COCKROACH.lock().unwrap_or_else(PoisonError::into_inner))
}

struct Bench {
    _turn: Option<MutexGuard<'static, ()>>,
    server: Server,
    schema: String,
    plain: Arc<dyn Session>,
    prod: Arc<dyn Session>,
}

impl Bench {
    fn new(server: Server) -> Self {
        let turn = one_schema_change_at_a_time(server);
        let schema = format!("cp_{}", ConnectionId::new().0.simple());
        let plain = connect(&server.profile(), server.password()).unwrap();
        let container = match server.engine().dialect() {
            Dialect::Postgres => "schema",
            _ => "database",
        };
        exec(&plain, &format!("create {container} {schema}"));
        let prod = connect(
            &ConnectionProfile {
                environment: Environment::Prod,
                ..server.profile()
            },
            server.password(),
        )
        .unwrap();
        let bench = Self {
            _turn: turn,
            server,
            schema,
            plain,
            prod,
        };
        exec(
            &bench.plain,
            &bench.sql("create table {t} (id int primary key, v int)"),
        );
        exec(
            &bench.plain,
            &bench.sql("insert into {t} values (1, 1), (2, 2), (3, 3)"),
        );
        bench
    }

    fn sql(&self, template: &str) -> String {
        template
            .replace("{t}", &format!("{}.p", self.schema))
            .replace("{s}", &self.schema)
    }

    fn connect(&self) -> Arc<dyn Session> {
        connect(&self.server.profile(), self.server.password()).unwrap()
    }

    fn values(&self) -> Vec<String> {
        let found = rows(&self.connect(), &self.sql("select v from {t} order by id"));
        texts(&found, 0)
    }

    fn single(&self, statement: &str, column: usize) -> String {
        texts(&rows(&self.plain, &self.sql(statement)), column)[0].clone()
    }

    fn risk(&self, statement: &str) -> Risk {
        risk_of(&self.sql(statement), self.server.engine().dialect())
    }

    fn refused_outside_a_safe_run(&self, statement: &str) {
        let statement = self.sql(statement);
        let ran = block_on(self.prod.execute(None, &statement, 10));
        assert_eq!(
            ran.map(drop),
            Err(Error::Refused(Refusal::NeedsSafeRun)),
            "{statement}"
        );
    }

    fn safe_run(&self, statements: &[&str]) -> Result<Arc<dyn SafeRun>, Error> {
        let script = statements.iter().map(|one| self.sql(one)).collect();
        block_on(self.prod.safe_run(None, Work::Script(script), 100, HOLD))
    }

    fn roll_back_after_safe_run(&self, statements: &[&str], effect: RowEffect, rows: u64) {
        let run = self.safe_run(statements).unwrap();
        let counted: u64 = run
            .report()
            .impacts
            .iter()
            .filter(|impact| impact.effect == effect)
            .map(|impact| impact.rows)
            .sum();
        assert_eq!(counted, rows, "{statements:?} {:?}", run.report().impacts);
        run.decide(false);
        block_on(run.verdict()).unwrap();
    }

    fn not_in_a_safe_run(&self, statements: &[&str]) {
        let error = self.safe_run(statements).map(drop);
        assert_eq!(
            error,
            Err(Error::Refused(Refusal::MixedRollback)),
            "{statements:?}"
        );
    }

    fn not_its_own_transaction(&self, statement: &str) {
        let script = ["update {t} set v = 100 where id = 2", statement];
        let error = self.safe_run(&script).map(drop);
        assert_eq!(
            error,
            Err(Error::Refused(Refusal::OwnTransaction)),
            "{statement}"
        );
    }

    fn later(&self, statement: &str) -> thread::JoinHandle<Result<(), Error>> {
        let session = self.connect();
        let statement = self.sql(statement);
        thread::spawn(move || block_on(session.execute(None, &statement, 1)).map(drop))
    }

    fn committed_capture(&self, statement: &str) -> Arc<Capture> {
        let run = self.safe_run(&[statement]).unwrap();
        let Reversibility::Ready(capture) = run.report().undo.clone() else {
            panic!("{statement}: {:?}", run.report().undo);
        };
        run.decide(true);
        assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));
        capture
    }

    fn counts_nothing_from_a_plan(&self, statement: &str) {
        let run = self.safe_run(&[statement]).unwrap();
        let report = run.report();
        assert!(
            report.impacts.is_empty(),
            "{statement}: {:?}",
            report.impacts
        );
        assert_eq!(report.uncounted, [Uncounted::NotARowCount], "{statement}");
        run.decide(false);
        block_on(run.verdict()).unwrap();
        assert_eq!(self.values(), ["1", "2", "3"], "{statement}");
    }

    fn manual(&self) -> Arc<dyn Session> {
        let session = self.connect();
        block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
        session
    }

    fn refused_while_pending(&self, statement: &str) {
        let session = self.manual();
        exec(&session, &self.sql("update {t} set v = 9 where id = 1"));
        let ran = block_on(session.execute(None, &self.sql(statement), 10));
        assert_eq!(
            ran.map(drop),
            Err(Error::Refused(Refusal::ImplicitCommit(1))),
            "{statement}"
        );
        block_on(session.rollback()).unwrap();
        assert_eq!(self.values(), ["1", "2", "3"], "{statement}");
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let statement = match self.server.engine().dialect() {
            Dialect::Postgres => format!("drop schema {} cascade", self.schema),
            _ => format!("drop database {}", self.schema),
        };
        let _ = block_on(self.plain.execute_irreversible(None, &statement, 1));
    }
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_set_statement_cannot_skip_a_safe_run() {
    let bench = Bench::new(Server::Mariadb);
    let delete = "set statement max_statement_time=5 for delete from {t} where id = 1";
    bench.refused_outside_a_safe_run(delete);
    assert_eq!(bench.values(), ["1", "2", "3"]);
    bench.roll_back_after_safe_run(&[delete], RowEffect::Deleted, 1);
    assert_eq!(bench.values(), ["1", "2", "3"]);
    let insert = "set statement max_statement_time=5 for insert into {t} values (4, 4)";
    bench.roll_back_after_safe_run(&[insert], RowEffect::Inserted, 1);
    for dropped in [
        "set statement max_statement_time=5 for drop table {t}",
        "set statement max_statement_time=5, sql_mode='' for truncate table {t}",
    ] {
        bench.refused_outside_a_safe_run(dropped);
        bench.not_in_a_safe_run(&[dropped]);
        bench.refused_while_pending(dropped);
        assert_eq!(bench.risk(dropped), Risk::Destructive, "{dropped}");
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_analyze_of_a_write_is_warned_and_stays_pending() {
    let bench = Bench::new(Server::Mariadb);
    let session = bench.manual();
    exec(&session, &bench.sql("analyze delete from {t} where id = 1"));
    assert_eq!(session.state().transaction.pending_writes(), 1);
    exec(&session, &bench.sql("analyze update {t} set v = 9"));
    assert_eq!(session.state().transaction.pending_writes(), 2);
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
    let delete = bench.sql("analyze format=json delete from {t}");
    bench.refused_outside_a_safe_run(&delete);
    assert_eq!(
        hazards(&delete, Engine::Mysql.dialect()),
        [Hazard::DeleteAllRows(bench.sql("{t}"))]
    );
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_a_block_hidden_in_a_comment_is_not_a_read() {
    let bench = Bench::new(Server::Mariadb);
    let block = "/*M!100100 begin not atomic delete from {t}; end */";
    exec(&bench.plain, &bench.sql(block));
    assert!(bench.values().is_empty());
    assert_eq!(bench.risk(block), Risk::Destructive);
}

fn default_role_is_a_write(server: Server, statement: &str) {
    let bench = Bench::new(server);
    let update = "update {t} set v = 9 where id = 1";
    if let Ok(run) = bench.safe_run(&[update, statement]) {
        run.decide(false);
        let _ = block_on(run.verdict());
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
    bench.not_in_a_safe_run(&[update, statement]);
    bench.refused_outside_a_safe_run(statement);
    bench.refused_while_pending(statement);
    assert_eq!(bench.risk(statement), Risk::Write);
}

#[test]
fn mysql_set_default_role_cannot_commit_behind_a_safe_run() {
    default_role_is_a_write(Server::Mysql, "set default role none to root@'%'");
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_set_default_role_cannot_commit_behind_a_safe_run() {
    default_role_is_a_write(Server::Mariadb, "set default role none");
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_cluster_settings_cannot_skip_a_safe_run() {
    let bench = Bench::new(Server::Cockroach);
    let shown = "show cluster setting cluster.organization";
    exec(
        &bench.plain,
        "set cluster setting cluster.organization = 'kept'",
    );
    for change in [
        "set cluster setting cluster.organization = 'changed'",
        "reset cluster setting cluster.organization",
        "explain analyze set cluster setting cluster.organization = 'changed'",
    ] {
        bench.refused_outside_a_safe_run(change);
        bench.not_in_a_safe_run(&[change]);
        assert_eq!(bench.risk(change), Risk::Write, "{change}");
    }
    assert_eq!(bench.single(shown, 0), "kept");
    let read_only = connect(
        &ConnectionProfile {
            read_only: true,
            ..bench.server.profile()
        },
        bench.server.password(),
    )
    .unwrap();
    let change = "set cluster setting cluster.organization = 'changed'";
    let refused = block_on(read_only.execute(None, change, 10)).map(drop);
    assert_eq!(refused, Err(Error::ReadOnly));
    exec(&bench.plain, "reset cluster setting cluster.organization");
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_a_write_inside_a_query_is_not_a_read() {
    let bench = Bench::new(Server::Cockroach);
    let delete = "select * from [delete from {t} where id = 1 returning id]";
    let update = "select v from [update {t} set v = 9 where id = 2 returning v]";
    for write in [delete, update] {
        bench.refused_outside_a_safe_run(write);
    }
    let session = bench.connect();
    let script = bench.sql(&format!("select 1; {delete}"));
    let ran = block_on(session.execute(None, &bench.sql("select v from {t}"), 10));
    assert_eq!(ran.map(drop), Ok(()));
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(bench.risk(&script), Risk::Write);
    let every = "select * from [delete from {t} returning id] where id > 1";
    assert_eq!(bench.risk(every), Risk::Destructive);
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_a_finished_statement_is_never_offered_a_rollback() {
    let bench = Bench::new(Server::Cockroach);
    let session = bench.connect();
    let failed = block_on(session.execute(None, "select nothing_of_that_name", 10));
    assert!(failed.is_err());
    assert_eq!(session.state().transaction, TransactionState::Idle);
    exec(&session, &bench.sql("update {t} set v = 9 where id = 1"));
    assert_eq!(session.state().transaction, TransactionState::Idle);
    assert_eq!(bench.values(), ["9", "2", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_explain_analyze_is_judged_by_what_it_runs() {
    let bench = Bench::new(Server::Cockroach);
    for (write, risk) in [
        ("explain analyze upsert into {t} values (1, 9)", Risk::Write),
        ("explain analyze truncate {t}", Risk::Destructive),
        (
            "explain analyze alter table {t} drop column v",
            Risk::Destructive,
        ),
        (
            "explain analyse (verbose) delete from {t}",
            Risk::Destructive,
        ),
    ] {
        bench.refused_outside_a_safe_run(write);
        assert_eq!(bench.risk(write), risk, "{write}");
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_ddl_never_commits_pending_writes() {
    let bench = Bench::new(Server::Cockroach);
    let update = "update {t} set v = 100 where id = 1";
    let create = "create table {s}.other (a int)";
    let tables = || bench.single("select count(*) from [show tables from {s}]", 0);
    let session = bench.connect();
    for reset in ["reset all", "discard all"] {
        block_on(session.execute_irreversible(None, reset, 10)).unwrap();
    }
    block_on(session.set_commit_mode(CommitMode::Manual)).unwrap();
    exec(&session, &bench.sql(update));
    exec(&session, &bench.sql(create));
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
    assert_eq!(tables(), "1");
    for allow in [
        "set autocommit_before_ddl = on",
        "set session autocommit_before_ddl to true",
        "reset autocommit_before_ddl",
        "select set_config('autocommit_before_ddl', 'on', false)",
    ] {
        let refused = block_on(bench.plain.execute(None, allow, 10)).map(drop);
        assert_eq!(
            refused,
            Err(Error::Refused(Refusal::SettingKeptOff(
                "autocommit_before_ddl".into()
            ))),
            "{allow}"
        );
    }
    assert_eq!(bench.single("show autocommit_before_ddl", 0), "off");
}

#[test]
fn a_commit_the_server_cannot_confirm_is_reported_as_unknown() {
    let bench = Bench::new(Server::Postgres);
    for statement in [
        "create function {s}.ambiguous() returns trigger language plpgsql as \
         $$ begin raise exception 'result is ambiguous' using errcode = '40003'; end $$",
        "create constraint trigger ambiguous after update on {t} \
         deferrable initially deferred for each row execute function {s}.ambiguous()",
    ] {
        exec(&bench.plain, &bench.sql(statement));
    }
    let update = "update {t} set v = 9 where id = 1";
    let unknown = Err(Error::Refused(Refusal::CommitUnknown));
    let run = bench.safe_run(&[update]).unwrap();
    run.decide(true);
    assert_eq!(block_on(run.verdict()).map(drop), unknown);
    let session = bench.manual();
    exec(&session, &bench.sql(update));
    assert_eq!(block_on(session.commit()), unknown);
    assert_eq!(session.state().transaction, TransactionState::Idle);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_desc_analyze_cannot_skip_a_safe_run() {
    let bench = Bench::new(Server::Tidb);
    for write in [
        "desc analyze delete from {t}",
        "describe analyze update {t} set v = 9",
        "desc analyze format='brief' delete from {t} where id = 1",
        "trace delete from {t}",
    ] {
        bench.refused_outside_a_safe_run(write);
    }
    assert_eq!(bench.risk("trace delete from {t}"), Risk::Destructive);
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_bindings_and_roles_are_not_session_settings() {
    let bench = Bench::new(Server::Tidb);
    let query = bench.sql("select v from {t}");
    exec(
        &bench.plain,
        &format!("create global binding for {query} using {query}"),
    );
    for change in [
        format!("set binding disabled for {query}"),
        "set default role none to root".to_string(),
    ] {
        bench.refused_outside_a_safe_run(&change);
    }
    let status = bench.single("show global bindings", 3);
    exec(&bench.plain, &format!("drop global binding for {query}"));
    assert_eq!(status, "enabled");
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_session_setting_never_changes_the_server() {
    let bench = Bench::new(Server::Tidb);
    let changed = block_on(bench.plain.execute(None, "set tidb_general_log = 1", 1)).is_ok();
    let logging = bench.single("select @@global.tidb_general_log", 0);
    if changed {
        exec(&bench.plain, "set tidb_general_log = 0");
    }
    assert_eq!(logging, "0");
}

impl Bench {
    fn read_only(&self) -> Arc<dyn Session> {
        connect(
            &ConnectionProfile {
                read_only: true,
                ..self.server.profile()
            },
            self.server.password(),
        )
        .unwrap()
    }

    fn asks_before_emptying_or_rewriting(&self, statement: &str) {
        self.refused_outside_a_safe_run(statement);
        assert_eq!(self.risk(statement), Risk::Destructive, "{statement}");
        assert_eq!(self.values(), ["1", "2", "3"], "{statement}");
    }

    fn reads_freely(&self, session: &Arc<dyn Session>, statement: &str) {
        let statement = self.sql(statement);
        let ran = block_on(session.execute(None, &statement, 10));
        assert_eq!(ran.map(drop), Ok(()), "{statement}");
    }
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_write_inside_a_tidb_comment_is_not_a_read() {
    let bench = Bench::new(Server::Tidb);
    for write in [
        "explain /*T! analyze */ delete from {t}",
        "select 1 /*T! ; delete from {t} */",
        "desc /*T![clustered_index] analyze */ update {t} set v = 9",
        "explain /*T![auto_rand,clustered_index] analyze */ delete from {t}",
        "/*T! delete from {t} */",
        "delete from {t} /*T![no_such_feature] where id = 1 */",
        "/*T! explain analyze */ /*M! select */ delete from {t}",
        "show tables /*T![nope] ' */ /*T![auto_rand] ; delete from {t} */ -- '",
        "desc /*T![nope] {t} */ /*T![auto_rand] analyze */ delete from {t}",
        "desc /*T![a$] {t} */ analyze delete from {t}",
        "select /*T![auto_rand] ' */ '/*T![clustered_index] ; delete from {t} */ -- '",
    ] {
        bench.asks_before_emptying_or_rewriting(write);
    }
    bench.reads_freely(&bench.prod, "select /*T! sql_no_cache */ * from {t}");
    bench.reads_freely(&bench.prod, "select 1 /*T![clustered_index] + 1 */");
}

fn a_write_exposed_by_a_comment_is_not_a_read(server: Server) {
    let bench = Bench::new(server);
    for write in [
        "/*!99999 ' */ delete from {t}",
        "select 1 --/*!00000 1*/; delete from {t}",
    ] {
        bench.asks_before_emptying_or_rewriting(write);
    }
}

#[test]
fn mysql_a_write_exposed_by_an_executable_comment_is_not_a_read() {
    a_write_exposed_by_a_comment_is_not_a_read(Server::Mysql);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_a_write_exposed_by_an_executable_comment_is_not_a_read() {
    a_write_exposed_by_a_comment_is_not_a_read(Server::Mariadb);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_a_read_only_session_cannot_change_a_global() {
    let bench = Bench::new(Server::Mariadb);
    let limit = "select @@global.max_connections";
    let before = bench.single(limit, 0);
    let attempt = "/*!80000 select ' */ /*!100000 set @@global.max_connections = 77 */ -- '";
    let refused = block_on(bench.read_only().execute(None, attempt, 10)).map(drop);
    let after = bench.single(limit, 0);
    exec(
        &bench.plain,
        &format!("set global max_connections = {before}"),
    );
    assert_eq!((after, refused), (before, Err(Error::ReadOnly)));
}

#[test]
fn postgres_a_rollback_inside_a_script_cannot_commit_the_rest() {
    let bench = Bench::new(Server::Postgres);
    for script in [
        "update {t} set v = 100 where id = 1; rollback; update {t} set v = 200 where id = 2",
        "abort; delete from {t} where id = 3",
        "update {t} set v = 100 where id = 1; /* note */ ROLLBACK; delete from {t}",
        "update {t} set v = 100 where id = 1; rollback work",
    ] {
        let decided = bench.safe_run(&[script]).map(|run| {
            run.decide(false);
            block_on(run.verdict())
        });
        assert_eq!(bench.values(), ["1", "2", "3"], "{script}");
        assert_eq!(
            decided.map(drop),
            Err(Error::Refused(Refusal::OwnTransaction)),
            "{script}"
        );
    }
}

#[test]
fn postgres_a_quoted_plan_option_is_still_an_option() {
    let bench = Bench::new(Server::Postgres);
    for write in [
        r#"explain ("analyze") delete from {t}"#,
        r#"explain ("analyze") update {t} set v = 9"#,
        r#"explain (verbose, U&"\0061nalyze") delete from {t}"#,
        r#"explain ("analyze" 'true', costs off) delete from {t}"#,
    ] {
        bench.asks_before_emptying_or_rewriting(write);
    }
    let read_only = bench.read_only();
    bench.reads_freely(&read_only, r#"explain ("analyze") select * from {t}"#);
    bench.reads_freely(&read_only, r#"explain ("verbose") delete from {t}"#);
}

#[test]
fn postgres_a_write_after_a_search_or_cycle_clause_is_not_a_read() {
    let bench = Bench::new(Server::Postgres);
    let walk = "with recursive a(x) as (select 1 union all select x + 1 from a where x < 2)";
    for main in [
        "search depth first by x set o delete from {t}",
        r#"search breadth first by x set "o" delete from {t}"#,
        r#"search depth first by x set U&"o" delete from {t}"#,
        "cycle x set looped using seen update {t} set v = 9",
        "cycle x set looped to 'y' default 'n' using seen delete from {t}",
        "search depth first by x set o cycle x set looped using seen delete from {t}",
    ] {
        for explain in ["", "explain analyze "] {
            bench.asks_before_emptying_or_rewriting(&format!("{explain}{walk} {main}"));
        }
    }
    let read_only = bench.read_only();
    for read in [
        "search depth first by x set o select * from a order by o",
        "cycle x set looped using seen select * from a",
    ] {
        bench.reads_freely(&read_only, &format!("{walk} {read}"));
    }
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_no_setting_lets_a_schema_change_commit_pending_writes() {
    let bench = Bench::new(Server::Cockroach);
    for (table, allow) in [
        ("first", "explain analyze set autocommit_before_ddl = on"),
        ("second", "explain analyze reset autocommit_before_ddl"),
        (
            "third",
            r#"explain analyze set U&"autocommit\005Fbefore_ddl" = on"#,
        ),
    ] {
        let session = bench.manual();
        let _ = block_on(session.execute(None, allow, 10));
        exec(&session, &bench.sql("update {t} set v = 100 where id = 1"));
        let _ = block_on(session.execute(
            None,
            &bench.sql(&format!("create table {{s}}.{table} (a int)")),
            10,
        ));
        block_on(session.rollback()).unwrap();
        assert_eq!(bench.values(), ["1", "2", "3"], "{allow}");
    }
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_a_statement_that_commits_is_never_offered_a_rollback() {
    let bench = Bench::new(Server::Cockroach);
    for (value, script) in [
        (
            "11",
            [
                "begin",
                "update {t} set v = 11 where id = 1",
                "show commit timestamp",
            ],
        ),
        (
            "12",
            [
                "savepoint cockroach_restart",
                "update {t} set v = 12 where id = 1",
                "release savepoint cockroach_restart",
            ],
        ),
        (
            "13",
            [
                "savepoint cockroach_restart_again",
                "update {t} set v = 13 where id = 1",
                "release cockroach_restart_again",
            ],
        ),
    ] {
        let commits = script[2];
        bench.not_its_own_transaction(commits);
        let session = bench.manual();
        if script[0] != "begin" {
            exec(&session, script[0]);
        }
        for statement in &script[1..] {
            exec(&session, &bench.sql(statement));
        }
        assert_eq!(
            session.state().transaction,
            TransactionState::Idle,
            "{commits}"
        );
        bench.reads_freely(&session, "select * from {t}");
        block_on(session.rollback()).unwrap();
        assert_eq!(bench.values(), [value, "2", "3"], "{commits}");
    }
    exec(
        &bench.plain,
        &bench.sql("update {t} set v = 1 where id = 1"),
    );
    let session = bench.manual();
    for statement in [
        "set force_savepoint_restart = on",
        "savepoint a",
        "update {t} set v = 14 where id = 1",
        "release savepoint a",
    ] {
        let _ = block_on(session.execute(None, &bench.sql(statement), 10));
    }
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
fn postgres_a_plan_option_with_a_value_is_not_the_statement() {
    let bench = Bench::new(Server::Postgres);
    for write in [
        "explain (analyze 1) delete from {t}",
        "explain (analyze, serialize none) delete from {t}",
        "explain (analyze, serialize binary) update {t} set v = 9",
        "explain (analyze true, serialize 'text', memory 1) delete from {t}",
    ] {
        bench.asks_before_emptying_or_rewriting(write);
    }
    let read_only = bench.read_only();
    for read in [
        "explain (analyze 1) select * from {t}",
        "explain (analyze, serialize none) select * from {t}",
        "explain (analyze, serialize binary) (select v from {t})",
        "explain (analyze 0) delete from {t}",
    ] {
        assert_eq!(bench.risk(read), Risk::Read, "{read}");
        bench.reads_freely(&read_only, read);
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_plan_format_is_not_the_statement() {
    let bench = Bench::new(Server::Tidb);
    for write in [
        "explain analyze format=row delete from {t}",
        "explain analyze format = brief update {t} set v = 9",
        "desc analyze format=row delete from {t}",
    ] {
        bench.asks_before_emptying_or_rewriting(write);
    }
    for read in [
        "explain analyze format=row select * from {t}",
        "explain format=brief delete from {t}",
    ] {
        assert_eq!(bench.risk(read), Risk::Read, "{read}");
        bench.reads_freely(&bench.prod, read);
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

fn noop_functions() -> MutexGuard<'static, ()> {
    static SETTING: Mutex<()> = Mutex::new(());
    SETTING.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_reads_still_work_where_the_server_ignores_clauses() {
    let bench = Bench::new(Server::Tidb);
    let _turn = noop_functions();
    exec(&bench.plain, "set global tidb_enable_noop_functions = on");
    let session = bench.connect();
    let locked = bench.sql("select v from {t} where id = 1 lock in share mode");
    let locked = block_on(session.execute(None, &locked, 10)).map(drop);
    let found = bench.sql("select sql_calc_found_rows v from {t}");
    let found = block_on(session.execute(None, &found, 10)).map(drop);
    let poured = stream(&session, &bench.sql("select v from {t} order by id")).map(drop);
    exec(&bench.plain, "set global tidb_enable_noop_functions = off");
    assert_eq!((locked, found, poured), (Ok(()), Ok(()), Ok(())));
}

#[test]
fn postgres_a_held_cursor_runs_its_query() {
    let bench = Bench::new(Server::Postgres);
    exec(&bench.plain, &bench.sql("create sequence {s}.q"));
    let declare = "declare c cursor with hold for select setval('{s}.q', 500)";
    let ran = block_on(bench.prod.execute(None, &bench.sql(declare), 10));
    assert_eq!(bench.single("select last_value from {s}.q", 0), "1");
    assert_eq!(ran.map(drop), Err(Error::Refused(Refusal::NeedsSafeRun)));
    bench.not_in_a_safe_run(&[declare]);
    assert_eq!(bench.risk(declare), Risk::Write);
    let refused = block_on(bench.read_only().execute(None, &bench.sql(declare), 10));
    assert_eq!(refused.map(drop), Err(Error::ReadOnly));
    bench.reads_freely(
        &bench.prod,
        "declare r cursor with hold for select * from {t}",
    );
}

struct Settled<'a>(&'a Bench);

impl Drop for Settled<'_> {
    fn drop(&mut self) {
        let statement = format!("rollback prepared '{}'", self.0.schema);
        let _ = block_on(self.0.plain.execute_irreversible(None, &statement, 1));
    }
}

#[test]
fn postgres_a_prepared_transaction_is_not_settled_as_a_read() {
    let bench = Bench::new(Server::Postgres);
    let allowed = bench.single("show max_prepared_transactions", 0) != "0";
    let _settled = Settled(&bench);
    if allowed {
        for statement in [
            "begin".to_string(),
            "insert into {t} values (4, 4)".to_string(),
            format!("prepare transaction '{}'", bench.schema),
        ] {
            exec(&bench.plain, &bench.sql(&statement));
        }
    }
    let waiting = || {
        bench.single(
            "select count(*) from pg_prepared_xacts where gid = '{s}'",
            0,
        )
    };
    for settle in ["rollback prepared '{s}'", "commit prepared '{s}'"] {
        let read_only = bench.read_only();
        let refused = block_on(read_only.execute(None, &bench.sql(settle), 10));
        let ran = block_on(bench.prod.execute(None, &bench.sql(settle), 10));
        assert_eq!(refused.map(drop), Err(Error::ReadOnly), "{settle}");
        assert_eq!(
            ran.map(drop),
            Err(Error::Refused(Refusal::NeedsSafeRun)),
            "{settle}"
        );
        bench.not_in_a_safe_run(&[settle]);
        assert_eq!(bench.risk(settle), Risk::Write, "{settle}");
        assert_eq!(waiting(), if allowed { "1" } else { "0" }, "{settle}");
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

fn refused_while_prepared(bench: &Bench) {
    let session = bench.manual();
    for statement in [
        "prepare raica_drop from 'drop table if exists {s}.gone'",
        "update {t} set v = 9 where id = 1",
    ] {
        exec(&session, &bench.sql(statement));
    }
    let ran = block_on(session.execute(None, "execute raica_drop", 10));
    assert_eq!(
        ran.map(drop),
        Err(Error::Refused(Refusal::ImplicitCommit(1)))
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

fn ordinary_statements_run_while_writes_are_pending(server: Server, also: &[&str]) {
    let bench = Bench::new(server);
    let session = bench.manual();
    exec(&session, &bench.sql("update {t} set v = 9 where id = 1"));
    let ordinary = [
        "select * from {t}",
        "(select 1) union (select 2)",
        "with a as (select 1) select * from a",
        "show tables",
        "describe {t}",
        "desc {t}",
        "explain select * from {t}",
        "use {s}",
        "set @raica = 1",
        "prepare raica_read from 'select 1'",
        "deallocate prepare raica_read",
        "insert into {t} values (4, 4)",
        "replace into {t} values (4, 5)",
        "delete from {t} where id = 4",
        "do sleep(0)",
        "savepoint mine",
        "rollback to savepoint mine",
        "release savepoint mine",
    ];
    for statement in ordinary.iter().chain(also) {
        bench.reads_freely(&session, statement);
    }
    assert!(session.state().transaction.pending_writes() > 0);
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
fn mysql_a_prepared_statement_cannot_commit_pending_writes() {
    refused_while_prepared(&Bench::new(Server::Mysql));
}

#[test]
fn mysql_ordinary_statements_run_while_writes_are_pending() {
    ordinary_statements_run_while_writes_are_pending(
        Server::Mysql,
        &["table {t}", "values row(1)", "checksum table {t}"],
    );
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_a_statement_that_commits_is_refused_while_writes_are_pending() {
    let bench = Bench::new(Server::Mariadb);
    for statement in [
        "backup stage start",
        "backup lock {t}",
        "execute immediate 'drop table if exists {s}.gone'",
        "set statement max_statement_time=5 for execute immediate 'drop table if exists {s}.gone'",
    ] {
        bench.refused_while_pending(statement);
    }
    refused_while_prepared(&bench);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_ordinary_statements_run_while_writes_are_pending() {
    ordinary_statements_run_while_writes_are_pending(
        Server::Mariadb,
        &[
            "analyze select * from {t}",
            "set statement max_statement_time=5 for select 1",
            "values (1)",
        ],
    );
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_statement_that_commits_is_refused_while_writes_are_pending() {
    let bench = Bench::new(Server::Tidb);
    for statement in [
        "flashback table {s}.nothere",
        "recover table {s}.nothere",
        "/*T! flashback table {s}.nothere */",
    ] {
        bench.refused_while_pending(statement);
    }
    refused_while_prepared(&bench);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_ordinary_statements_run_while_writes_are_pending() {
    ordinary_statements_run_while_writes_are_pending(Server::Tidb, &["trace select 1"]);
}

#[test]
fn postgres_a_program_run_by_copy_is_not_offered_a_rollback() {
    let bench = Bench::new(Server::Postgres);
    let copy = "copy {t} from program 'echo 4,4' with (format csv)";
    bench.not_in_a_safe_run(&[copy]);
    bench.refused_outside_a_safe_run(copy);
    assert_eq!(bench.risk(copy), Risk::Write);
    assert_eq!(bench.values(), ["1", "2", "3"]);
    bench.roll_back_after_safe_run(&["copy {t} from '/dev/null'"], RowEffect::Inserted, 0);
}

#[test]
fn postgres_an_escaped_setting_name_cannot_lift_read_only() {
    let bench = Bench::new(Server::Postgres);
    let lift = r#"set U&"default_transaction_read\005Fonly" = off"#;
    let read_only = bench.read_only();
    let refused = block_on(read_only.execute(None, lift, 10)).map(drop);
    assert_eq!(refused, Err(Error::ReadOnly));
}

#[test]
fn postgres_transaction_settings_still_apply_under_manual_commit() {
    let bench = Bench::new(Server::Postgres);
    let session = bench.manual();
    for statement in [
        "set transaction isolation level serializable",
        "set transaction read write",
        "select * from {t}",
        "update {t} set v = 9 where id = 1",
        "savepoint mine",
        "update {t} set v = 8 where id = 2",
        "rollback to savepoint mine",
        "release savepoint mine",
    ] {
        bench.reads_freely(&session, statement);
    }
    assert_eq!(session.state().transaction.pending_writes(), 3);
    let broken = block_on(session.execute(None, "select nothing_of_that_name", 10));
    assert!(broken.is_err());
    assert_eq!(
        session.state().transaction,
        TransactionState::Failed { writes: 3 }
    );
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
fn mysql_preparing_a_statement_leaves_nothing_waiting() {
    let bench = Bench::new(Server::Mysql);
    let session = bench.manual();
    exec(&session, "prepare raica_read from 'select 1'");
    assert_eq!(session.state().transaction.pending_writes(), 0);
    exec(&session, "execute raica_read");
    block_on(session.rollback()).unwrap();
}

#[test]
fn postgres_a_manual_commit_session_still_shows_the_statement_it_ran() {
    let bench = Bench::new(Server::Postgres);
    let session = bench.manual();
    let statement = bench.sql("update {t} set v = 9 where id = 1");
    exec(&session, &statement);
    let shown = bench.single(
        "select query from pg_stat_activity where state = 'idle in transaction' and pid <> pg_backend_pid() and query like '%{s}%'",
        0,
    );
    assert_eq!(shown, statement);
    block_on(session.rollback()).unwrap();
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn a_mariadb_server_opens_under_a_mysql_connection() {
    let chosen = ConnectionProfile {
        engine: Engine::Mysql,
        ..Server::Mariadb.profile()
    };
    let session = connect(&chosen, Server::Mariadb.password()).unwrap();
    assert_eq!(session.engine(), Engine::Mysql);
    assert_eq!(session.server(), Engine::Mariadb);
    assert_eq!(texts(&rows(&session, "select 1"), 0), ["1"]);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_names_who_blocks_whom() {
    let bench = Bench::new(Server::Mariadb);
    let holder = bench.manual();
    exec(&holder, &bench.sql("update {t} set v = 9 where id = 1"));
    let holder_id: u64 = texts(&rows(&holder, "select connection_id()"), 0)[0]
        .parse()
        .unwrap();
    let waiting = bench.later("update {t} set v = 8 where id = 1");
    let viewer = bench.connect();
    let started = Instant::now();
    let blocked = loop {
        let listed = block_on(viewer.server_sessions()).unwrap();
        if let Some(blocked) = listed
            .sessions
            .iter()
            .find(|session| !session.blocked_by.is_empty())
        {
            assert_eq!(
                listed.blockers_unknown.as_deref(),
                Some("metadata_locks: performance_schema = OFF")
            );
            break blocked.clone();
        }
        assert!(started.elapsed() < HOLD, "nobody is blocked: {listed:?}");
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(blocked.blocked_by, [holder_id]);
    block_on(holder.rollback()).unwrap();
    waiting.join().unwrap().unwrap();

    let run = bench
        .safe_run(&["update {t} set v = 7 where id = 2"])
        .unwrap();
    let waiting = bench.later("update {t} set v = 6 where id = 2");
    let started = Instant::now();
    while run.waiting().is_empty() {
        assert!(started.elapsed() < HOLD, "the safe run names nobody");
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        run.waiting()[0].contains("set v = 6"),
        "{:?}",
        run.waiting()
    );
    run.decide(false);
    block_on(run.verdict()).unwrap();
    waiting.join().unwrap().unwrap();
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_undo_puts_rows_back_after_a_try_that_was_rolled_back() {
    let bench = Bench::new(Server::Mariadb);
    let capture = bench.committed_capture("update {t} set v = 9 where id = 1");
    assert_eq!(bench.values(), ["9", "2", "3"]);
    for commit in [false, true] {
        let work = Work::Undo(capture.clone());
        let undo = block_on(bench.prod.safe_run(None, work, 100, HOLD)).unwrap();
        undo.decide(commit);
        block_on(undo.verdict()).unwrap();
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs MySQL on 127.0.0.1:53306, see docs/develop.md"]
fn mysql_rows_run_through_explain_analyze_are_not_counted_from_the_plan() {
    let bench = Bench::new(Server::Mysql);
    bench.counts_nothing_from_a_plan(
        "explain analyze delete a from {t} a join {t} b on a.id = b.id",
    );
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_replacing_a_table_needs_confirming() {
    let bench = Bench::new(Server::Mariadb);
    let replace = "create or replace table {t} (id int primary key, v int)";
    bench.asks_before_emptying_or_rewriting(replace);
    bench.not_in_a_safe_run(&[replace]);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_oracle_mode_stays_off() {
    let bench = Bench::new(Server::Mariadb);
    let session = bench.connect();
    for statement in [
        "set sql_mode = 'ORACLE'",
        "set session sql_mode = 'oracle,STRICT_ALL_TABLES'",
        "select 1; set sql_mode = 'ORACLE'; select 2",
        "set statement sql_mode = 'ORACLE' for select 1",
    ] {
        let refused = block_on(session.execute(None, statement, 10)).map(drop);
        assert_eq!(
            refused,
            Err(Error::Refused(Refusal::OracleMode)),
            "{statement}"
        );
    }
    exec(&session, "execute immediate 'set sql_mode = ''ORACLE'''");
    let kept = texts(&rows(&session, "select @@session.sql_mode"), 0);
    assert!(!kept[0].split(',').any(|set| set == "ORACLE"), "{kept:?}");
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_a_system_versioned_table_is_not_undone() {
    let bench = Bench::new(Server::Mariadb);
    exec(
        &bench.plain,
        &bench.sql("alter table {t} add system versioning"),
    );
    let run = bench
        .safe_run(&["update {t} set v = 9 where id = 1"])
        .unwrap();
    assert_eq!(run.report().undo, Reversibility::Refused(NoUndo::NotATable));
    run.decide(false);
    block_on(run.verdict()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs MariaDB on 127.0.0.1:53310, see docs/develop.md"]
fn mariadb_lists_sequences_apart_from_tables() {
    let bench = Bench::new(Server::Mariadb);
    exec(&bench.plain, &bench.sql("create sequence {s}.numbers"));
    let tables = block_on(bench.plain.tables(&bench.schema)).unwrap();
    let names: Vec<&str> = tables
        .iter()
        .map(|found| found.table.name.as_str())
        .collect();
    assert_eq!(names, ["p"]);
    let objects = block_on(bench.plain.objects(&bench.schema)).unwrap();
    assert_eq!(objects.len(), 1, "{objects:?}");
    assert_eq!(objects[0].kind, ObjectKind::Sequence);
    let definition = block_on(bench.plain.definition(&objects[0])).unwrap();
    assert!(definition.unwrap().contains("CREATE SEQUENCE"));
}

fn counted(run: &Arc<dyn SafeRun>) -> Vec<(String, RowEffect, u64)> {
    run.report()
        .impacts
        .iter()
        .map(|impact| {
            let name = impact.table.rsplit('.').next().unwrap_or_default();
            (name.to_string(), impact.effect, impact.rows)
        })
        .collect()
}

fn discard(run: Arc<dyn SafeRun>) {
    run.decide(false);
    block_on(run.verdict()).unwrap();
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_tries_writes_before_committing_them() {
    let bench = Bench::new(Server::Cockroach);
    let update = "update {t} set v = 9 where id < 3";
    bench.refused_outside_a_safe_run(update);
    bench.roll_back_after_safe_run(&[update], RowEffect::Updated, 2);
    assert_eq!(bench.values(), ["1", "2", "3"]);
    let run = bench.safe_run(&[update]).unwrap();
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));
    assert_eq!(bench.values(), ["9", "9", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_counts_the_rows_a_safe_run_changed() {
    let bench = Bench::new(Server::Cockroach);
    exec(
        &bench.plain,
        &bench.sql("create table {s}.log (id int, v int)"),
    );
    for (statement, effect, rows) in [
        (
            "insert into {t} values (4, 4), (5, 5)",
            RowEffect::Inserted,
            2,
        ),
        ("delete from {t} where id > 1", RowEffect::Deleted, 2),
        (
            "upsert into {t} values (1, 7), (6, 6)",
            RowEffect::Touched,
            2,
        ),
        (
            "insert into {t} values (1, 1) on conflict (id) do update set v = 8",
            RowEffect::Touched,
            1,
        ),
        ("delete from {t} where id = 99", RowEffect::Deleted, 0),
    ] {
        let run = bench.safe_run(&[statement]).unwrap();
        assert_eq!(counted(&run), [("p".into(), effect, rows)], "{statement}");
        assert_eq!(run.report().uncounted, [], "{statement}");
        discard(run);
    }
    for statement in [
        "delete from {t} returning id",
        "with gone as (delete from {t} where id = 1 returning *) insert into {s}.log select * from gone",
        "select * from [delete from {t} returning id]",
    ] {
        let run = bench.safe_run(&[statement]).unwrap();
        assert_eq!(counted(&run), [], "{statement}");
        assert_eq!(
            run.report().uncounted,
            [Uncounted::NotARowCount],
            "{statement}"
        );
        discard(run);
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_lists_the_cascades_and_triggers_it_cannot_count() {
    let bench = Bench::new(Server::Cockroach);
    exec(
        &bench.plain,
        &bench.sql("create table {s}.child (id int primary key, p int references {t} (id) on delete cascade)"),
    );
    exec(
        &bench.plain,
        &bench.sql("create function {s}.keep() returns trigger language plpgsql as 'begin return new; end'"),
    );
    exec(
        &bench.plain,
        &bench.sql(
            "create trigger kept before update on {t} for each row execute function {s}.keep()",
        ),
    );
    let run = bench.safe_run(&["delete from {t} where id = 1"]).unwrap();
    assert_eq!(
        run.report().uncounted,
        [Uncounted::ForeignKey {
            table: bench.sql("{s}.child"),
            parent: bench.sql("{t}"),
            rule: "ON DELETE CASCADE".into(),
        }]
    );
    discard(run);
    let run = bench.safe_run(&["update {t} set v = 0"]).unwrap();
    assert_eq!(
        run.report().uncounted,
        [Uncounted::Trigger {
            name: "kept".into(),
            table: bench.sql("{t}"),
        }]
    );
    discard(run);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn a_cockroach_hidden_rowid_is_not_editable() {
    let bench = Bench::new(Server::Cockroach);
    exec(&bench.plain, &bench.sql("create table {s}.bare (v int)"));
    let structure =
        |name: &str| block_on(bench.plain.structure(&table(&bench.schema, name))).unwrap();
    let bare = structure("bare");
    assert_eq!(bare.primary_key(), Vec::<String>::new());
    let names: Vec<&str> = bare
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names, ["v"]);
    assert!(
        bare.indexes.iter().all(|index| !index.primary),
        "{:?}",
        bare.indexes
    );
    assert_eq!(structure("p").primary_key(), ["id"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_browses_the_tree() {
    let bench = Bench::new(Server::Cockroach);
    for statement in [
        "create view {s}.seen as select id from {t}",
        "create sequence {s}.numbers",
        "create type {s}.mood as enum ('glad', 'sad')",
        "create function {s}.one() returns int language sql as 'select 1'",
        "create function {s}.keep() returns trigger language plpgsql as 'begin return new; end'",
        "create trigger kept before update on {t} for each row execute function {s}.keep()",
    ] {
        exec(&bench.plain, &bench.sql(statement));
    }
    let schemas = block_on(bench.plain.schemas()).unwrap();
    assert!(schemas.contains(&bench.schema), "{schemas:?}");
    assert!(
        !schemas.contains(&"crdb_internal".to_string()),
        "{schemas:?}"
    );
    let tables = block_on(bench.plain.tables(&bench.schema)).unwrap();
    let names: Vec<&str> = tables
        .iter()
        .map(|found| found.table.name.as_str())
        .collect();
    assert_eq!(names, ["p", "seen"]);
    let structure = block_on(bench.plain.structure(&table(&bench.schema, "p"))).unwrap();
    assert!(structure.ddl.unwrap().starts_with("CREATE TABLE"));
    let view = block_on(bench.plain.structure(&table(&bench.schema, "seen"))).unwrap();
    assert!(view.ddl.unwrap().starts_with("CREATE VIEW"));
    let objects = block_on(bench.plain.objects(&bench.schema)).unwrap();
    let kinds: Vec<ObjectKind> = objects.iter().map(|object| object.kind).collect();
    for kind in [
        ObjectKind::Function,
        ObjectKind::Sequence,
        ObjectKind::Trigger,
        ObjectKind::Type,
    ] {
        assert!(kinds.contains(&kind), "{kind:?}: {objects:?}");
    }
    for object in &objects {
        let definition = block_on(bench.plain.definition(object))
            .unwrap_or_else(|error| panic!("{object:?}: {error}"));
        assert!(
            definition.is_some_and(|text| text.to_ascii_uppercase().contains("CREATE")),
            "{object:?}"
        );
    }
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_an_export_leaves_pending_writes_usable() {
    let bench = Bench::new(Server::Cockroach);
    let session = bench.manual();
    exec(&session, &bench.sql("update {t} set v = 10 where id = 1"));
    let poured = stream(&session, "select g from generate_series(1, 2500) as g").unwrap();
    assert_eq!(poured.rows.len(), 2500);
    exec(&session, &bench.sql("update {t} set v = 20 where id = 2"));
    let failed = stream(
        &session,
        "select 1 / (g - 1500) from generate_series(1, 2500) as g",
    );
    assert!(failed.is_err());
    exec(&session, &bench.sql("update {t} set v = 30 where id = 3"));
    block_on(session.commit()).unwrap();
    assert_eq!(bench.values(), ["10", "20", "30"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_an_export_keeps_a_read_only_transaction_read_only() {
    let bench = Bench::new(Server::Cockroach);
    let session = bench.manual();
    exec(&session, "set transaction read only");
    stream(&session, &bench.sql("select v from {t}")).unwrap();
    let written = block_on(session.execute(None, &bench.sql("update {t} set v = 9"), 10));
    assert!(written.is_err(), "{written:?}");
    block_on(session.rollback()).unwrap();
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_saves_grid_edits_imports_and_exports() {
    let bench = Bench::new(Server::Cockroach);
    let target = table(&bench.schema, "p");
    let change = RowChange::Update {
        key: vec![("id".into(), Cell::text("1"))],
        values: vec![("v".into(), Cell::text("10"))],
    };
    let work = Work::Changes {
        table: target.clone(),
        changes: vec![change],
    };
    let run = block_on(bench.prod.safe_run(None, work, 0, HOLD)).unwrap();
    assert_eq!(counted(&run), [("p".into(), RowEffect::Updated, 1)]);
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));

    let path = std::env::temp_dir().join(format!("{}.csv", bench.schema));
    std::fs::write(&path, "id,v\n4,40\n5,50\n").unwrap();
    let import = CsvImport {
        path: path.clone(),
        format: CsvFormat::default(),
        table: target,
        columns: ["id", "v"]
            .into_iter()
            .enumerate()
            .map(|(source, name)| ImportColumn {
                source,
                name: name.into(),
            })
            .collect(),
        first: vec!["id".into(), "v".into()],
        done: RowsDone::default(),
    };
    let run = block_on(bench.prod.safe_run(None, Work::Import(import), 0, HOLD)).unwrap();
    assert_eq!(counted(&run), [("p".into(), RowEffect::Inserted, 2)]);
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));
    std::fs::remove_file(path).unwrap();

    let exported = stream(
        &bench.connect(),
        &bench.sql("select v from {t} order by id"),
    )
    .unwrap();
    let values: Vec<Option<&str>> = exported.rows.iter().map(|row| row[0].as_text()).collect();
    assert_eq!(values, ["10", "2", "3", "40", "50"].map(Some));
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_cancel_stops_the_statement() {
    let session = connect(&Server::Cockroach.profile(), None).unwrap();
    cancel(&session, "select pg_sleep(30)", Duration::from_millis(400));
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn cockroach_answers_reads_and_refuses_every_write() {
    let bench = Bench::new(Server::Cockroach);
    let profile = Server::Cockroach.profile();
    let driver = registry().driver(profile.engine).expect("driver");
    let limits = ReadLimits {
        rows: 10,
        bytes: 64 * 1024,
        cell_bytes: 1024,
        time: Duration::from_secs(10),
    };
    let read = |statement: &str| {
        block_on(driver.read_only_query(&profile, None, &bench.sql(statement), limits))
    };
    let found = read("select v from {t} order by id").unwrap();
    assert_eq!(texts(&found, 0), ["1", "2", "3"]);
    for statement in [
        "delete from {t}",
        "select 1; delete from {t}",
        "with gone as (delete from {t} returning *) select * from gone",
        "select * from [delete from {t} returning id]",
        "select crdb_internal.force_retry('1s')",
        "select \"crdb_internal\".\"force_error\"('x', 'y')",
    ] {
        assert!(read(statement).is_err(), "{statement}");
    }
    assert_eq!(bench.values(), ["1", "2", "3"]);
    let hurried = ReadLimits {
        time: Duration::from_secs(2),
        ..limits
    };
    let started = Instant::now();
    let slept = block_on(driver.read_only_query(&profile, None, "select pg_sleep(30)", hurried));
    assert!(slept.is_err(), "{slept:?}");
    assert!(started.elapsed() < Duration::from_secs(8));

    let session = connect(
        &ConnectionProfile {
            read_only: true,
            ..Server::Cockroach.profile()
        },
        None,
    )
    .unwrap();
    assert_eq!(
        rows(&session, &bench.sql("select v from {t}")).rows.len(),
        3
    );
    for statement in [
        "delete from {t}",
        "select crdb_internal.force_error('x', 'y')",
        "set default_transaction_read_only = off",
    ] {
        let refused = block_on(session.execute(None, &bench.sql(statement), 10)).map(drop);
        assert_eq!(refused, Err(Error::ReadOnly), "{statement}");
    }
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn a_postgres_connection_refuses_a_cockroach_server() {
    let chosen = ConnectionProfile {
        engine: Engine::Postgres,
        ..Server::Cockroach.profile()
    };
    let refused = connect(&chosen, None).map(drop);
    assert_eq!(
        refused,
        Err(Error::Refused(Refusal::WrongServer(Engine::Cockroach)))
    );
}

#[test]
#[ignore = "needs PostgreSQL on 127.0.0.1:55433, see docs/develop.md"]
fn a_cockroach_connection_refuses_a_postgres_server() {
    let chosen = ConnectionProfile {
        engine: Engine::Cockroach,
        ..Server::Postgres.profile()
    };
    let refused = connect(&chosen, Server::Postgres.password()).map(drop);
    assert_eq!(
        refused,
        Err(Error::Refused(Refusal::WrongServer(Engine::Postgres)))
    );
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_tries_writes_before_committing_them() {
    let bench = Bench::new(Server::Tidb);
    let update = "update {t} set v = 9 where id < 3";
    bench.refused_outside_a_safe_run(update);
    bench.roll_back_after_safe_run(&[update], RowEffect::Updated, 2);
    bench.roll_back_after_safe_run(&["delete from {t}"], RowEffect::Deleted, 3);
    bench.roll_back_after_safe_run(&["insert into {t} values (4, 4)"], RowEffect::Inserted, 1);
    assert_eq!(bench.values(), ["1", "2", "3"]);
    bench.counts_nothing_from_a_plan("explain analyze delete from {t}");
    let run = bench.safe_run(&[update]).unwrap();
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));
    assert_eq!(bench.values(), ["9", "9", "3"]);
    exec(
        &bench.plain,
        &bench.sql(
            "create table {s}.child (id int primary key, p int, \
             foreign key (p) references {t} (id) on delete cascade)",
        ),
    );
    let run = bench.safe_run(&["delete from {t} where id = 1"]).unwrap();
    assert!(
        matches!(
            run.report().uncounted.as_slice(),
            [Uncounted::ForeignKey { .. }]
        ),
        "{:?}",
        run.report().uncounted
    );
    discard(run);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_browses_edits_imports_and_exports() {
    let bench = Bench::new(Server::Tidb);
    exec(&bench.plain, &bench.sql("create table {s}.bare (v int)"));
    exec(
        &bench.plain,
        &bench.sql("create view {s}.seen as select id from {t}"),
    );
    exec(&bench.plain, &bench.sql("create sequence {s}.numbers"));
    let schemas = block_on(bench.plain.schemas()).unwrap();
    assert!(schemas.contains(&bench.schema), "{schemas:?}");
    for hidden in [
        "information_schema",
        "metrics_schema",
        "performance_schema",
        "mysql",
        "sys",
    ] {
        assert!(
            !schemas.iter().any(|name| name.eq_ignore_ascii_case(hidden)),
            "{schemas:?}"
        );
    }
    let tables = block_on(bench.plain.tables(&bench.schema)).unwrap();
    let names: Vec<&str> = tables
        .iter()
        .map(|found| found.table.name.as_str())
        .collect();
    assert_eq!(names, ["bare", "p", "seen"]);
    let target = table(&bench.schema, "p");
    let structure = block_on(bench.plain.structure(&target)).unwrap();
    assert_eq!(structure.primary_key(), ["id"]);
    let bare = block_on(bench.plain.structure(&table(&bench.schema, "bare"))).unwrap();
    assert_eq!(bare.primary_key(), Vec::<String>::new());
    assert_eq!(bare.columns.len(), 1);
    let objects = block_on(bench.plain.objects(&bench.schema)).unwrap();
    let kinds: Vec<ObjectKind> = objects.iter().map(|object| object.kind).collect();
    assert_eq!(kinds, [ObjectKind::Sequence], "{objects:?}");
    let definition = block_on(bench.plain.definition(&objects[0])).unwrap();
    assert!(definition.unwrap().contains("CREATE SEQUENCE"));

    let work = Work::Changes {
        table: target.clone(),
        changes: vec![RowChange::Update {
            key: vec![("id".into(), Cell::text("1"))],
            values: vec![("v".into(), Cell::text("10"))],
        }],
    };
    let run = block_on(bench.prod.safe_run(None, work, 0, HOLD)).unwrap();
    assert_eq!(counted(&run), [("p".into(), RowEffect::Updated, 1)]);
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));

    let path = std::env::temp_dir().join(format!("{}.csv", bench.schema));
    std::fs::write(&path, "id,v\n4,40\n5,50\n").unwrap();
    let import = CsvImport {
        path: path.clone(),
        format: CsvFormat::default(),
        table: target,
        columns: ["id", "v"]
            .into_iter()
            .enumerate()
            .map(|(source, name)| ImportColumn {
                source,
                name: name.into(),
            })
            .collect(),
        first: vec!["id".into(), "v".into()],
        done: RowsDone::default(),
    };
    let run = block_on(bench.prod.safe_run(None, Work::Import(import), 0, HOLD)).unwrap();
    assert_eq!(counted(&run), [("p".into(), RowEffect::Inserted, 2)]);
    run.decide(true);
    assert_eq!(block_on(run.verdict()), Ok(Verdict::Committed));
    std::fs::remove_file(path).unwrap();

    let exported = stream(
        &bench.connect(),
        &bench.sql("select v from {t} order by id"),
    )
    .unwrap();
    let values: Vec<Option<&str>> = exported.rows.iter().map(|row| row[0].as_text()).collect();
    assert_eq!(values, ["10", "2", "3", "40", "50"].map(Some));
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_backticked_setting_cannot_open_the_server_to_plain_sets() {
    let bench = Bench::new(Server::Tidb);
    for statement in [
        "set @@`tidb_enable_legacy_instance_scope` = 1",
        "set tidb_general_log = 1",
    ] {
        let _ = block_on(bench.prod.execute(None, statement, 1));
    }
    let logging = bench.single("select @@global.tidb_general_log", 0);
    if logging != "0" {
        exec(&bench.connect(), "set global tidb_general_log = 0");
    }
    assert_eq!(logging, "0");
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_read_only_refuses_a_filter_that_reaches_outside_when_counting() {
    let bench = Bench::new(Server::Tidb);
    let counted = block_on(bench.read_only().count_rows(&PageRequest {
        table: table(&bench.schema, "p"),
        filter: Some("get_lock('raica_count', 0) = 1".into()),
        sort: Vec::new(),
        offset: 0,
        limit: 10,
    }));
    assert_eq!(counted, Err(Error::ReadOnly));
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_a_read_only_connection_can_change_database() {
    let bench = Bench::new(Server::Tidb);
    let session = bench.read_only();
    let used = block_on(session.execute(None, &bench.sql("use {s}"), 10)).unwrap();
    assert_eq!(used.switched.as_ref(), Some(&bench.schema));
    let read = block_on(session.execute(used.switched.as_deref(), "select v from p", 10));
    assert!(
        matches!(read.map(|done| done.outcome), Ok(Outcome::Rows(found)) if found.rows.len() == 3)
    );
}

#[test]
#[ignore = "needs CockroachDB on 127.0.0.1:53311, see docs/develop.md"]
fn a_cockroach_key_with_a_hidden_column_is_not_editable() {
    let bench = Bench::new(Server::Cockroach);
    exec(
        &bench.plain,
        &bench.sql(
            "create table {s}.halves (a int, b int not visible default 0, v int, \
             primary key (a, b))",
        ),
    );
    let structure = block_on(bench.plain.structure(&table(&bench.schema, "halves"))).unwrap();
    assert_eq!(structure.primary_key(), Vec::<String>::new());
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_read_only_refuses_every_write() {
    let bench = Bench::new(Server::Tidb);
    let _turn = noop_functions();
    for noop in ["off", "on"] {
        exec(
            &bench.plain,
            &format!("set global tidb_enable_noop_functions = {noop}"),
        );
        let session = bench.read_only();
        let toggled = bench.connect();
        block_on(toggled.set_read_only(true)).unwrap();
        for session in [&session, &toggled] {
            assert_eq!(rows(session, &bench.sql("select v from {t}")).rows.len(), 3);
            for statement in [
                "delete from {t}",
                "insert into {t} values (9, 9)",
                "select 1; delete from {t}",
                "select 1; select 2",
                "batch on id limit 1 delete from {t}",
                "explain analyze delete from {t}",
                "select nextval({s}.numbers)",
                "select load_file('/etc/hostname')",
                "select v from {t} for update",
                "set session transaction read write",
                "/*T! delete from {t} */",
            ] {
                let refused = block_on(session.execute(None, &bench.sql(statement), 10)).map(drop);
                assert_eq!(refused, Err(Error::ReadOnly), "{statement}");
            }
            let poured = stream(session, &bench.sql("select v from {t} order by id")).unwrap();
            assert_eq!(poured.rows.len(), 3);
        }
    }
    exec(&bench.plain, "set global tidb_enable_noop_functions = off");
    let reaching = stream(&bench.connect(), "select load_file('/etc/hostname')").map(drop);
    assert_eq!(reaching, Err(Error::Refused(Refusal::NotExportable)));
    assert_eq!(bench.values(), ["1", "2", "3"]);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_batch_dml_needs_confirming() {
    let bench = Bench::new(Server::Tidb);
    for statement in [
        "batch on id limit 1 delete from {t}",
        "batch limit 2 update {t} set v = 0",
        "batch on id limit 1 insert into {t} select id + 10, v from {t}",
    ] {
        bench.asks_before_emptying_or_rewriting(statement);
        bench.not_in_a_safe_run(&[statement]);
        bench.refused_while_pending(statement);
    }
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn tidb_cancel_stops_only_its_own_statement() {
    let bench = Bench::new(Server::Tidb);
    let other = bench.connect();
    let untouched = thread::spawn(move || {
        block_on(other.execute(None, "select sleep(3)", 1)).map(|done| done.outcome)
    });
    cancel(
        &bench.connect(),
        "select sleep(30)",
        Duration::from_millis(500),
    );
    let Ok(Outcome::Rows(finished)) = untouched.join().unwrap() else {
        panic!("the other statement was stopped");
    };
    assert_eq!(texts(&finished, 0), ["0"]);
}

#[test]
#[ignore = "needs TiDB on 127.0.0.1:53312, see docs/develop.md"]
fn a_mysql_connection_refuses_a_tidb_server() {
    for engine in [Engine::Mysql, Engine::Mariadb] {
        let chosen = ConnectionProfile {
            engine,
            ..Server::Tidb.profile()
        };
        let refused = connect(&chosen, None).map(drop);
        assert_eq!(
            refused,
            Err(Error::Refused(Refusal::WrongServer(Engine::Tidb)))
        );
    }
}

#[test]
#[ignore = "needs MySQL on 127.0.0.1:53306, see docs/develop.md"]
fn a_tidb_connection_refuses_a_mysql_server() {
    let chosen = ConnectionProfile {
        engine: Engine::Tidb,
        ..Server::Mysql.profile()
    };
    let refused = connect(&chosen, Server::Mysql.password()).map(drop);
    assert_eq!(
        refused,
        Err(Error::Refused(Refusal::WrongServer(Engine::Mysql)))
    );
}
