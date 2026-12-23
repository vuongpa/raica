use raica_ui::CellPosition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seek {
    From,
    Next,
    Previous,
}

pub fn matches<'a>(
    rows: usize,
    columns: usize,
    value: impl Fn(usize, usize) -> Option<&'a str>,
    query: &str,
) -> Vec<CellPosition> {
    let needle = query.to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    (0..rows)
        .flat_map(|row| (0..columns).map(move |column| CellPosition { row, column }))
        .filter(|at| {
            value(at.row, at.column).is_some_and(|text| text.to_lowercase().contains(&needle))
        })
        .collect()
}

pub fn seek(found: &[CellPosition], cursor: CellPosition, direction: Seek) -> Option<usize> {
    let last = found.len().checked_sub(1)?;
    let key = |at: &CellPosition| (at.row, at.column);
    Some(match direction {
        Seek::From => found
            .iter()
            .position(|at| key(at) >= key(&cursor))
            .unwrap_or(0),
        Seek::Next => found
            .iter()
            .position(|at| key(at) > key(&cursor))
            .unwrap_or(0),
        Seek::Previous => found
            .iter()
            .rposition(|at| key(at) < key(&cursor))
            .unwrap_or(last),
    })
}

#[cfg(test)]
mod tests {
    use raica_ui::CellPosition;

    use super::{Seek, matches, seek};

    fn at(row: usize, column: usize) -> CellPosition {
        CellPosition { row, column }
    }

    #[test]
    fn finds_cells_without_caring_about_case_in_reading_order() {
        let cells = [["Hà Nội", "x"], ["y", "HÀ NAM"]];
        let found = matches(2, 2, |row, column| Some(cells[row][column]), "hà n");
        assert_eq!(found, vec![at(0, 0), at(1, 1)]);
        assert!(matches(2, 2, |_, _| None, "a").is_empty());
        assert!(matches(2, 2, |_, _| Some("a"), "").is_empty());
    }

    #[test]
    fn seeks_around_the_cursor_and_wraps() {
        let found = [at(0, 1), at(2, 0)];
        assert_eq!(seek(&found, at(0, 1), Seek::From), Some(0));
        assert_eq!(seek(&found, at(0, 1), Seek::Next), Some(1));
        assert_eq!(seek(&found, at(2, 0), Seek::Next), Some(0));
        assert_eq!(seek(&found, at(0, 1), Seek::Previous), Some(1));
        assert_eq!(seek(&found, at(1, 1), Seek::Previous), Some(0));
        assert_eq!(seek(&[], at(0, 0), Seek::Next), None);
    }
}
