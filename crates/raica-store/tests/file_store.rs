use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, sync::Arc};

use chrono::{TimeDelta, Utc};
use raica_domain::{
    Accent, Capture, ConnectionId, ConnectionProfile, Density, Error, GridFont, GridLines,
    HistoryEntry, HistoryStore, KeywordCase, Language, LineSpacing, PasswordUpdate, ProfileStore,
    Refusal, Reversed, SavedTab, ScriptFile, ScriptId, ScriptStore, Settings, SshTunnel, TableKind,
    TableRef, ThemeChoice, TreeSide, UndoColumn, UndoId, UndoRecord, UndoRow, UndoStore, UndoTable,
    ValueForm, Workspace, WorkspaceStore,
};
use raica_store::{FileStore, Keyring, KeyringError};

struct NoKeyring;

impl Keyring for NoKeyring {
    fn check(&self) -> Result<(), KeyringError> {
        Err(KeyringError::Absent)
    }

    fn read(&self, _: &str) -> Result<Option<String>, KeyringError> {
        Err(KeyringError::Absent)
    }

    fn write(&self, _: &str, _: &str) -> Result<(), KeyringError> {
        Err(KeyringError::Absent)
    }

    fn remove(&self, _: &str) -> Result<(), KeyringError> {
        Err(KeyringError::Absent)
    }
}

fn set(password: &str) -> PasswordUpdate {
    PasswordUpdate::Set(password.into())
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("raica-store-{}", ConnectionId::new().0)))
    }

    fn open(&self) -> FileStore {
        FileStore::open(self.0.join("nested"), Arc::new(NoKeyring)).unwrap()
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
    store.save(&profile, &set("s3cret")).unwrap();
    let secrets = scratch.0.join("nested/secrets.json");
    assert_eq!(
        fs::metadata(&secrets).unwrap().permissions().mode() & 0o777,
        0o600
    );
    profile.name = "hai".into();
    store.save(&profile, &PasswordUpdate::Keep).unwrap();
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
    store.save(&profile, &set("again")).unwrap();
    store.save(&profile, &PasswordUpdate::Clear).unwrap();
    assert_eq!(store.password(profile.id).unwrap(), None);
    store.save(&profile, &set("again")).unwrap();
    store.delete(profile.id).unwrap();
    assert!(store.profiles().unwrap().is_empty());
    assert_eq!(store.password(profile.id).unwrap(), None);
    assert_eq!(fs::read_dir(scratch.0.join("nested")).unwrap().count(), 1);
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
        undo: None,
        from_ai: false,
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

fn chosen_settings() -> Settings {
    let mut settings = Settings::default();
    settings.interface.accent = Accent::Teal;
    settings.interface.font = Some("DejaVu Sans".into());
    settings.interface.font_size = 16;
    settings.interface.density = Density::Comfortable;
    settings.interface.radius = 4;
    settings.tree.font_size = 15;
    settings.tree.side = TreeSide::Right;
    settings.tree.row_counts = false;
    settings.editor.font = Some("DejaVu Sans Mono".into());
    settings.editor.font_size = 18;
    settings.editor.spacing = LineSpacing::Loose;
    settings.editor.tab_width = 4;
    settings.editor.wrap = false;
    settings.editor.line_numbers = false;
    settings.editor.suggest = false;
    settings.editor.keyword_case = KeywordCase::Lower;
    settings.grid.font = GridFont::Code;
    settings.grid.font_size = 14;
    settings.grid.density = Density::Comfortable;
    settings.grid.stripes = false;
    settings.grid.lines = GridLines::Horizontal;
    settings.grid.null_text = "∅".into();
    settings.grid.rows_per_load = 500;
    settings.window.status_bar = false;
    settings.window.reopen_tabs = false;
    settings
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
        theme: ThemeChoice::Light,
        language: Language::Vietnamese,
        local_reviewed: true,
        editor_height: Some(320),
        settings: chosen_settings(),
    };
    store.store(&workspace).unwrap();
    assert_eq!(store.load().unwrap(), workspace);
    fs::write(
        scratch.0.join("nested/workspace.json"),
        r#"{"tabs":[],"active":0,"dark_theme":true}"#,
    )
    .unwrap();
    assert_eq!(store.load().unwrap().language, Language::English);
    assert_eq!(store.load().unwrap().theme, ThemeChoice::Dark);
    assert_eq!(store.load().unwrap().editor_height, None);
    assert_eq!(store.load().unwrap().settings, Settings::default());
    fs::write(
        scratch.0.join("nested/workspace.json"),
        r#"{"version":2,"tabs":[],"settings":{"grid":{"font_size":14},"editor":{"font_size":99}}}"#,
    )
    .unwrap();
    let partial = store.load().unwrap().settings;
    assert_eq!(partial.grid.font_size, 14);
    assert_eq!(partial.grid.rows_per_load, 200);
    assert_eq!(partial.editor.font_size, 22);
    assert_eq!(partial.interface, Settings::default().interface);
    fs::write(
        scratch.0.join("nested/workspace.json"),
        r#"{"tabs":[],"active":0,"dark_theme":false}"#,
    )
    .unwrap();
    assert_eq!(store.load().unwrap().theme, ThemeChoice::System);
    fs::write(scratch.0.join("nested/connections.json"), "not json").unwrap();
    assert!(store.profiles().is_err());
    assert!(
        store
            .save(&ConnectionProfile::default(), &PasswordUpdate::Keep)
            .is_err()
    );
}

