use std::cmp::Ordering;

use raica_domain::Error;

pub const LIMIT: u64 = 10_000;

pub type Values = Vec<Option<String>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowDifference {
    Missing(Values),
    Extra(Values),
    Changed { source: Values, target: Values },
}

#[derive(Debug, Default)]
pub struct Comparison {
    pub source_rows: u64,
    pub target_rows: u64,
    pub missing: u64,
    pub extra: u64,
    pub changed: u64,
    pub rows: Vec<RowDifference>,
}

impl Comparison {
    pub fn total(&self) -> u64 {
        self.missing + self.extra + self.changed
    }

    pub fn too_many(&self) -> bool {
        self.total() > LIMIT
    }

    fn keep(&mut self, difference: RowDifference) {
        if (self.rows.len() as u64) < LIMIT {
            self.rows.push(difference);
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    Server(Error),
    NullKey,
    Unsorted,
    Incomplete,
}

struct Side<I> {
    rows: I,
    key: Vec<usize>,
    last: Option<Vec<String>>,
    count: u64,
}

impl<I: Iterator<Item = Result<Values, Problem>>> Side<I> {
    fn next(&mut self) -> Result<Option<(Vec<String>, Values)>, Problem> {
        let Some(row) = self.rows.next() else {
            return Ok(None);
        };
        let row = row?;
        let key = self
            .key
            .iter()
            .map(|index| row.get(*index).cloned().flatten())
            .collect::<Option<Vec<String>>>()
            .ok_or(Problem::NullKey)?;
        if self.last.as_ref().is_some_and(|last| *last >= key) {
            return Err(Problem::Unsorted);
        }
        self.last = Some(key.clone());
        self.count += 1;
        Ok(Some((key, row)))
    }
}

pub fn merge(
    source: impl Iterator<Item = Result<Values, Problem>>,
    target: impl Iterator<Item = Result<Values, Problem>>,
    key: &[usize],
) -> Result<Comparison, Problem> {
    let mut source = Side {
        rows: source,
        key: key.to_vec(),
        last: None,
        count: 0,
    };
    let mut target = Side {
        rows: target,
        key: key.to_vec(),
        last: None,
        count: 0,
    };
    let mut comparison = Comparison::default();
    let mut left = source.next()?;
    let mut right = target.next()?;
    loop {
        let order = match (&left, &right) {
            (None, None) => break,
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some((left, _)), Some((right, _))) => left.cmp(right),
        };
        match order {
            Ordering::Less => {
                if let Some((_, row)) = left.take() {
                    comparison.missing += 1;
                    comparison.keep(RowDifference::Missing(row));
                }
                left = source.next()?;
            }
            Ordering::Greater => {
                if let Some((_, row)) = right.take() {
                    comparison.extra += 1;
                    comparison.keep(RowDifference::Extra(row));
                }
                right = target.next()?;
            }
            Ordering::Equal => {
                if let (Some((_, wanted)), Some((_, found))) = (left.take(), right.take())
                    && wanted != found
                {
                    comparison.changed += 1;
                    comparison.keep(RowDifference::Changed {
                        source: wanted,
                        target: found,
                    });
                }
                left = source.next()?;
                right = target.next()?;
            }
        }
    }
    comparison.source_rows = source.count;
    comparison.target_rows = target.count;
    Ok(comparison)
}
