use std::collections::HashMap;

use secret_service::{
    EncryptionType, Error,
    blocking::{Collection, SecretService},
};

use super::{Keyring, KeyringError};

const APPLICATION: &str = "raica";
const LABEL: &str = "Raica connection password";
const SESSION_COLLECTION: &str = "/collection/session";

pub(super) struct SecretServiceKeyring;

fn failure(error: Error) -> KeyringError {
    let reason = error.to_string();
    let no_bus = reason.contains("failed to connect to") && reason.contains("os error 2");
    let no_provider = no_bus
        || matches!(error, Error::Unavailable)
        || reason.contains("ServiceUnknown")
        || reason.contains("NameHasNoOwner");
    if no_provider {
        KeyringError::Absent
    } else {
        KeyringError::Unreachable(reason)
    }
}

fn connect() -> Result<SecretService<'static>, KeyringError> {
    SecretService::connect(EncryptionType::Dh).map_err(failure)
}

fn lasting_collection<'a>(service: &'a SecretService<'a>) -> Result<Collection<'a>, KeyringError> {
    for alias in ["default", "login"] {
        match service.get_collection_by_alias(alias) {
            Ok(collection) if !collection.collection_path.ends_with(SESSION_COLLECTION) => {
                return Ok(collection);
            }
            Ok(_) | Err(Error::NoResult) => {}
            Err(error) => return Err(failure(error)),
        }
    }
    Err(KeyringError::Absent)
}

fn unlocked<'a>(service: &'a SecretService<'a>) -> Result<Collection<'a>, KeyringError> {
    let collection = lasting_collection(service)?;
    if collection.is_locked().map_err(failure)? {
        collection.unlock().map_err(failure)?;
        collection.ensure_unlocked().map_err(failure)?;
    }
    Ok(collection)
}

fn attributes(id: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", APPLICATION), ("connection", id)])
}

impl Keyring for SecretServiceKeyring {
    fn check(&self) -> Result<(), KeyringError> {
        let service = connect()?;
        lasting_collection(&service)?;
        Ok(())
    }

    fn read(&self, id: &str) -> Result<Option<String>, KeyringError> {
        let service = connect()?;
        let collection = unlocked(&service)?;
        let items = collection.search_items(attributes(id)).map_err(failure)?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        let secret = item.get_secret().map_err(failure)?;
        String::from_utf8(secret)
            .map(Some)
            .map_err(|error| KeyringError::Unreachable(error.to_string()))
    }

    fn write(&self, id: &str, password: &str) -> Result<(), KeyringError> {
        let service = connect()?;
        let collection = unlocked(&service)?;
        collection
            .create_item(
                LABEL,
                attributes(id),
                password.as_bytes(),
                true,
                "text/plain",
            )
            .map_err(failure)?;
        Ok(())
    }

    fn remove(&self, id: &str) -> Result<(), KeyringError> {
        let service = connect()?;
        let collection = unlocked(&service)?;
        for item in collection.search_items(attributes(id)).map_err(failure)? {
            item.delete().map_err(failure)?;
        }
        Ok(())
    }
}
