use std::collections::{BTreeMap, BTreeSet};

use raica_domain::{Cell, Column, ColumnValues, RowChange};

#[derive(Clone, Debug, Default)]
pub struct ChangeSet {
    updates: BTreeMap<usize, BTreeMap<usize, Cell>>,
    deletes: BTreeSet<usize>,
    inserts: Vec<Vec<Option<Cell>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMark {
    Clean,
    Inserted,
    Deleted,
}

impl ChangeSet {
    pub fn count(&self) -> usize {
        let updated = self
            .updates
            .keys()
            .filter(|row| !self.deletes.contains(row))
            .count();
        updated + self.deletes.len() + self.inserts.len()
    }

    pub fn inserted_len(&self) -> usize {
        self.inserts.len()
    }

    pub fn mark(&self, original_rows: usize, row: usize) -> RowMark {
        if row >= original_rows {
            RowMark::Inserted
        } else if self.deletes.contains(&row) {
            RowMark::Deleted
        } else {
            RowMark::Clean
        }
    }

    pub fn touches(&self, original_rows: usize, row: usize) -> bool {
        row >= original_rows || self.updates.contains_key(&row) || self.deletes.contains(&row)
    }

    pub fn is_edited(&self, row: usize, column: usize) -> bool {
        self.updates
            .get(&row)
            .is_some_and(|cells| cells.contains_key(&column))
    }

    pub fn cell<'a>(
        &'a self,
        rows: &'a [Vec<Cell>],
        row: usize,
        column: usize,
    ) -> Option<&'a Cell> {
        if row >= rows.len() {
            return self.inserts.get(row - rows.len())?.get(column)?.as_ref();
        }
        self.updates
            .get(&row)
            .and_then(|cells| cells.get(&column))
            .or_else(|| rows[row].get(column))
    }

    pub fn set(&mut self, rows: &[Vec<Cell>], row: usize, column: usize, value: Cell) {
        if row >= rows.len() {
            if let Some(slot) = self
                .inserts
                .get_mut(row - rows.len())
                .and_then(|cells| cells.get_mut(column))
            {
                *slot = Some(value);
            }
            return;
        }
        if rows[row].get(column) == Some(&value) {
            if let Some(cells) = self.updates.get_mut(&row) {
                cells.remove(&column);
                if cells.is_empty() {
                    self.updates.remove(&row);
                }
            }
        } else {
            self.updates.entry(row).or_default().insert(column, value);
        }
    }

    pub fn insert_row(&mut self, width: usize) {
        self.inserts.push(vec![None; width]);
    }

    pub fn delete(&mut self, original_rows: usize, row: usize) {
        if row < original_rows {
            self.deletes.insert(row);
        } else if row - original_rows < self.inserts.len() {
            self.inserts.remove(row - original_rows);
        }
    }

    pub fn revert_row(&mut self, original_rows: usize, row: usize) {
        if row >= original_rows {
            self.delete(original_rows, row);
        } else {
            self.updates.remove(&row);
            self.deletes.remove(&row);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn row_changes(
        &self,
        columns: &[Column],
        rows: &[Vec<Cell>],
        key_columns: &[String],
    ) -> Vec<RowChange> {
        let key_of = |row: usize| -> ColumnValues {
            key_columns
                .iter()
                .map(|name| {
                    let index = columns.iter().position(|column| &column.name == name)?;
                    Some((name.clone(), rows[row].get(index)?.clone()))
                })
                .collect::<Option<_>>()
                .unwrap_or_default()
        };
        let named = |index: usize, value: &Cell| (columns[index].name.clone(), value.clone());

        let deletes = self
            .deletes
            .iter()
            .map(|&row| RowChange::Delete { key: key_of(row) });
        let updates = self
            .updates
            .iter()
            .filter(|(row, _)| !self.deletes.contains(row))
            .map(|(&row, cells)| RowChange::Update {
                key: key_of(row),
                values: cells
                    .iter()
                    .map(|(&index, value)| named(index, value))
                    .collect(),
            });
        let inserts = self.inserts.iter().map(|cells| RowChange::Insert {
            values: cells
                .iter()
                .enumerate()
                .filter_map(|(index, value)| value.as_ref().map(|value| named(index, value)))
                .collect(),
        });
        deletes.chain(updates).chain(inserts).collect()
    }
}

#[cfg(test)]
mod tests {
    use raica_domain::ColumnKind;

    use super::*;

    fn columns() -> Vec<Column> {
        ["id", "name"]
            .into_iter()
            .map(|name| Column {
                name: name.into(),
                type_name: "text".into(),
                kind: ColumnKind::Text,
            })
            .collect()
    }

    fn rows() -> Vec<Vec<Cell>> {
        vec![
            vec![Cell::text("1"), Cell::text("an")],
            vec![Cell::text("2"), Cell::Null],
        ]
    }

    #[test]
    fn editing_back_to_the_original_value_leaves_nothing_to_save() {
        let rows = rows();
        let mut changes = ChangeSet::default();
        changes.set(&rows, 0, 1, Cell::text("binh"));
        assert_eq!(changes.count(), 1);
        changes.set(&rows, 0, 1, Cell::text("an"));
        assert_eq!(changes.count(), 0);
    }

    #[test]
    fn update_uses_the_original_key_and_deleted_rows_are_not_updated() {
        let rows = rows();
        let mut changes = ChangeSet::default();
        changes.set(&rows, 0, 0, Cell::text("9"));
        changes.set(&rows, 1, 1, Cell::text("chi"));
        changes.delete(rows.len(), 1);
        let built = changes.row_changes(&columns(), &rows, &["id".to_string()]);
        assert_eq!(
            built,
            vec![
                RowChange::Delete {
                    key: vec![("id".into(), Cell::text("2"))]
                },
                RowChange::Update {
                    key: vec![("id".into(), Cell::text("1"))],
                    values: vec![("id".into(), Cell::text("9"))]
                },
            ]
        );
    }

    #[test]
    fn a_key_the_grid_does_not_hold_in_full_names_no_row() {
        let rows = rows();
        let mut changes = ChangeSet::default();
        changes.delete(rows.len(), 0);
        let key = ["id".to_string(), "hidden".to_string()];
        assert_eq!(
            changes.row_changes(&columns(), &rows, &key),
            vec![RowChange::Delete { key: Vec::new() }]
        );
    }

    #[test]
    fn inserted_row_sends_only_the_columns_that_were_typed() {
        let rows = rows();
        let mut changes = ChangeSet::default();
        changes.insert_row(2);
        changes.set(&rows, 2, 1, Cell::text("dung"));
        assert_eq!(
            changes.row_changes(&columns(), &rows, &["id".to_string()]),
            vec![RowChange::Insert {
                values: vec![("name".into(), Cell::text("dung"))]
            }]
        );
        changes.delete(rows.len(), 2);
        assert_eq!(changes.count(), 0);
    }
}
