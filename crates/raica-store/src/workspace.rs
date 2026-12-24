use raica_domain::{
    ConnectionId, Language, Result, SavedTab, Settings, TableKind, TableRef, ThemeChoice, Workspace,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::scripts::ScriptFolder;

const TABLE_MARKER: &str = "raica-table:";
pub(crate) const WORKSPACE_VERSION: u64 = 2;

#[derive(Serialize)]
pub(crate) struct CurrentWorkspace<'a> {
    version: u64,
    #[serde(flatten)]
    workspace: &'a Workspace,
}

impl<'a> CurrentWorkspace<'a> {
    pub fn new(workspace: &'a Workspace) -> Self {
        Self {
            version: WORKSPACE_VERSION,
            workspace,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct StoredWorkspace {
    tabs: Vec<StoredTab>,
    active: usize,
    dark_theme: bool,
    theme: Option<ThemeChoice>,
    language: Language,
    local_reviewed: bool,
    editor_height: Option<u32>,
    settings: Settings,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredTab {
    Current(SavedTab),
    Legacy(LegacyTab),
}

#[derive(Deserialize)]
struct LegacyTab {
    connection: ConnectionId,
    title: String,
    content: String,
}

impl LegacyTab {
    fn migrate(self, scripts: &ScriptFolder) -> Result<SavedTab> {
        let table = self
            .content
            .strip_prefix(TABLE_MARKER)
            .and_then(|body| serde_json::from_str::<Value>(body).ok());
        let Some(body) = table else {
            let script = scripts.adopt(self.connection, &self.title, &self.content)?;
            return Ok(SavedTab::Script {
                connection: self.connection,
                database: String::new(),
                script: script.id,
            });
        };
        let text = |key: &str| body[key].as_str().unwrap_or_default().to_string();
        Ok(SavedTab::Table {
            connection: self.connection,
            database: String::new(),
            table: TableRef {
                schema: text("schema"),
                name: text("name"),
            },
            kind: match body["kind"].as_str() {
                Some("view") => TableKind::View,
                Some("materialized") => TableKind::MaterializedView,
                _ => TableKind::Table,
            },
            filter: text("filter"),
        })
    }
}

impl StoredWorkspace {
    pub fn is_legacy(&self) -> bool {
        self.tabs
            .iter()
            .any(|tab| matches!(tab, StoredTab::Legacy(_)))
    }

    pub fn migrate(self, scripts: &ScriptFolder) -> Result<Workspace> {
        let tabs = self
            .tabs
            .into_iter()
            .map(|tab| match tab {
                StoredTab::Current(tab) => Ok(tab),
                StoredTab::Legacy(tab) => tab.migrate(scripts),
            })
            .collect::<Result<_>>()?;
        Ok(Workspace {
            tabs,
            active: self.active,
            theme: self.theme.unwrap_or(if self.dark_theme {
                ThemeChoice::Dark
            } else {
                ThemeChoice::System
            }),
            language: self.language,
            local_reviewed: self.local_reviewed,
            editor_height: self.editor_height,
            settings: self.settings.sanitized(),
        })
    }
}
