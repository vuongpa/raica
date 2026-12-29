mod analyze;
mod app;
mod cli;
mod connections;
mod diagnostics;
mod dialogs;
mod export;
mod format;
mod grid;
mod history;
mod i18n;
mod keymap;
mod mcp;
mod navigator;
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

use crate::{cli::Command, services::Services};

const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

fn open_store() -> Arc<FileStore> {
    match FileStore::open(FileStore::default_root(), system_keyring()) {
        Ok(store) => Arc::new(store),
        Err(error) => {
            eprintln!("Could not open the config directory: {error}");
            std::process::exit(1);
        }
    }
}

fn main() {
    match cli::parse(std::env::args().skip(1)) {
        Command::Window => window(),
        Command::Mcp => serve_mcp(),
        Command::Version => println!("{}", cli::version()),
        Command::Help => cli::print_help(),
        Command::Unknown(argument) => cli::refuse(&argument),
    }
}

fn serve_mcp() {
    std::thread::spawn(raica_drivers::sweep_orphaned_tunnels);
    let store = open_store();
    let assistant = mcp::Assistant {
        drivers: raica_drivers::registry(),
        profiles: store.clone(),
        history: store,
    };
    if let Err(error) = mcp::serve(&assistant) {
        eprintln!("The MCP connection failed: {error}");
        std::process::exit(1);
    }
}

fn window() {
    let store = open_store();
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
