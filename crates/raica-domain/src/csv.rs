use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::{Cell, CsvFault, Error, Refusal, Result, TableRef};

const RECORD_LIMIT: usize = 16 * 1024 * 1024;
const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvFormat {
    pub delimiter: u8,
    pub header: bool,
    pub null: String,
}

impl Default for CsvFormat {
    fn default() -> Self {
        Self {
            delimiter: b',',
            header: true,
            null: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvField {
    pub text: String,
    pub quoted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvRecord {
    pub line: u64,
    pub fields: Vec<CsvField>,
}

impl CsvRecord {
    fn is_blank(&self) -> bool {
        matches!(self.fields.as_slice(), [only] if only.text.is_empty() && !only.quoted)
    }
}

impl CsvFormat {
    pub fn cell(&self, field: &CsvField) -> Cell {
        if !field.quoted && field.text == self.null {
            Cell::Null
        } else {
            Cell::text(field.text.as_str())
        }
    }
}

pub struct CsvReader<R> {
    input: R,
    delimiter: u8,
    line: u64,
    width: Option<usize>,
}

fn fault(line: u64, fault: CsvFault) -> Error {
    Error::Refused(Refusal::CsvLine { line, fault })
}

impl<R: BufRead> CsvReader<R> {
    pub fn new(mut input: R, delimiter: u8) -> Result<Self> {
        let start = input.fill_buf().map_err(unreadable)?;
        if start.starts_with(BYTE_ORDER_MARK) {
            input.consume(BYTE_ORDER_MARK.len());
        }
        Ok(Self {
            input,
            delimiter,
            line: 1,
            width: None,
        })
    }

    fn peek(&mut self) -> Result<Option<u8>> {
        Ok(self.input.fill_buf().map_err(unreadable)?.first().copied())
    }

    fn take(&mut self) -> Result<Option<u8>> {
        let next = self.peek()?;
        if next.is_some() {
            self.input.consume(1);
        }
        Ok(next)
    }

    fn field(&mut self, line: u64, size: &mut usize) -> Result<CsvField> {
        let mut bytes = Vec::new();
        let quoted = self.peek()? == Some(b'"');
        if quoted {
            self.take()?;
            let mut returned = false;
            loop {
                let Some(next) = self.take()? else {
                    return Err(fault(line, CsvFault::UnterminatedQuote));
                };
                if next == b'"' && self.peek()? != Some(b'"') {
                    break;
                }
                if next == b'"' {
                    self.take()?;
                }
                if next == b'\r' || next == b'\n' && !returned {
                    self.line += 1;
                }
                returned = next == b'\r';
                bytes.push(next);
                if *size + bytes.len() > RECORD_LIMIT {
                    return Err(fault(line, CsvFault::TooLong));
                }
            }
            let ends = self.peek()?;
            if ends.is_some_and(|next| next != self.delimiter && next != b'\r' && next != b'\n') {
                return Err(fault(self.line, CsvFault::TextAfterQuote));
            }
        } else {
            while let Some(next) = self.peek()? {
                if next == self.delimiter || next == b'\r' || next == b'\n' {
                    break;
                }
                self.take()?;
                bytes.push(next);
                if *size + bytes.len() > RECORD_LIMIT {
                    return Err(fault(line, CsvFault::TooLong));
                }
            }
        }
        *size += bytes.len() + 1;
        let text = String::from_utf8(bytes).map_err(|_| fault(line, CsvFault::NotUtf8))?;
        Ok(CsvField { text, quoted })
    }

    fn record(&mut self) -> Result<Option<CsvRecord>> {
        if self.peek()?.is_none() {
            return Ok(None);
        }
        let line = self.line;
        let mut fields = Vec::new();
        let mut size = 0;
        loop {
            fields.push(self.field(line, &mut size)?);
            if size > RECORD_LIMIT {
                return Err(fault(line, CsvFault::TooLong));
            }
            match self.take()? {
                Some(next) if next == self.delimiter => continue,
                Some(b'\r') => {
                    if self.peek()? == Some(b'\n') {
                        self.take()?;
                    }
                    self.line += 1;
                }
                Some(_) => self.line += 1,
                None => {}
            }
            return Ok(Some(CsvRecord { line, fields }));
        }
    }
}

impl<R: BufRead> Iterator for CsvReader<R> {
    type Item = Result<CsvRecord>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            match self.record() {
                Ok(Some(record)) => {
                    let width = *self.width.get_or_insert(record.fields.len());
                    if width > 1 && record.is_blank() {
                        continue;
                    }
                    return Some(Ok(record));
                }
                Ok(None) => return None,
                Err(error) => return Some(Err(error)),
            }
        }
    }
}

fn unreadable(error: std::io::Error) -> Error {
    Error::Storage(error.to_string())
}

pub type CsvFile = CsvReader<BufReader<File>>;

pub fn open_csv(path: &std::path::Path, delimiter: u8) -> Result<CsvFile> {
    let metadata = std::fs::metadata(path).map_err(unreadable)?;
    if !metadata.is_file() {
        return Err(Error::Refused(Refusal::NotAFile));
    }
    let file = File::open(path).map_err(unreadable)?;
    CsvReader::new(BufReader::new(file), delimiter)
}

#[derive(Clone, Debug, Default)]
pub struct RowsDone(Arc<AtomicU64>);

impl RowsDone {
    pub fn add(&self, rows: u64) {
        self.0.fetch_add(rows, Ordering::Relaxed);
    }

    pub fn rows(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl PartialEq for RowsDone {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for RowsDone {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportColumn {
    pub source: usize,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CsvImport {
    pub path: PathBuf,
    pub format: CsvFormat,
    pub table: TableRef,
    pub columns: Vec<ImportColumn>,
    pub first: Vec<String>,
    pub done: RowsDone,
}

pub struct ImportRow {
    pub line: u64,
    pub cells: Vec<Cell>,
}

impl CsvImport {
    pub fn rows(&self) -> Result<impl Iterator<Item = Result<ImportRow>> + use<'_>> {
        let mut records = open_csv(&self.path, self.format.delimiter)?;
        let mut first = records.next().transpose()?;
        let width = self.first.len();
        let same = first.as_ref().is_some_and(|record| {
            record.fields.len() == width
                && (!self.format.header
                    || record
                        .fields
                        .iter()
                        .map(|field| &field.text)
                        .eq(&self.first))
        });
        if !same {
            return Err(Error::Refused(Refusal::CsvChanged));
        }
        if self.format.header {
            first = None;
        }
        Ok(first.map(Ok).into_iter().chain(records).map(move |record| {
            let CsvRecord { line, fields } = record?;
            if fields.len() != width {
                let found = fields.len();
                return Err(fault(
                    line,
                    CsvFault::FieldCount {
                        expected: width,
                        found,
                    },
                ));
            }
            let cells = self
                .columns
                .iter()
                .filter_map(|column| fields.get(column.source))
                .map(|field| self.format.cell(field))
                .collect();
            Ok(ImportRow { line, cells })
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, ColumnKind, ResultSet, to_csv};

    fn read(text: &str, delimiter: u8) -> Vec<(u64, Vec<(String, bool)>)> {
        CsvReader::new(text.as_bytes(), delimiter)
            .unwrap()
            .map(|record| {
                let record = record.unwrap();
                let fields = record
                    .fields
                    .into_iter()
                    .map(|field| (field.text, field.quoted))
                    .collect();
                (record.line, fields)
            })
            .collect()
    }

    fn failure(bytes: &[u8]) -> Error {
        CsvReader::new(bytes, b',')
            .unwrap()
            .find_map(|record| record.err())
            .unwrap()
    }

    fn plain(text: &str) -> (String, bool) {
        (text.into(), false)
    }

    fn quoted(text: &str) -> (String, bool) {
        (text.into(), true)
    }

    #[test]
    fn reads_quotes_newlines_and_every_line_ending() {
        let text = "\u{feff}id,name\r\n1,\"a,\"\"b\"\"\nc\r\nd\"\n2,\"\"\r3,\n\n4, x \n";
        assert_eq!(
            read(text, b','),
            [
                (1, vec![plain("id"), plain("name")]),
                (2, vec![plain("1"), quoted("a,\"b\"\nc\r\nd")]),
                (5, vec![plain("2"), quoted("")]),
                (6, vec![plain("3"), plain("")]),
                (8, vec![plain("4"), plain(" x ")]),
            ]
        );
    }

    #[test]
    fn reads_other_delimiters_and_keeps_empty_lines_of_a_single_column() {
        assert_eq!(
            read("a;b,c\t\"d\"", b';'),
            [(1, vec![plain("a"), plain("b,c\t\"d\"")])]
        );
        assert_eq!(
            read("v\n\n5", b','),
            [
                (1, vec![plain("v")]),
                (2, vec![plain("")]),
                (3, vec![plain("5")]),
            ]
        );
    }

    #[test]
    fn says_which_line_cannot_be_read() {
        let at = |line, problem| fault(line, problem);
        assert_eq!(
            failure(b"a,b\n1,\"open\n2,3\n"),
            at(2, CsvFault::UnterminatedQuote)
        );
        assert_eq!(failure(b"a\n\"x\ny\"z\n"), at(3, CsvFault::TextAfterQuote));
        assert_eq!(failure(b"a\n1\n\xff\n"), at(3, CsvFault::NotUtf8));
    }

    #[test]
    fn reads_back_what_the_export_writes() {
        let cells = vec![
            Cell::Null,
            Cell::text(""),
            Cell::text(" a, \"b\"\r\nc "),
            Cell::text("NULL"),
        ];
        let result = ResultSet {
            columns: ["a", "b", "c", "d"]
                .map(|name| Column {
                    name: name.into(),
                    type_name: "text".into(),
                    kind: ColumnKind::Text,
                })
                .into(),
            rows: vec![cells.clone()],
            truncated: false,
        };
        let written = to_csv(&result);
        let record = CsvReader::new(written.as_bytes(), b',')
            .unwrap()
            .nth(1)
            .unwrap()
            .unwrap();
        let format = CsvFormat::default();
        let read: Vec<Cell> = record.fields.iter().map(|f| format.cell(f)).collect();
        assert_eq!(read, cells);
    }

    #[test]
    fn only_an_unquoted_field_can_be_null() {
        let format = CsvFormat {
            null: "NULL".into(),
            ..Default::default()
        };
        let field = |text: &str, quoted| CsvField {
            text: text.into(),
            quoted,
        };
        assert_eq!(format.cell(&field("NULL", false)), Cell::Null);
        assert_eq!(format.cell(&field("NULL", true)), Cell::text("NULL"));
        assert_eq!(format.cell(&field("", false)), Cell::text(""));
        assert_eq!(CsvFormat::default().cell(&field("", false)), Cell::Null);
        assert_eq!(CsvFormat::default().cell(&field("", true)), Cell::text(""));
    }
}
