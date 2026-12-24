use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use raica_domain::{
    ConnectionId, ConnectionProfile, Error, PasswordHome, PasswordUpdate, ProfileStore, Refusal,
    duplicate_connection, unused_name,
};
use raica_store::{FileStore, Keyring, KeyringError};

#[derive(Clone, Copy, Default, PartialEq)]
enum State {
    #[default]
    Working,
    Absent,
    Locked,
}

#[derive(Default)]
struct Inside {
    state: State,
    passwords: BTreeMap<String, String>,
    writes_left: Option<usize>,
    garbles: bool,
}

#[derive(Default)]
struct MemoryKeyring(Mutex<Inside>);

impl MemoryKeyring {
    fn change(&self, change: impl FnOnce(&mut Inside)) {
        change(&mut self.0.lock().unwrap());
    }

    fn passwords(&self) -> Vec<String> {
        self.0.lock().unwrap().passwords.values().cloned().collect()
    }

    fn answer<T>(&self, work: impl FnOnce(&mut Inside) -> T) -> Result<T, KeyringError> {
        let mut inside = self.0.lock().unwrap();
        match inside.state {
            State::Working => Ok(work(&mut inside)),
            State::Absent => Err(KeyringError::Absent),
            State::Locked => Err(KeyringError::Unreachable("locked".into())),
        }
    }
}

impl Keyring for MemoryKeyring {
    fn check(&self) -> Result<(), KeyringError> {
        self.answer(|_| ())
    }

    fn read(&self, id: &str) -> Result<Option<String>, KeyringError> {
        self.answer(|inside| inside.passwords.get(id).cloned())
    }

    fn write(&self, id: &str, password: &str) -> Result<(), KeyringError> {
        self.answer(|inside| {
            match inside.writes_left {
                Some(0) => return Err(KeyringError::Unreachable("gave up".into())),
                Some(left) => inside.writes_left = Some(left - 1),
                None => {}
            }
            let kept = if inside.garbles { "" } else { password };
            inside.passwords.insert(id.into(), kept.into());
            Ok(())
        })?
    }

    fn remove(&self, id: &str) -> Result<(), KeyringError> {
        self.answer(|inside| {
            inside.passwords.remove(id);
        })
    }
}

struct Scratch {
    root: PathBuf,
    keyring: Arc<MemoryKeyring>,
}

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("raica-vault-{}", ConnectionId::new().0));
        fs::create_dir_all(&root).unwrap();
        Self {
            root,
            keyring: Arc::new(MemoryKeyring::default()),
        }
    }

    fn launch(&self) -> FileStore {
        FileStore::open(self.root.clone(), self.keyring.clone()).unwrap()
    }

    fn file(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.root.join(name)).ok()
    }

    fn old_secrets(&self) -> (ConnectionId, ConnectionId, String) {
        let (first, second) = (ConnectionId::new(), ConnectionId::new());
        let text = format!(r#"{{"{}":"one","{}":"two"}}"#, first.0, second.0);
        fs::write(self.root.join("secrets.json"), &text).unwrap();
        (first, second, text)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn set(password: &str) -> PasswordUpdate {
    PasswordUpdate::Set(password.into())
}

fn password(store: &FileStore, id: ConnectionId) -> Option<String> {
    store.password(id).unwrap()
}

fn locked(outcome: raica_domain::Result<impl std::fmt::Debug>) {
    assert!(
        matches!(outcome, Err(Error::Refused(Refusal::KeyringUnreachable(_)))),
        "{outcome:?}"
    );
}

#[test]
fn passwords_go_to_the_keyring_and_not_to_any_file() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let profile = ConnectionProfile::default();
    store.save(&profile, &set("s3cret")).unwrap();
    assert_eq!(store.password_home().unwrap(), PasswordHome::Keyring);
    assert_eq!(scratch.keyring.passwords(), ["s3cret"]);
    for entry in fs::read_dir(&scratch.root).unwrap() {
        let text = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains("s3cret"), "{text}");
    }
    assert_eq!(
        password(&scratch.launch(), profile.id).as_deref(),
        Some("s3cret")
    );
    store.delete(profile.id).unwrap();
    assert!(scratch.keyring.passwords().is_empty());
    assert_eq!(password(&store, profile.id), None);
}

