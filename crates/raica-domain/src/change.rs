use crate::{Cell, TableRef};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: String,
    pub descending: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub table: TableRef,
    pub filter: Option<String>,
    pub sort: Vec<Sort>,
    pub offset: u64,
    pub limit: u64,
}

pub type ColumnValues = Vec<(String, Cell)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowChange {
    Update {
        key: ColumnValues,
        values: ColumnValues,
    },
    Insert {
        values: ColumnValues,
    },
    Delete {
        key: ColumnValues,
    },
}
