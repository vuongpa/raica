use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

use raica_domain::{
    ConnectionId, ConnectionProfile, Error, HistoryEntry, HistoryStore, Language, ProfileStore,
    Refusal, SavedTab, ScriptId, ScriptStore, TableKind, TableRef, Workspace, WorkspaceStore,
};
use raica_store::FileStore;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("raica-store-{}", ConnectionId::new().0)))
    }

    fn open(&self) -> FileStore {
        FileStore::open(self.0.join("nested")).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn starts_empty_when_files_are_missing() {
    let scratch = Scratch::new();
    let store = scratch.open();
    assert!(store.profiles().unwrap().is_empty());
    assert_eq!(store.password(ConnectionId::new()).unwrap(), None);
    assert!(store.recent(10).unwrap().is_empty());
    assert_eq!(store.load().unwrap(), Workspace::default());
    store.delete(ConnectionId::new()).unwrap();
}

#[test]
fn saves_updates_and_deletes_profiles_with_private_secrets() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let mut profile = ConnectionProfile {
        name: "một".into(),
        ..Default::default()
    };
    store.save(&profile, Some("s3cret")).unwrap();
    let secrets = scratch.0.join("nested/secrets.json");
    assert_eq!(
        fs::metadata(&secrets).unwrap().permissions().mode() & 0o777,
        0o600
    );
    profile.name = "hai".into();
    store.save(&profile, Some("s3cret")).unwrap();
    assert_eq!(scratch.open().profiles().unwrap(), [profile.clone()]);
    assert_eq!(
        store.password(profile.id).unwrap().as_deref(),
        Some("s3cret")
    );
    assert!(
        !fs::read_to_string(scratch.0.join("nested/connections.json"))
            .unwrap()
            .contains("s3cret")
    );
    for cleared in [Some(""), None] {
        store.save(&profile, Some("again")).unwrap();
        store.save(&profile, cleared).unwrap();
        assert_eq!(store.password(profile.id).unwrap(), None);
    }
    store.save(&profile, Some("again")).unwrap();
    store.delete(profile.id).unwrap();
    assert!(store.profiles().unwrap().is_empty());
    assert_eq!(store.password(profile.id).unwrap(), None);
    assert_eq!(fs::read_dir(scratch.0.join("nested")).unwrap().count(), 2);
}

#[test]
fn returns_newest_history_first_and_skips_broken_lines() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let entry = |statement: &str| HistoryEntry {
        connection: ConnectionId::new(),
        statement: statement.into(),
        executed_at: Default::default(),
        elapsed_ms: 1,
        error: None,
    };
    store.append(&entry("select 1")).unwrap();
    let path = scratch.0.join("nested/history.jsonl");
    let mut text = fs::read_to_string(&path).unwrap();
    text.push_str("{\"trunc");
    fs::write(&path, text).unwrap();
    store.append(&entry("select\n2")).unwrap();
    store.append(&entry("select 3")).unwrap();
    let statements: Vec<String> = store
        .recent(2)
        .unwrap()
        .into_iter()
        .map(|entry| entry.statement)
        .collect();
    assert_eq!(statements, ["select 3", "select\n2"]);
    assert_eq!(store.recent(100).unwrap().len(), 3);
}

#[test]
fn round_trips_the_workspace_and_reports_corruption() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let workspace = Workspace {
        tabs: vec![
            SavedTab::Script {
                connection: ConnectionId::new(),
                database: "shop".into(),
                script: ScriptId::new(),
            },
            SavedTab::Table {
                connection: ConnectionId::new(),
                database: String::new(),
                table: TableRef {
                    schema: "public".into(),
                    name: "orders".into(),
                },
                kind: TableKind::MaterializedView,
                filter: "id > 1".into(),
            },
        ],
        active: 0,
        dark_theme: true,
        language: Language::Vietnamese,
    };
    store.store(&workspace).unwrap();
    assert_eq!(store.load().unwrap(), workspace);
    fs::write(
        scratch.0.join("nested/workspace.json"),
        r#"{"tabs":[],"active":0,"dark_theme":true}"#,
    )
    .unwrap();
    assert_eq!(store.load().unwrap().language, Language::English);
    fs::write(scratch.0.join("nested/connections.json"), "not json").unwrap();
    assert!(store.profiles().is_err());
    assert!(store.save(&ConnectionProfile::default(), None).is_err());
}

