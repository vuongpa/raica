mod app;
mod connections;
mod diagnostics;
mod dialogs;
mod export;
mod format;
mod grid;
mod history;
mod i18n;
mod keymap;
mod navigator;
mod pro;
mod safe_run;
mod safety;
mod server_messages;
mod services;
mod sessions;
mod sql;
mod startup;
mod table;
mod undo;
mod workbench;

use std::{sync::Arc, time::Duration};

use raica_domain::UndoStore as _;
use raica_store::{FileStore, system_keyring};

use crate::services::Services;

const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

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
    let pruning = store.clone();
    std::thread::spawn(move || {
        loop {
            if let Err(error) = pruning.prune_undo() {
                eprintln!("Could not delete old undo data: {error}");
            }
            std::thread::sleep(PRUNE_EVERY);
        }
    });
    app::run(Services {
        drivers: raica_drivers::registry(),
        profiles: store.clone(),
        history: store.clone(),
        workspace: store.clone(),
        scripts: store.clone(),
        undo: store,
    });
}
