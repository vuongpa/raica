use std::collections::HashMap;

use gpui::{App, SharedString, Task};
use raica_ui::{
    Cell, Column, Completion, CompletionSource, Completions, IconName, RowMark, SortDirection,
    TableSource, Token, TokenClass, TreeNode, theme::Tone,
};

const NAMES: [&str; 8] = [
    "Trần Thị Bình",
    "Lê Minh Chi",
    "Phạm Ngọc Dũng",
    "Hoàng Văn Hà",
    "Vũ Thị Khoa",
    "Nguyễn Minh Linh",
    "Trần Ngọc An",
    "Lê Văn Bình",
];

const COLUMNS: [(&str, &str); 8] = [
    ("id", "int8"),
    ("email", "text"),
    ("full_name", "text"),
    ("phone", "text"),
    ("status", "text"),
    ("balance", "numeric"),
    ("note", "text"),
    ("created_at", "timestamptz"),
];

pub const ROWS: usize = 100_000;

#[derive(Default)]
pub struct Users {
    pub edits: HashMap<(usize, usize), SharedString>,
    pub descending: bool,
}

fn original(number: usize, column: usize) -> Option<String> {
    match column {
        0 => Some((10240 + number).to_string()),
        1 => Some(format!("user{number}@example.com")),
        2 => Some(NAMES[number % 8].to_string()),
        3 => (!number.is_multiple_of(9)).then(|| format!("0900{:06}", number * 7919 % 1_000_000)),
        4 => Some(
            if number.is_multiple_of(11) {
                "blocked"
            } else {
                "active"
            }
            .to_string(),
        ),
        5 => Some(format!("{}.00", (number * 37410) % 900_000)),
        6 => number.is_multiple_of(5).then(|| "khách quen".to_string()),
        _ => Some(format!(
            "2026-12-{:02} 09:{:02}:11+07",
            1 + number % 22,
            number % 60
        )),
    }
}

impl TableSource for Users {
    fn column_count(&self) -> usize {
        COLUMNS.len()
    }

    fn column(&self, column: usize) -> Column {
        let (title, detail) = COLUMNS[column];
        let built = Column::new(title)
            .detail(detail)
            .numeric(column == 0 || column == 5);
        if column == 0 {
            built.icon(IconName::Key).sort(Some(if self.descending {
                SortDirection::Descending
            } else {
                SortDirection::Ascending
            }))
        } else {
            built
        }
    }

    fn row_count(&self) -> usize {
        ROWS
    }

    fn cell(&self, row: usize, column: usize) -> Cell {
        let number = if self.descending { ROWS - row } else { row + 1 };
        if let Some(value) = self.edits.get(&(number, column)) {
            return Cell::text(value.clone()).edited(true);
        }
        original(number, column).map_or_else(Cell::null, Cell::text)
    }

    fn row_mark(&self, row: usize) -> RowMark {
        match row {
            11 => RowMark::Deleted,
            13 => RowMark::Inserted,
            _ => RowMark::Unchanged,
        }
    }
}

pub struct Totals;

impl TableSource for Totals {
    fn column_count(&self) -> usize {
        4
    }

    fn column(&self, column: usize) -> Column {
        let (title, detail) = [
            ("id", "int8"),
            ("full_name", "text"),
            ("orders", "int8"),
            ("total", "numeric"),
        ][column];
        Column::new(title).detail(detail).numeric(column != 1)
    }

    fn row_count(&self) -> usize {
        13
    }

    fn cell(&self, row: usize, column: usize) -> Cell {
        let number = row + 1;
        Cell::text(match column {
            0 => (10240 + number).to_string(),
            1 => NAMES[number % 8].to_string(),
            2 => (31 - number).to_string(),
            _ => format!("{}.00", (31 - number) * 418_000),
        })
    }
}

pub const SCRIPT: &str = "select u.id, u.full_name, count(o.id) as orders, sum(o.total) as total
from users u
join orders o on o.buyer_id = u.id
where o.status = 'paid' and o.created_at >= '2026-12-01'
group by u.id, u.full_name
order by total desc
limit 200;

-- đơn đang chờ
select * from orders where status = 'pending';
";

const KEYWORDS: [&str; 18] = [
    "select", "from", "join", "on", "where", "and", "or", "group", "by", "order", "limit", "as",
    "desc", "asc", "is", "not", "null", "update",
];

