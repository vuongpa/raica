use std::{fs, process::Command};

use raica_domain::{
    ConnectionId, ConnectionProfile, Error, PasswordHome, PasswordUpdate, ProfileStore, Refusal,
};
use raica_store::{FileStore, KeyringError, system_keyring};

fn isolated() {
    let bus = std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default();
    assert!(
        bus.contains("raica-keyring"),
        "run this through scripts/keyring-test.sh, never against your own keyring"
    );
}

#[test]
#[ignore = "needs the private keyring that scripts/keyring-test.sh starts"]
fn stores_reads_and_forgets_through_a_real_secret_service() {
    isolated();
    let keyring = system_keyring();
    let id = ConnectionId::new().0.to_string();
    assert_eq!(keyring.check(), Ok(()));
    assert_eq!(keyring.read(&id), Ok(None));
    keyring.write(&id, "first ✓").unwrap();
    keyring.write(&id, "second ✓").unwrap();
    assert_eq!(keyring.read(&id), Ok(Some("second ✓".into())));
    keyring.remove(&id).unwrap();
    assert_eq!(keyring.read(&id), Ok(None));
}

#[test]
#[ignore = "needs the private keyring that scripts/keyring-test.sh starts"]
fn reports_no_keyring_when_nothing_provides_one() {
    isolated();
    if std::env::var_os("RAICA_TEST_NO_PROVIDER").is_none() {
        return;
    }
    assert_eq!(system_keyring().check(), Err(KeyringError::Absent));
}

#[test]
#[ignore = "needs the private keyring that scripts/keyring-test.sh starts"]
fn a_locked_keyring_is_unreachable_and_nothing_goes_to_a_file() {
    isolated();
    if std::env::var_os("RAICA_TEST_LOCKED").is_none() {
        return;
    }
    let root = std::env::temp_dir().join(format!("raica-locked-{}", ConnectionId::new().0));
    let store = FileStore::open(root.clone(), system_keyring()).unwrap();
    let profile = ConnectionProfile::default();
    store
        .save(&profile, &PasswordUpdate::Set("kept".into()))
        .unwrap();
    let locked = Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--dest=org.freedesktop.secrets",
            "/org/freedesktop/secrets",
            "org.freedesktop.Secret.Service.Lock",
            "array:objpath:/org/freedesktop/secrets/collection/login",
        ])
        .output()
        .unwrap();
    assert!(locked.status.success(), "{locked:?}");
    for outcome in [
        store.password(profile.id).map(|_| ()),
        store.save(&profile, &PasswordUpdate::Set("new".into())),
    ] {
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::KeyringUnreachable(_)))),
            "{outcome:?}"
        );
    }
    assert_eq!(store.password_home(), Ok(PasswordHome::Keyring));
    assert!(!root.join("secrets.json").exists());
    fs::remove_dir_all(&root).unwrap();
}
