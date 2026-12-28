use raica_domain::{Column, ColumnKind, Dialect, Engine};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    GridResult,
    QueryResult,
    ReadOnlyConnection,
    View,
    Engine,
    NoPrimaryKey,
    BinaryKey,
    BinaryColumn(String),
    BitColumn(String),
    BinaryValue,
    Busy,
}

#[derive(Clone, Default)]
pub struct EditAccess {
    modify: Option<Lock>,
    insert: Option<Lock>,
    columns: Vec<Option<Lock>>,
}

impl EditAccess {
    pub fn new(modify: Option<Lock>) -> Self {
        Self {
            modify,
            ..Default::default()
        }
    }

    pub fn locked(reason: Lock) -> Self {
        Self {
            modify: Some(reason.clone()),
            insert: Some(reason),
            columns: Vec::new(),
        }
    }

    pub fn guarding(mut self, engine: Engine, columns: &[Column], keys: &[&str]) -> Self {
        let binary_key = columns.iter().any(|column| {
            column.kind == ColumnKind::Binary && keys.contains(&column.name.as_str())
        });
        if binary_key {
            self.modify.get_or_insert(Lock::BinaryKey);
        }
        self.columns = columns
            .iter()
            .map(|column| column_lock(engine, column))
            .collect();
        self
    }

    pub fn row(&self, is_new: bool) -> Option<Lock> {
        if is_new {
            self.insert.clone()
        } else {
            self.modify.clone()
        }
    }

    pub fn cell(&self, is_new: bool, column: usize) -> Option<Lock> {
        self.row(is_new)
            .or_else(|| self.columns.get(column).cloned().flatten())
    }

    pub fn read_only(&self) -> bool {
        matches!(
            self.insert,
            Some(
                Lock::GridResult
                    | Lock::QueryResult
                    | Lock::ReadOnlyConnection
                    | Lock::View
                    | Lock::Engine
            )
        )
    }
}

fn has_bit_text(dialect: Dialect) -> bool {
    match dialect {
        Dialect::Mysql => true,
        Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            false
        }
    }
}

fn column_lock(engine: Engine, column: &Column) -> Option<Lock> {
    if column.kind == ColumnKind::Binary {
        Some(Lock::BinaryColumn(column.name.clone()))
    } else if has_bit_text(engine.dialect()) && column.type_name == "bit" {
        Some(Lock::BitColumn(column.name.clone()))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, type_name: &str, kind: ColumnKind) -> Column {
        Column {
            name: name.into(),
            type_name: type_name.into(),
            kind,
        }
    }

    #[test]
    fn locks_binary_and_mysql_bit_columns() {
        let columns = [
            column("id", "int", ColumnKind::Number),
            column("flag", "bit", ColumnKind::Number),
            column("blob", "blob", ColumnKind::Binary),
        ];
        let mysql = EditAccess::default().guarding(Engine::Mysql, &columns, &["id"]);
        assert!(mysql.cell(false, 0).is_none());
        assert!(mysql.cell(false, 1).is_some());
        assert!(mysql.cell(true, 2).is_some());
        assert!(mysql.row(false).is_none());

        let postgres = EditAccess::default().guarding(Engine::Postgres, &columns, &["blob"]);
        assert!(postgres.cell(true, 1).is_none());
        assert!(postgres.row(false).is_some());
        assert!(postgres.row(true).is_none());

        let oracle = EditAccess::default().guarding(Engine::Oracle, &columns, &["id"]);
        assert!(oracle.cell(false, 1).is_none());
        assert!(oracle.row(false).is_none());
    }
}
