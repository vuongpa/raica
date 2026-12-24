mod support;

use std::{fs, sync::Arc};

use raica_domain::{
    ConnectionId, ConnectionProfile, Engine, Session, TableRef,
    sql::{TableChange, qualified_name, quote_identifier, table_change_template},
};
use support::*;

const PASSWORD: Option<&str> = Some("raica");
const AWKWARD: &str = "order \"of\" `things`; --x";

type Db = Arc<dyn Session>;

fn run(session: &Db, statement: &str) -> Result<(), String> {
    block_on(session.execute_irreversible(None, statement, 10))
        .map(drop)
        .map_err(|error| error.to_string())
}

fn must(session: &Db, statement: &str) {
    run(session, statement).unwrap_or_else(|error| panic!("{statement}: {error}"));
}

fn count(session: &Db, table: &TableRef) -> String {
    let name = qualified_name(session.engine().dialect(), table);
    texts(&rows(session, &format!("select count(*) from {name}")), 0).remove(0)
}

fn follows_the_tree(session: &Db, schema: &str) {
    let engine = session.engine();
    let parent = TableRef {
        schema: schema.into(),
        name: AWKWARD.into(),
    };
    let child = TableRef {
        schema: schema.into(),
        name: "child".into(),
    };
    let renamed = TableRef {
        schema: schema.into(),
        name: "renamed".into(),
    };
    let named = qualified_name(engine.dialect(), &parent);
    let referenced = match engine {
        Engine::Sqlite => quote_identifier(engine.dialect(), &parent.name),
        _ => named.clone(),
    };
    must(
        session,
        &format!("create table {named} (id int primary key)"),
    );
    must(
        session,
        &format!(
            "create table {} (id int primary key, parent_id int, \
             foreign key (parent_id) references {referenced} (id))",
            qualified_name(engine.dialect(), &child)
        ),
    );
    must(session, &format!("insert into {named} values (1)"));
    must(
        session,
        &format!(
            "insert into {} values (1, 1)",
            qualified_name(engine.dialect(), &child)
        ),
    );
    let generated =
        |table: &TableRef, change| table_change_template(engine.dialect(), table, change);

    assert!(run(session, &generated(&parent, TableChange::Truncate)).is_err());
    assert!(run(session, &generated(&parent, TableChange::Drop)).is_err());
    assert_eq!(count(session, &parent), "1");
    assert_eq!(count(session, &child), "1");

    let unchanged = run(session, &generated(&parent, TableChange::Rename));
    assert_eq!(unchanged.is_ok(), engine == Engine::Mysql, "{unchanged:?}");
    assert_eq!(count(session, &parent), "1");

    must(session, &generated(&child, TableChange::Truncate));
    assert_eq!(count(session, &child), "0");
    must(session, &generated(&child, TableChange::Drop));

    let rename = generated(&parent, TableChange::Rename);
    let old = quote_identifier(engine.dialect(), &parent.name);
    let at = rename.rfind(&old).unwrap();
    let edited = format!(
        "{}{}{}",
        &rename[..at],
        quote_identifier(engine.dialect(), &renamed.name),
        &rename[at + old.len()..]
    );
    must(session, &edited);
    assert_eq!(count(session, &renamed), "1");
    must(session, &generated(&renamed, TableChange::Truncate));
    assert_eq!(count(session, &renamed), "0");
    must(session, &generated(&renamed, TableChange::Drop));
    assert!(block_on(session.structure(&renamed)).is_err());
}

#[test]
fn postgres_runs_the_statements_the_tree_writes() {
    let profile = ConnectionProfile {
        engine: Engine::Postgres,
        host: "127.0.0.1".into(),
        port: Some(55433),
        user: "postgres".into(),
        database: "raica".into(),
        ..Default::default()
    };
    let session = connect(&profile, PASSWORD).unwrap();
    let schema = format!("tree_{}", ConnectionId::new().0.simple());
    must(&session, &format!("create schema {schema}"));
    follows_the_tree(&session, &schema);
    must(&session, &format!("drop schema {schema} cascade"));
}

#[test]
fn mysql_runs_the_statements_the_tree_writes_in_the_table_s_own_database() {
    let profile = ConnectionProfile {
        engine: Engine::Mysql,
        host: "127.0.0.1".into(),
        port: Some(53306),
        user: "root".into(),
        database: "raica".into(),
        ..Default::default()
    };
    let session = connect(&profile, PASSWORD).unwrap();
    let schema = format!("tree_{}", ConnectionId::new().0.simple());
    must(&session, &format!("create database {schema}"));
    follows_the_tree(&session, &schema);
    must(&session, &format!("drop database {schema}"));
}

#[test]
fn sqlite_runs_the_statements_the_tree_writes() {
    let path = std::env::temp_dir().join(format!("raica-tree-{}.db", ConnectionId::new().0));
    fs::File::create(&path).unwrap();
    let profile = ConnectionProfile {
        engine: Engine::Sqlite,
        database: path.display().to_string(),
        ..Default::default()
    };
    let session = connect(&profile, None).unwrap();
    follows_the_tree(&session, "main");
    drop(session);
    fs::remove_file(&path).unwrap();
}