fn json(path: &std::path::Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn backs_up_files_of_an_older_version_before_upgrading_them() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connections = scratch.0.join("nested/connections.json");
    let workspace = scratch.0.join("nested/workspace.json");
    let old_connections = format!(
        r#"[{{"id":"{}","name":"old","engine":"mysql","host":"db","environment":"prod"}}]"#,
        ConnectionId::new().0
    );
    let old_workspace = r#"{"tabs":[],"active":0,"dark_theme":true,"language":"Vietnamese"}"#;
    fs::write(&connections, &old_connections).unwrap();
    fs::write(&workspace, old_workspace).unwrap();

    let profiles = store.profiles().unwrap();
    assert_eq!(profiles[0].name, "old");
    let loaded = store.load().unwrap();
    assert_eq!(loaded.theme, ThemeChoice::Dark);
    assert_eq!(fs::read_to_string(&connections).unwrap(), old_connections);

    store.save(&profiles[0], &PasswordUpdate::Keep).unwrap();
    store.store(&loaded).unwrap();
    store.save(&profiles[0], &PasswordUpdate::Keep).unwrap();
    store.store(&loaded).unwrap();
    assert_eq!(json(&connections)["version"], 6);
    assert_eq!(json(&workspace)["version"], 2);
    assert_eq!(store.profiles().unwrap(), profiles);
    assert_eq!(store.load().unwrap(), loaded);
    for (name, content) in [
        ("connections.json.v1.bak", old_connections.as_str()),
        ("workspace.json.v1.bak", old_workspace),
    ] {
        let backup = scratch.0.join("nested").join(name);
        assert_eq!(fs::read_to_string(&backup).unwrap(), content);
        assert_eq!(
            fs::metadata(&backup).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert!(!scratch.0.join("nested/connections.json.v1-2.bak").exists());

    fs::write(&connections, "[]").unwrap();
    store.save(&profiles[0], &PasswordUpdate::Keep).unwrap();
    assert_eq!(
        fs::read_to_string(scratch.0.join("nested/connections.json.v1.bak")).unwrap(),
        old_connections
    );
    assert_eq!(
        fs::read_to_string(scratch.0.join("nested/connections.json.v1-2.bak")).unwrap(),
        "[]"
    );
}

#[test]
fn a_version_2_file_is_kept_aside_before_a_tunnel_is_written_into_it() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connections = scratch.0.join("nested/connections.json");
    let old = format!(
        r#"{{"version":2,"connections":[{{"id":"{}","name":"orders","host":"db","environment":"prod"}}]}}"#,
        ConnectionId::new().0
    );
    fs::write(&connections, &old).unwrap();
    let mut profile = store.profiles().unwrap().remove(0);
    assert_eq!(profile.ssh, None);
    profile.ssh = Some(SshTunnel {
        host: "bastion".into(),
        port: Some(2222),
        user: "deploy".into(),
        key_path: "~/.ssh/deploy".into(),
    });
    store.save(&profile, &PasswordUpdate::Keep).unwrap();
    assert_eq!(store.profiles().unwrap(), [profile]);
    assert_eq!(json(&connections)["version"], 6);
    assert_eq!(
        fs::read_to_string(scratch.0.join("nested/connections.json.v2.bak")).unwrap(),
        old
    );
}

#[test]
fn refuses_to_touch_files_written_by_a_newer_version() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connections = scratch.0.join("nested/connections.json");
    let workspace = scratch.0.join("nested/workspace.json");
    let newer_connections = r#"{"version":7,"connections":[],"folders":["a"]}"#;
    let newer_workspace = r#"{"version":3,"tabs":[]}"#;
    fs::write(&connections, newer_connections).unwrap();
    fs::write(&workspace, newer_workspace).unwrap();
    let newer =
        |path: &std::path::Path| Error::Refused(Refusal::NewerFile(path.display().to_string()));

    assert_eq!(store.profiles(), Err(newer(&connections)));
    assert_eq!(
        store.save(&ConnectionProfile::default(), &set("secret")),
        Err(newer(&connections))
    );
    assert_eq!(store.delete(ConnectionId::new()), Err(newer(&connections)));
    assert_eq!(store.load(), Err(newer(&workspace)));
    assert_eq!(store.store(&Workspace::default()), Err(newer(&workspace)));
    assert_eq!(fs::read_to_string(&connections).unwrap(), newer_connections);
    assert_eq!(fs::read_to_string(&workspace).unwrap(), newer_workspace);
    assert!(!scratch.0.join("nested/secrets.json").exists());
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

fn undo_record(connection: ConnectionId, age: TimeDelta) -> UndoRecord {
    let row = |id: &str| UndoRow {
        before: Some(vec![id.to_string(), "'before'".into()]),
        after: None,
    };
    UndoRecord {
        id: UndoId::new(),
        connection,
        database: "shop".into(),
        statement: "delete from orders".into(),
        saved_at: Utc::now() - age,
        capture: Capture {
            reversed: Reversed::Delete,
            target: UndoTable {
                table: TableRef {
                    schema: "public".into(),
                    name: "orders".into(),
                },
                columns: vec![UndoColumn {
                    name: "id".into(),
                    type_name: "int4".into(),
                    key: true,
                    form: ValueForm::Text,
                }],
                origin: vec!["server".into()],
            },
            rows: vec![row("'1'"), row("'2'")],
        },
    }
}

fn undo_files(scratch: &Scratch) -> Vec<PathBuf> {
    fs::read_dir(scratch.0.join("nested/undo"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

#[test]
fn keeps_undo_data_private_and_shrinks_it_in_place() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let record = undo_record(ConnectionId::new(), TimeDelta::zero());
    store.keep_undo(&record).unwrap();
    assert_eq!(store.undo_record(record.id).unwrap(), Some(record.clone()));
    assert_eq!(store.undo_ids().unwrap(), [record.id]);

    let mode = |path: &PathBuf| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&scratch.0.join("nested/undo")), 0o700);
    assert_eq!(mode(&undo_files(&scratch)[0]), 0o600);

    let restored = Capture {
        rows: record.capture.rows[..1].to_vec(),
        ..record.capture.clone()
    };
    let shorter = record.clone().without(&restored).unwrap();
    store.keep_undo(&shorter).unwrap();
    assert_eq!(undo_files(&scratch).len(), 1);
    assert_eq!(store.undo_record(record.id).unwrap(), Some(shorter.clone()));
    assert_eq!(shorter.without(&record.capture), None);

    store.forget_undo(record.id).unwrap();
    assert_eq!(store.undo_record(record.id).unwrap(), None);
    assert!(undo_files(&scratch).is_empty());
}

#[test]
fn deletes_undo_data_after_seven_days() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connection = ConnectionId::new();
    let old = undo_record(connection, TimeDelta::days(7));
    let young = undo_record(connection, TimeDelta::days(7) - TimeDelta::minutes(5));
    store.keep_undo(&old).unwrap();
    let written = undo_files(&scratch)[0].clone();
    let mut interrupted = written.clone().into_os_string();
    interrupted.push(".1.tmp");
    fs::write(&interrupted, "half of the old rows").unwrap();
    store.keep_undo(&young).unwrap();

    store.prune_undo().unwrap();
    assert_eq!(store.undo_ids().unwrap(), [young.id]);
    assert_eq!(store.undo_record(old.id).unwrap(), None);
    assert_eq!(undo_files(&scratch).len(), 1);
}

