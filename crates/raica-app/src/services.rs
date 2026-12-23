use std::sync::Arc;

use raica_domain::{
    DriverRegistry, HistoryStore, ProfileStore, ScriptStore, UndoStore, WorkspaceStore,
};

#[derive(Clone)]
pub struct Services {
    pub drivers: DriverRegistry,
    pub profiles: Arc<dyn ProfileStore>,
    pub history: Arc<dyn HistoryStore>,
    pub workspace: Arc<dyn WorkspaceStore>,
    pub scripts: Arc<dyn ScriptStore>,
    pub undo: Arc<dyn UndoStore>,
}