#[test]
fn keeps_named_scripts_per_connection() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let (first, second) = (ConnectionId::new(), ConnectionId::new());
    assert!(store.scripts(first).unwrap().is_empty());
    assert_eq!(store.recent_script(first).unwrap(), None);

    let one = store.create_script(first, "").unwrap();
    let two = store.create_script(first, "select 2").unwrap();
    let elsewhere = store.create_script(second, "").unwrap();
    assert_eq!(
        [&one.name, &two.name, &elsewhere.name],
        ["Script", "Script-1", "Script"]
    );
    assert_eq!(store.recent_script(first).unwrap().unwrap().id, two.id);
    store.save_script(one.id, "select\n1").unwrap();
    assert_eq!(store.recent_script(first).unwrap().unwrap().id, one.id);
    assert_eq!(scratch.open().script(one.id).unwrap().1, "select\n1");

    assert_eq!(
        store.rename_script(two.id, " Script "),
        Err(Error::Refused(Refusal::DuplicateScriptName(
            "Script".into()
        )))
    );
    assert_eq!(
        store.rename_script(two.id, "  "),
        Err(Error::Refused(Refusal::EmptyScriptName))
    );
    assert_eq!(
        store.rename_script(two.id, "report").unwrap().name,
        "report"
    );
    assert_eq!(
        store.rename_script(two.id, "report").unwrap().name,
        "report"
    );

    let moved = store.move_script(one.id, second).unwrap();
    assert_eq!(
        (moved.connection, moved.name.as_str()),
        (second, "Script-1")
    );
    assert_eq!(store.scripts(second).unwrap().len(), 2);

    let file = scratch.0.join(format!("nested/scripts/{}.json", two.id.0));
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    fs::write(scratch.0.join("nested/scripts/broken.json"), "{").unwrap();
    store.delete_script(two.id).unwrap();
    store.delete_script(two.id).unwrap();
    assert!(store.scripts(first).unwrap().is_empty());
    let unknown = Err(Error::Refused(Refusal::UnknownScript));
    assert_eq!(store.save_script(two.id, "x"), unknown);
}

#[test]
fn moves_the_sql_tabs_of_an_old_workspace_into_scripts_once() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connection = ConnectionId::new();
    let old = format!(
        r#"{{"tabs":[
            {{"connection":"{id}","title":"SQL 1","content":"select 1"}},
            {{"connection":"{id}","title":"SQL 1","content":"select 2"}},
            {{"connection":"{id}","title":"orders","content":"raica-table:{{\"schema\":\"s\",\"name\":\"orders\",\"kind\":\"materialized\",\"filter\":\"id > 1\"}}"}}
        ],"active":2,"language":"Vietnamese"}}"#,
        id = connection.0
    );
    let path = scratch.0.join("nested/workspace.json");
    fs::write(&path, &old).unwrap();
    let workspace = store.load().unwrap();
    assert_eq!((workspace.active, workspace.tabs.len()), (2, 3));
    assert_eq!(workspace.language, Language::Vietnamese);
    let content = |tab: &SavedTab| match tab {
        SavedTab::Script { script, .. } => {
            let (info, content) = store.script(*script).unwrap();
            (info.name, content)
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(
        content(&workspace.tabs[0]),
        ("SQL 1".into(), "select 1".into())
    );
    assert_eq!(
        content(&workspace.tabs[1]),
        ("SQL 1-1".into(), "select 2".into())
    );
    assert_eq!(
        workspace.tabs[2],
        SavedTab::Table {
            connection,
            database: String::new(),
            table: TableRef {
                schema: "s".into(),
                name: "orders".into(),
            },
            kind: TableKind::MaterializedView,
            filter: "id > 1".into(),
        }
    );
    assert_eq!(store.load().unwrap(), workspace);

    fs::write(&path, &old).unwrap();
    assert_eq!(store.load().unwrap(), workspace);
    assert_eq!(store.scripts(connection).unwrap().len(), 2);
}
