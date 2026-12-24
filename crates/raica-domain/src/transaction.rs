use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommitMode {
    #[default]
    Auto,
    Manual,
    Safe,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TransactionState {
    #[default]
    Idle,
    Open {
        writes: u32,
    },
    Failed {
        writes: u32,
    },
    Lost {
        writes: u32,
    },
    Unknown {
        writes: u32,
    },
}

impl TransactionState {
    pub fn pending_writes(self) -> u32 {
        match self {
            TransactionState::Idle => 0,
            TransactionState::Open { writes }
            | TransactionState::Failed { writes }
            | TransactionState::Lost { writes }
            | TransactionState::Unknown { writes } => writes,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionState {
    pub commit_mode: CommitMode,
    pub read_only: bool,
    pub importing: u32,
    pub transaction: TransactionState,
    pub rows: u64,
    pub opened: Option<Instant>,
    pub touched: Option<Instant>,
}
