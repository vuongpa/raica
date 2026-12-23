use std::collections::{BTreeMap, HashMap};

use raica_domain::{Error, TableRef, TableStructure, TableSummary};

#[derive(Default)]
pub struct Catalog {
    pub databases: Vec<String>,
    pub schemas: Vec<String>,
    pub tables: BTreeMap<String, Vec<TableSummary>>,
    pub structures: HashMap<TableRef, TableStructure>,
    pub loading: bool,
    pub error: Option<Error>,
}

impl Catalog {
    pub fn all_tables(&self) -> impl Iterator<Item = &TableSummary> {
        self.tables.values().flatten()
    }

    pub fn resolve(&self, schema: Option<&str>, name: &str) -> Option<&TableRef> {
        self.all_tables()
            .map(|summary| &summary.table)
            .find(|table| {
                table.name.eq_ignore_ascii_case(name)
                    && schema.is_none_or(|schema| table.schema.eq_ignore_ascii_case(schema))
            })
    }
}