#[test]
fn deleting_a_connection_deletes_its_undo_data() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let gone = undo_record(ConnectionId::new(), TimeDelta::zero());
    let stays = undo_record(ConnectionId::new(), TimeDelta::zero());
    store.keep_undo(&gone).unwrap();
    store.keep_undo(&stays).unwrap();
    store.delete(gone.connection).unwrap();
    assert_eq!(store.undo_ids().unwrap(), [stays.id]);
}

#[test]
fn keeps_the_link_between_a_script_and_its_file() {
    let scratch = Scratch::new();
    let store = scratch.open();
    let connection = ConnectionId::new();
    let on_disk = |synced: &str| ScriptFile {
        path: "/work/report.sql".into(),
        synced: synced.into(),
    };

    let opened = store
        .open_script_file(connection, "report", on_disk("\u{feff}select 1;\r\n"))
        .unwrap();
    assert_eq!(opened.name, "report");
    let (info, content) = scratch.open().script(opened.id).unwrap();
    assert_eq!(content, "select 1;\r\n");
    let file = info.file.unwrap();
    assert_eq!(file.encode(&content), file.synced);

    let changed_outside = store
        .open_script_file(connection, "report", on_disk("select 2;"))
        .unwrap();
    assert_eq!(changed_outside.id, opened.id);
    assert_eq!(store.script(opened.id).unwrap().1, "select 2;");

    store.save_script(opened.id, "select 3;").unwrap();
    let kept = store
        .open_script_file(connection, "report", on_disk("select 4;"))
        .unwrap();
    assert_eq!(store.script(opened.id).unwrap().1, "select 3;");
    assert_eq!(kept.file.unwrap().synced, "select 2;");

    let linked = store.link_script(opened.id, on_disk("select 3;")).unwrap();
    assert_eq!(linked.file.unwrap().synced, "select 3;");
    assert_eq!(store.scripts(connection).unwrap().len(), 1);
}
