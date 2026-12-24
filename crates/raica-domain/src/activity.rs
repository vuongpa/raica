#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSession {
    pub id: u64,
    pub user: String,
    pub database: String,
    pub client: String,
    pub state: String,
    pub seconds: Option<u64>,
    pub statement: Option<String>,
    pub blocked_by: Vec<u64>,
    pub opened: Option<String>,
    pub statement_opened: Option<String>,
    pub busy: bool,
    pub own: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSessions {
    pub sessions: Vec<ServerSession>,
    pub others_hidden: bool,
    pub blockers_unknown: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAction {
    Cancel,
    Terminate,
}
