use gpui::SharedString;

use crate::icon::IconName;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Debug, Default)]
pub struct Column {
    pub(super) title: SharedString,
    pub(super) detail: Option<SharedString>,
    pub(super) icon: Option<IconName>,
    pub(super) numeric: bool,
    pub(super) sort: Option<SortDirection>,
    pub(super) sort_rank: Option<usize>,
}

impl Column {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            ..Self::default()
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn numeric(mut self, numeric: bool) -> Self {
        self.numeric = numeric;
        self
    }

    pub fn sort(mut self, sort: Option<SortDirection>) -> Self {
        self.sort = sort;
        self
    }

    pub fn sort_rank(mut self, rank: Option<usize>) -> Self {
        self.sort_rank = rank;
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Cell {
    pub(super) text: Option<SharedString>,
    pub(super) tag: Option<SharedString>,
    pub(super) edited: bool,
    pub(super) link: bool,
}

impl Cell {
    pub fn null() -> Self {
        Self::default()
    }

    pub fn text(text: impl Into<SharedString>) -> Self {
        Self {
            text: Some(text.into()),
            tag: None,
            edited: false,
            link: false,
        }
    }

    pub fn tag(mut self, tag: impl Into<SharedString>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn edited(mut self, edited: bool) -> Self {
        self.edited = edited;
        self
    }

    pub fn link(mut self, link: bool) -> Self {
        self.link = link;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowMark {
    #[default]
    Unchanged,
    Inserted,
    Deleted,
}

pub trait TableSource: 'static {
    fn column_count(&self) -> usize;

    fn column(&self, column: usize) -> Column;

    fn row_count(&self) -> usize;

    fn cell(&self, row: usize, column: usize) -> Cell;

    fn row_mark(&self, _row: usize) -> RowMark {
        RowMark::Unchanged
    }

    fn row_label(&self, row: usize) -> SharedString {
        (row + 1).to_string().into()
    }

    fn null_text(&self) -> Option<SharedString> {
        None
    }

    fn empty_message(&self) -> Option<SharedString> {
        None
    }
}