#[test]
fn without_a_keyring_passwords_stay_in_a_private_file() {
    let scratch = Scratch::new();
    scratch
        .keyring
        .change(|inside| inside.state = State::Absent);
    let store = scratch.launch();
    let profile = ConnectionProfile::default();
    assert_eq!(store.password_home().unwrap(), PasswordHome::File);
    store.save(&profile, &set("s3cret")).unwrap();
    store.settle_passwords().unwrap();
    assert_eq!(password(&store, profile.id).as_deref(), Some("s3cret"));
    assert_eq!(
        fs::metadata(scratch.root.join("secrets.json"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(scratch.file("secrets.json.bak"), None);
}

#[test]
fn a_locked_keyring_gets_nothing_written_to_a_file_and_nothing_overwritten() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let mut profile = ConnectionProfile::default();
    store.save(&profile, &set("kept")).unwrap();
    scratch
        .keyring
        .change(|inside| inside.state = State::Locked);
    assert_eq!(store.password_home().unwrap(), PasswordHome::Unreachable);
    locked(store.password(profile.id));
    locked(store.save(&profile, &set("new")));
    locked(store.save(&ConnectionProfile::default(), &set("other")));
    profile.name = "renamed".into();
    store.save(&profile, &PasswordUpdate::Keep).unwrap();
    assert_eq!(scratch.file("secrets.json"), None);
    scratch
        .keyring
        .change(|inside| inside.state = State::Working);
    assert_eq!(password(&store, profile.id).as_deref(), Some("kept"));
}

#[test]
fn a_machine_that_used_its_keyring_does_not_fall_back_to_a_file() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let profile = ConnectionProfile::default();
    store.save(&profile, &set("kept")).unwrap();
    scratch
        .keyring
        .change(|inside| inside.state = State::Absent);
    assert_eq!(store.password_home().unwrap(), PasswordHome::Unreachable);
    locked(store.password(profile.id));
    locked(store.save(&profile, &set("new")));
    assert_eq!(scratch.file("secrets.json"), None);
}

#[test]
fn the_old_file_is_backed_up_and_the_backup_goes_on_a_later_launch() {
    let scratch = Scratch::new();
    let (first, second, _) = scratch.old_secrets();
    let store = scratch.launch();
    store.settle_passwords().unwrap();
    assert_eq!(scratch.file("secrets.json"), None);
    assert!(scratch.file("secrets.json.bak").unwrap().contains("two"));
    assert_eq!(
        fs::metadata(scratch.root.join("secrets.json.bak"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    let later = scratch.launch();
    later.settle_passwords().unwrap();
    assert_eq!(scratch.file("secrets.json.bak"), None);
    assert_eq!(password(&later, first).as_deref(), Some("one"));
    assert_eq!(password(&later, second).as_deref(), Some("two"));
}

#[test]
fn a_migration_that_fails_midway_loses_no_password() {
    for broken in [
        |inside: &mut Inside| inside.writes_left = Some(1),
        |inside: &mut Inside| inside.writes_left = Some(0),
        |inside: &mut Inside| inside.garbles = true,
        |inside: &mut Inside| inside.state = State::Locked,
        |inside: &mut Inside| inside.state = State::Absent,
    ] {
        let scratch = Scratch::new();
        let (first, second, original) = scratch.old_secrets();
        scratch.keyring.change(broken);
        let store = scratch.launch();
        let _ = store.settle_passwords();
        assert_eq!(scratch.file("secrets.json"), Some(original));
        assert_eq!(password(&store, first).as_deref(), Some("one"));
        assert_eq!(password(&store, second).as_deref(), Some("two"));
        scratch.keyring.change(|inside| {
            inside.state = State::Working;
            inside.writes_left = None;
            inside.garbles = false;
        });
        scratch.launch().settle_passwords().unwrap();
        assert_eq!(scratch.file("secrets.json"), None);
        assert_eq!(password(&store, first).as_deref(), Some("one"));
        assert_eq!(password(&store, second).as_deref(), Some("two"));
    }
}

#[test]
fn the_backup_stays_while_the_keyring_cannot_give_it_back() {
    let scratch = Scratch::new();
    let (first, _, _) = scratch.old_secrets();
    scratch.launch().settle_passwords().unwrap();
    scratch
        .keyring
        .change(|inside| inside.state = State::Locked);
    scratch.launch().settle_passwords().unwrap();
    assert!(scratch.file("secrets.json.bak").is_some());
    scratch.keyring.change(|inside| {
        inside.state = State::Working;
        inside.passwords.clear();
    });
    let store = scratch.launch();
    store.settle_passwords().unwrap();
    assert!(scratch.file("secrets.json.bak").is_some());
    assert_eq!(password(&store, first).as_deref(), Some("one"));
}

#[test]
fn a_cleared_password_does_not_come_back_from_the_backup() {
    let scratch = Scratch::new();
    let (first, second, _) = scratch.old_secrets();
    let store = scratch.launch();
    store.settle_passwords().unwrap();
    store.delete(first).unwrap();
    assert!(!scratch.file("secrets.json.bak").unwrap().contains("one"));
    store.delete(second).unwrap();
    assert_eq!(scratch.file("secrets.json.bak"), None);
    assert!(scratch.keyring.passwords().is_empty());
}

#[test]
fn a_password_deleted_while_the_keyring_was_locked_is_removed_later() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let profile = ConnectionProfile::default();
    store.save(&profile, &set("kept")).unwrap();
    scratch
        .keyring
        .change(|inside| inside.state = State::Locked);
    store.delete(profile.id).unwrap();
    assert_eq!(password(&store, profile.id), None);
    scratch
        .keyring
        .change(|inside| inside.state = State::Working);
    scratch.launch().settle_passwords().unwrap();
    assert!(scratch.keyring.passwords().is_empty());
}

fn shop() -> ConnectionProfile {
    ConnectionProfile {
        name: "shop".into(),
        host: "db.example.com".into(),
        user: "app".into(),
        ..ConnectionProfile::default()
    }
}

#[test]
fn a_duplicate_keeps_the_settings_and_the_password_under_its_own_id() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let original = ConnectionProfile {
        ai_access: true,
        ..shop()
    };
    store.save(&original, &set("s3cret")).unwrap();
    let name = unused_name("shop copy".into(), &store.profiles().unwrap());
    duplicate_connection(&store, &original, name).unwrap();
    let saved = store.profiles().unwrap();
    let copy = saved.iter().find(|found| found.id != original.id).unwrap();
    assert_eq!(copy.name, "shop copy");
    assert_eq!(copy.host, original.host);
    assert!(
        !copy.ai_access,
        "a copy is not open to AI tools until asked"
    );
    assert_eq!(password(&store, copy.id).as_deref(), Some("s3cret"));
    assert_eq!(password(&store, original.id).as_deref(), Some("s3cret"));
    assert_eq!(scratch.keyring.passwords(), ["s3cret", "s3cret"]);
    assert_eq!(unused_name("shop copy".into(), &saved), "shop copy 2");
}

#[test]
fn a_connection_whose_password_cannot_be_read_is_not_duplicated() {
    let scratch = Scratch::new();
    let store = scratch.launch();
    let original = shop();
    store.save(&original, &set("s3cret")).unwrap();
    scratch
        .keyring
        .change(|inside| inside.state = State::Locked);
    locked(duplicate_connection(&store, &original, "shop copy".into()));
    assert_eq!(store.profiles().unwrap().len(), 1);
}
