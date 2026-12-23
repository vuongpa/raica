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
mod safety;
mod services;
mod sql;
mod table;
mod workbench;

use std::sync::Arc;

use raica_store::FileStore;

use crate::services::Services;

fn main() {
    let store = match FileStore::open(FileStore::default_root()) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("Could not open the config directory: {error}");
            std::process::exit(1);
        }
    };
    app::run(Services {
        drivers: raica_drivers::registry(),
        profiles: store.clone(),
        history: store.clone(),
        workspace: store.clone(),
        scripts: store,
    });
}
