mod app;
mod connections;
mod dialogs;
mod export;
mod format;
mod grid;
mod history;
mod i18n;
mod keymap;
mod navigator;
mod safe_run;
mod safety;
mod services;
mod sql;
mod table;
mod workbench;

use std::sync::Arc;

use raica_store::{FileStore, system_keyring};

use crate::services::Services;

fn main() {
    let store = match FileStore::open(FileStore::default_root(), system_keyring()) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("Could not open the config directory: {error}");
            std::process::exit(1);
        }
    };
    let settling = store.clone();
    std::thread::spawn(move || {
        if let Err(error) = settling.settle_passwords() {
            eprintln!("Could not move the saved passwords into the keyring: {error}");
        }
    });
    std::thread::spawn(raica_drivers::sweep_orphaned_tunnels);
    app::run(Services {
        drivers: raica_drivers::registry(),
        profiles: store.clone(),
        history: store.clone(),
        workspace: store.clone(),
        scripts: store,
    });
}