pub fn highlight(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let byte = bytes[start];
        let rest = &text[start..];
        let (length, class) = if rest.starts_with("--") {
            (
                rest.find('\n').unwrap_or(rest.len()),
                Some(TokenClass::Comment),
            )
        } else if byte == b'\'' {
            let close = rest[1..].find('\'').map_or(rest.len(), |end| end + 2);
            (close, Some(TokenClass::String))
        } else if byte.is_ascii_digit() {
            let length = rest
                .find(|character: char| !character.is_ascii_digit() && character != '.')
                .unwrap_or(rest.len());
            (length, Some(TokenClass::Number))
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            let length = rest
                .find(|character: char| !character.is_alphanumeric() && character != '_')
                .unwrap_or(rest.len());
            let word = rest[..length].to_ascii_lowercase();
            let class = if KEYWORDS.contains(&word.as_str()) {
                Some(TokenClass::Keyword)
            } else {
                None
            };
            (length, class)
        } else {
            (rest.chars().next().map_or(1, char::len_utf8), None)
        };
        if let Some(class) = class {
            tokens.push(Token {
                range: start..start + length,
                class,
            });
        }
        start += length;
    }
    tokens
}

pub struct Schema;

impl CompletionSource for Schema {
    fn completions(
        &self,
        text: &str,
        cursor: usize,
        manual: bool,
        _: &mut App,
    ) -> Task<Completions> {
        let before = &text[..cursor];
        let from = before
            .rfind(|character: char| !character.is_alphanumeric() && character != '_')
            .map_or(0, |index| {
                index + before[index..].chars().next().map_or(1, char::len_utf8)
            });
        let prefix = before[from..].to_ascii_lowercase();
        if prefix.is_empty() && !manual {
            return Task::ready(Completions::default());
        }
        let names = [
            ("users", "table", IconName::Table),
            ("user_sessions", "table", IconName::Table),
            ("orders", "table", IconName::Table),
            ("products", "table", IconName::Table),
            ("updated_at", "column", IconName::Columns),
            ("full_name", "column", IconName::Columns),
            ("select", "keyword", IconName::Braces),
            ("where", "keyword", IconName::Braces),
        ];
        let items = names
            .iter()
            .filter(|(name, _, _)| name.starts_with(&prefix) && *name != prefix)
            .map(|(name, detail, icon)| {
                Completion::new(SharedString::from(*name))
                    .detail(*detail)
                    .icon(*icon)
            })
            .collect();
        Task::ready(Completions {
            replace: from..cursor,
            items,
        })
    }
}

fn folder(id: &'static str, label: &'static str, expanded: bool) -> TreeNode {
    TreeNode::new(id, label)
        .icon(IconName::Folder)
        .expandable(expanded)
}

pub fn navigator(filter: &str) -> Vec<TreeNode> {
    let tables = [
        ("auctions", "212M"),
        ("orders", "96M"),
        ("products", "640M"),
        ("users", "38M"),
    ]
    .into_iter()
    .filter(|(name, _)| name.contains(filter))
    .map(|(name, rows)| {
        TreeNode::new(name, name)
            .icon(IconName::Table)
            .detail(rows)
            .expandable(false)
            .opens()
            .children(COLUMNS.iter().map(|(column, kind)| {
                TreeNode::new(format!("{name}.{column}"), *column)
                    .icon(IconName::Columns)
                    .detail(*kind)
            }))
    });
    let public = folder("public", "public", true).children([
        folder("tables", "Tables", true).children(tables),
        folder("views", "Views", false),
        folder("materialized", "Materialized Views", false),
        folder("indexes", "Indexes", false),
        folder("functions", "Functions", false),
        folder("sequences", "Sequences", false),
    ]);
    let database = TreeNode::new("shop", "shop")
        .icon(IconName::Database)
        .detail("4.1G")
        .expandable(true)
        .children([folder("schemas", "Schemas", true)
            .children([public, folder("user-schema", "user", false)])]);
    let server = |id: &'static str, tone: Option<Tone>| {
        TreeNode::new(id, id)
            .icon(IconName::Database)
            .icon_tone(tone)
            .expandable(false)
    };
    vec![
        TreeNode::new("shop-dev", "shop-dev")
            .icon(IconName::Database)
            .detail("dev-db:5432")
            .status(Some(Tone::Success))
            .expandable(true)
            .children([folder("databases", "Databases", true).children([database])]),
        server("shop-staging", Some(Tone::Warning)).tag("STG", Tone::Warning),
        server("shop-prod", Some(Tone::Danger))
            .tag("PROD", Tone::Danger)
            .children([TreeNode::new("prod-error", "password authentication failed").note()]),
        server("local.sqlite", None),
    ]
}
