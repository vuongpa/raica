#[cfg(target_os = "macos")]
mod keychain;
#[cfg(not(target_os = "macos"))]
mod secret_service;

use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyringError {
    Absent,
    Unreachable(String),
}

pub trait Keyring: Send + Sync {
    fn check(&self) -> Result<(), KeyringError>;
    fn read(&self, id: &str) -> Result<Option<String>, KeyringError>;
    fn write(&self, id: &str, password: &str) -> Result<(), KeyringError>;
    fn remove(&self, id: &str) -> Result<(), KeyringError>;
}

#[cfg(target_os = "macos")]
pub fn system_keyring() -> Arc<dyn Keyring> {
    Arc::new(keychain::Keychain)
}

#[cfg(not(target_os = "macos"))]
pub fn system_keyring() -> Arc<dyn Keyring> {
    Arc::new(secret_service::SecretServiceKeyring)
}
