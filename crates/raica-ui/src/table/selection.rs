use std::ops::RangeInclusive;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellPosition {
    pub row: usize,
    pub column: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Selection {
    pub(super) anchor: CellPosition,
    pub(super) cursor: CellPosition,
    pub(super) whole_rows: bool,
}

impl Selection {
    pub(super) fn cell(position: CellPosition) -> Self {
        Self {
            anchor: position,
            cursor: position,
            whole_rows: false,
        }
    }

    pub(super) fn rows(&self) -> RangeInclusive<usize> {
        self.anchor.row.min(self.cursor.row)..=self.anchor.row.max(self.cursor.row)
    }

    pub(super) fn columns(&self, count: usize) -> RangeInclusive<usize> {
        if self.whole_rows {
            0..=count.saturating_sub(1)
        } else {
            self.anchor.column.min(self.cursor.column)..=self.anchor.column.max(self.cursor.column)
        }
    }

    pub(super) fn contains(&self, position: CellPosition, count: usize) -> bool {
        self.rows().contains(&position.row) && self.columns(count).contains(&position.column)
    }

    pub(super) fn shifted(mut self, at: usize, count: usize) -> Self {
        let straddles = (self.anchor.row < at) != (self.cursor.row < at);
        for position in [&mut self.anchor, &mut self.cursor] {
            if position.row >= at {
                position.row += count;
            }
        }
        if straddles {
            return Self::cell(self.cursor);
        }
        self
    }

    pub(super) fn clamped(mut self, rows: usize, columns: usize) -> Self {
        let last = CellPosition {
            row: rows.saturating_sub(1),
            column: columns.saturating_sub(1),
        };
        for position in [&mut self.anchor, &mut self.cursor] {
            position.row = position.row.min(last.row);
            position.column = position.column.min(last.column);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::{CellPosition, Selection};

    fn at(row: usize) -> CellPosition {
        CellPosition { row, column: 1 }
    }

    #[test]
    fn rows_inserted_above_the_cursor_carry_it_along() {
        assert_eq!(
            Selection::cell(at(200)).shifted(200, 200),
            Selection::cell(at(400))
        );
        assert_eq!(
            Selection::cell(at(199)).shifted(200, 200),
            Selection::cell(at(199))
        );
    }

    #[test]
    fn a_range_never_grows_to_cover_the_inserted_rows() {
        let mut range = Selection::cell(at(199));
        range.cursor = at(200);
        assert_eq!(range.shifted(200, 200), Selection::cell(at(400)));
        range.anchor = at(198);
        range.cursor = at(199);
        assert_eq!(range.shifted(200, 200), range);
    }
}
