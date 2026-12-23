use std::collections::BTreeMap;

use security_framework::passwords::{get_generic_password, set_generic_password};

use super::{Keyring, KeyringError};

const SERVICE: &str = "Raica";
const ACCOUNT: &str = "connection passwords";
const ITEM_NOT_FOUND: i32 = -25300;

type Passwords = BTreeMap<String, String>;

pub(super) struct Keychain;

fn unreachable(reason: impl std::fmt::Display) -> KeyringError {
    KeyringError::Unreachable(reason.to_string())
}

fn load() -> Result<Passwords, KeyringError> {
    match get_generic_password(SERVICE, ACCOUNT) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(unreachable),
        Err(error) if error.code() == ITEM_NOT_FOUND => Ok(Passwords::new()),
        Err(error) => Err(unreachable(error)),
    }
}

fn keep(passwords: &Passwords) -> Result<(), KeyringError> {
    let bytes = serde_json::to_vec(passwords).map_err(unreachable)?;
    set_generic_password(SERVICE, ACCOUNT, &bytes).map_err(unreachable)
}

impl Keyring for Keychain {
    fn check(&self) -> Result<(), KeyringError> {
        Ok(())
    }

    fn read(&self, id: &str) -> Result<Option<String>, KeyringError> {
        Ok(load()?.remove(id))
    }

    fn write(&self, id: &str, password: &str) -> Result<(), KeyringError> {
        let mut passwords = load()?;
        passwords.insert(id.to_string(), password.to_string());
        keep(&passwords)
    }

    fn remove(&self, id: &str) -> Result<(), KeyringError> {
        let mut passwords = load()?;
        if passwords.remove(id).is_some() {
            keep(&passwords)?;
        }
        Ok(())
    }
}
