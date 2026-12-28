use std::collections::HashSet;

use gpui::SharedString;
use raica_domain::{Cell, ColumnKind, ResultSet, Sort};
use raica_ui::{Column, IconName, RowMark, SortDirection, TableSource};

use crate::{
    grid::{ChangeSet, EditAccess, Lock, changes, document},
    i18n::Strings,
};

pub struct GridSource {
    pub result: ResultSet,
    pub changes: ChangeSet,
    pub access: EditAccess,
    pub frozen: bool,
    pub sort: Vec<Sort>,
    pub implicit_sort: bool,
    pub keys: HashSet<String>,
    pub links: HashSet<String>,
    pub strings: &'static dyn Strings,
}

impl GridSource {
    pub fn new(strings: &'static dyn Strings) -> Self {
        Self {
            result: ResultSet::default(),
            changes: ChangeSet::default(),
            access: EditAccess::locked(Lock::GridResult),
            frozen: false,
            sort: Vec::new(),
            implicit_sort: false,
            keys: HashSet::new(),
            links: HashSet::new(),
            strings,
        }
    }

    pub fn row_lock(&self, is_new: bool) -> Option<Lock> {
        if self.frozen {
            return Some(Lock::Busy);
        }
        self.access.row(is_new)
    }

    pub fn cell_lock(&self, row: usize, column: usize) -> Option<Lock> {
        if self.frozen {
            return Some(Lock::Busy);
        }
        self.access.cell(self.is_new(row), column)
    }

    pub fn total_rows(&self) -> usize {
        self.result.rows.len() + self.changes.inserted_len()
    }

    pub fn value(&self, row: usize, column: usize) -> Option<&Cell> {
        self.changes.cell(&self.result.rows, row, column)
    }

    pub fn is_new(&self, row: usize) -> bool {
        row >= self.result.rows.len()
    }

    pub fn display(&self, row: usize, column: usize) -> raica_ui::Cell {
        let json = self
            .result
            .columns
            .get(column)
            .is_some_and(|column| column.kind == ColumnKind::Json);
        let cell = match self.value(row, column) {
            Some(Cell::Text(value)) => {
                let cell = raica_ui::Cell::text(value.to_string());
                let tag = if json {
                    document::type_tag(value)
                } else {
                    None
                };
                match tag {
                    Some(tag) => cell.tag(tag),
                    None => cell,
                }
            }
            Some(Cell::Binary(length)) => raica_ui::Cell::text(self.strings.bytes(*length as u64)),
            Some(Cell::Null) => raica_ui::Cell::null(),
            None if self.is_new(row) => raica_ui::Cell::text(self.strings.default_value()),
            None => raica_ui::Cell::null(),
        };
        cell.edited(self.changes.is_edited(row, column))
    }
}

impl TableSource for GridSource {
    fn column_count(&self) -> usize {
        self.result.columns.len()
    }

    fn column(&self, column: usize) -> Column {
        let source = &self.result.columns[column];
        let sorted = self.sort.iter().position(|sort| sort.column == source.name);
        let mut header = Column::new(source.name.clone())
            .detail(source.type_name.clone())
            .numeric(source.kind == ColumnKind::Number)
            .sort(sorted.map(|rank| {
                if self.sort[rank].descending {
                    SortDirection::Descending
                } else {
                    SortDirection::Ascending
                }
            }))
            .sort_rank(sorted.filter(|_| self.sort.len() > 1).map(|rank| rank + 1));
        if self.keys.contains(&source.name) {
            header = header.icon(IconName::Key);
        } else if self.links.contains(&source.name) {
            header = header.icon(IconName::Link);
        }
        header
    }

    fn row_count(&self) -> usize {
        self.total_rows()
    }

    fn cell(&self, row: usize, column: usize) -> raica_ui::Cell {
        let linked = self.links.contains(&self.result.columns[column].name);
        self.display(row, column).link(linked && !self.is_new(row))
    }

    fn row_mark(&self, row: usize) -> RowMark {
        match self.changes.mark(self.result.rows.len(), row) {
            changes::RowMark::Clean => RowMark::Unchanged,
            changes::RowMark::Inserted => RowMark::Inserted,
            changes::RowMark::Deleted => RowMark::Deleted,
        }
    }
}

pub struct RecordSource {
    pub rows: Vec<(SharedString, raica_ui::Cell)>,
    pub column_title: SharedString,
    pub value_title: SharedString,
}

impl TableSource for RecordSource {
    fn column_count(&self) -> usize {
        2
    }

    fn column(&self, column: usize) -> Column {
        Column::new(if column == 0 {
            self.column_title.clone()
        } else {
            self.value_title.clone()
        })
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn cell(&self, row: usize, column: usize) -> raica_ui::Cell {
        let (name, value) = &self.rows[row];
        if column == 0 {
            raica_ui::Cell::text(name.clone())
        } else {
            value.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::*;
    use crate::i18n::strings;

    #[test]
    fn a_grid_that_is_saving_or_loading_takes_no_edits() {
        let mut source = GridSource::new(strings(Language::English));
        source.access = EditAccess::new(None);
        assert_eq!(source.row_lock(false), None);
        assert_eq!(source.cell_lock(0, 0), None);
        source.frozen = true;
        assert_eq!(source.row_lock(false), Some(Lock::Busy));
        assert_eq!(source.row_lock(true), Some(Lock::Busy));
        assert_eq!(source.cell_lock(0, 0), Some(Lock::Busy));
    }
}
