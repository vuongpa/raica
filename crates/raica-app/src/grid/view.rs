use std::collections::HashSet;

use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, Focusable as _,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Point, Render,
    SharedString, Styled as _, Subscription, WeakEntity, Window, div,
};
use raica_domain::{
    Cell, Column, ColumnKind, Engine, QueryLanguage, ResultSet, RowChange, Sort, TableRef, Totals,
    pretty_json,
    sql::{FilterOperator, TemplateKind},
    to_csv, to_json, to_markdown, to_sql_insert, totals,
};
use raica_ui::{
    Button, CellPosition, Checkbox, DataTable, DataTableEvent, Escape, FindBar, IconName,
    InputEvent, InputState, Menu, MenuItem, Pane, SidePanel, Split, TableSource as _, TextArea,
    TextareaState, TreeEvent, TreeView,
    theme::{Surface, Theme, size},
};

use crate::{
    export::{self, Format},
    grid::{
        EditAccess, Lock, document,
        find::{self, Seek},
        source::{GridSource, RecordSource},
    },
    i18n::{Message, Strings, tr},
    keymap,
};

const INLINE_LIMIT: usize = 120;

fn needs_panel(value: &str) -> bool {
    value.contains(['\n', '\r', '\t']) || value.chars().nth(INLINE_LIMIT).is_some()
}

fn next_sort(active: &[Sort], column: &str) -> Option<Sort> {
    let current = active.iter().find(|sort| sort.column == column);
    if current.is_some_and(|sort| sort.descending) {
        return None;
    }
    Some(Sort {
        column: column.to_string(),
        descending: current.is_some(),
    })
}

#[derive(Clone, Default)]
pub enum Narrowing {
    #[default]
    Off,
    Table,
    Result,
    Repeated(String),
}

impl Narrowing {
    fn available(&self) -> bool {
        matches!(self, Narrowing::Table | Narrowing::Result)
    }
}

fn added_sort(active: &[Sort], column: &str) -> Vec<Sort> {
    let mut sort = active.to_vec();
    match sort.iter().position(|sort| sort.column == column) {
        None => sort.push(Sort {
            column: column.to_string(),
            descending: false,
        }),
        Some(at) if !sort[at].descending => sort[at].descending = true,
        Some(at) => {
            sort.remove(at);
        }
    }
    sort
}

pub enum GridEvent {
    SortRequested(Vec<Sort>),
    FilterRequested {
        column: Column,
        cell: Cell,
        operator: FilterOperator,
    },
    Follow {
        row: usize,
        column: String,
        new_tab: bool,
    },
    Referencing {
        row: usize,
        index: usize,
    },
    Changed,
    Selected,
    ReachedEnd,
    Notice(Message),
    Export(Format),
    Generate(Option<TemplateKind>),
    Refresh,
}

#[derive(Clone, Copy)]
pub enum CopyFormat {
    Csv,
    Json,
    Markdown,
    SqlInsert,
}

#[derive(Clone, Copy)]
enum Command {
    Edit,
    OpenValue,
    SetNull,
    RevertCell,
    RevertRow,
    AddRow,
    DuplicateRow,
    DeleteRow,
    CopyRow,
    CopyAs(CopyFormat),
    Paste,
    TogglePanel,
    Filter(FilterOperator),
    Follow(bool),
    Referencing(usize),
}

#[derive(Clone, PartialEq, Eq)]
struct Loaded {
    cell: Option<CellPosition>,
    text: String,
    lock: Option<Lock>,
}

pub struct Shown {
    pub result: ResultSet,
    pub sort: Vec<Sort>,
    pub implicit_sort: bool,
    pub access: EditAccess,
    pub keys: HashSet<String>,
    pub links: HashSet<String>,
}

impl Shown {
    pub fn locked(result: ResultSet, lock: Lock) -> Self {
        Self {
            result,
            sort: Vec::new(),
            implicit_sort: false,
            access: EditAccess::locked(lock),
            keys: HashSet::new(),
            links: HashSet::new(),
        }
    }
}

#[derive(Clone)]
pub struct Place {
    cursor: Option<CellPosition>,
    identity: Option<Vec<Cell>>,
    scrolled: Point<Pixels>,
}

pub struct DataGrid {
    table: Entity<DataTable<GridSource>>,
    record: Entity<DataTable<RecordSource>>,
    record_mode: bool,
    panel_open: bool,
    value: Entity<TextareaState>,
    query: Entity<InputState>,
    found: Option<Vec<CellPosition>>,
    totals: Option<Totals>,
    pretty: Entity<TextareaState>,
    pretty_of: Option<(SharedString, bool)>,
    formatted: bool,
    loaded: Option<Loaded>,
    doc: Entity<TreeView>,
    doc_mode: bool,
    doc_of: Option<(Option<CellPosition>, String)>,
    doc_full: HashSet<String>,
    doc_truncated: HashSet<String>,
    doc_inspectable: bool,
    pub insert_target: Option<(Engine, TableRef)>,
    pub language: QueryLanguage,
    pub narrowing: Narrowing,
    pub referencing: Vec<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GridEvent> for DataGrid {}

impl DataGrid {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let owner = cx.entity().downgrade();
        let strings = tr(cx);
        let table = cx.new(|cx| DataTable::new(GridSource::new(strings), cx));
        table.update(cx, |table, _| {
            let cells = owner.clone();
            table.set_cell_menu(move |at, menu, _, cx| cell_menu(&cells, at, menu, cx));
            let headers = owner.clone();
            table.set_header_menu(move |column, menu, _, cx| {
                header_menu(&headers, column, menu, cx)
            });
        });
        let record = cx.new(|cx| {
            DataTable::new(
                RecordSource {
                    rows: Vec::new(),
                    column_title: strings.column().into(),
                    value_title: strings.value().into(),
                },
                cx,
            )
            .fill_last_column()
        });
        let value = cx.new(|cx| TextareaState::new(window, cx));
        let pretty = cx.new(|cx| TextareaState::new(window, cx));
        let doc = cx.new(TreeView::new);
        doc.update(cx, |tree, _| tree.set_surface(Surface::Frame));
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx).find_in_rows()));
        let subscriptions = vec![
            cx.subscribe_in(&table, window, |grid, _, event, window, cx| {
                grid.on_table(event, window, cx)
            }),
            cx.subscribe_in(&record, window, |grid, _, event, window, cx| {
                grid.on_record(event, window, cx)
            }),
            cx.subscribe(&doc, |grid, _, event, cx| {
                if let TreeEvent::Activated(id) = event {
                    grid.activate_doc(id, cx);
                }
            }),
            cx.subscribe(&value, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&query, |grid, _, event, cx| match event {
                InputEvent::Change => grid.seek(Seek::From, cx),
                InputEvent::PressEnter { shift, .. } => {
                    let direction = if *shift { Seek::Previous } else { Seek::Next };
                    grid.seek(direction, cx)
                }
                InputEvent::Focus | InputEvent::Blur => {}
            }),
        ];
        Self {
            table,
            record,
            record_mode: false,
            panel_open: false,
            value,
            query,
            found: None,
            totals: None,
            pretty,
            pretty_of: None,
            formatted: true,
            loaded: None,
            doc,
            doc_mode: false,
            doc_of: None,
            doc_full: HashSet::new(),
            doc_truncated: HashSet::new(),
            doc_inspectable: false,
            insert_target: None,
            language: QueryLanguage::Sql,
            narrowing: Narrowing::Off,
            referencing: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    fn source<'a>(&self, cx: &'a App) -> &'a GridSource {
        self.table.read(cx).source()
    }

    fn update_source(&mut self, change: impl FnOnce(&mut GridSource), cx: &mut Context<Self>) {
        self.table
            .update(cx, |table, cx| table.update_source(change, cx));
        self.sync_record(cx);
        self.recount(cx);
        cx.notify();
    }

    pub fn totals(&self) -> Option<&Totals> {
        self.totals.as_ref().filter(|_| !self.record_mode)
    }

    fn recount(&mut self, cx: &App) {
        let table = self.table.read(cx);
        let source = table.source();
        let (Some(rows), Some(columns)) = (table.selected_rows(), table.selected_columns()) else {
            self.totals = None;
            return;
        };
        if rows.clone().count() * columns.clone().count() < 2 {
            self.totals = None;
            return;
        }
        let values = rows.flat_map(|row| {
            columns
                .clone()
                .filter_map(move |column| match source.value(row, column)? {
                    Cell::Text(value) => {
                        let numeric = source.result.columns[column].kind == ColumnKind::Number;
                        Some((value.as_ref(), numeric))
                    }
                    Cell::Binary(_) => Some(("", false)),
                    Cell::Null => None,
                })
        });
        self.totals = Some(totals(values));
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(GridEvent::Changed);
        cx.notify();
    }

    pub fn show(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let strings = tr(cx);
        let frozen = self.source(cx).frozen;
        self.loaded = None;
        if self.found.is_some() {
            self.found = Some(Vec::new());
        }
        self.table.update(cx, |table, cx| {
            let mut source = GridSource::new(strings);
            source.result = shown.result;
            source.sort = shown.sort;
            source.implicit_sort = shown.implicit_sort;
            source.access = shown.access;
            source.frozen = frozen;
            source.keys = shown.keys;
            source.links = shown.links;
            table.set_source(source, cx);
        });
        self.sync_record(cx);
        self.recount(cx);
        self.changed(cx);
    }

    pub fn refresh(&mut self, shown: Shown, cx: &mut Context<Self>) {
        let place = self.place(cx);
        self.show(shown, cx);
        if let Some(at) = self.find(&place, cx) {
            self.table.update(cx, |table, cx| table.select(at, cx));
        }
    }

    pub fn place(&self, cx: &App) -> Place {
        let table = self.table.read(cx);
        let cursor = table.cursor();
        Place {
            cursor,
            identity: cursor.and_then(|at| self.identity(at.row, cx)),
            scrolled: table.scrolled(),
        }
    }

    pub fn return_to(&mut self, place: &Place, cx: &mut Context<Self>) {
        let Some(at) = self.find(place, cx) else {
            return;
        };
        self.table
            .update(cx, |table, cx| table.restore(at, place.scrolled, cx));
        self.sync_record(cx);
    }

    fn find(&self, place: &Place, cx: &App) -> Option<CellPosition> {
        let mut at = place.cursor?;
        if let Some(identity) = &place.identity {
            at.row = (0..self.row_count(cx))
                .find(|&row| self.identity(row, cx).as_ref() == Some(identity))
                .unwrap_or(at.row);
        }
        Some(at)
    }

    fn identity(&self, row: usize, cx: &App) -> Option<Vec<Cell>> {
        let source = self.source(cx);
        let cells = source.result.rows.get(row)?;
        if source.keys.is_empty() {
            return None;
        }
        Some(
            source
                .result
                .columns
                .iter()
                .zip(cells)
                .filter(|(column, _)| source.keys.contains(&column.name))
                .map(|(_, cell)| cell.clone())
                .collect(),
        )
    }

    pub fn append(&mut self, rows: Vec<Vec<Cell>>, truncated: bool, cx: &mut Context<Self>) {
        let at = self.row_count(cx);
        let count = rows.len();
        self.table.update(cx, |table, cx| {
            table.update_source(
                |source| {
                    source.result.rows.extend(rows);
                    source.result.truncated = truncated;
                },
                cx,
            );
            table.rows_inserted(at, count, cx);
        });
        if let Some(cell) = self.loaded.as_mut().and_then(|loaded| loaded.cell.as_mut())
            && cell.row >= at
        {
            cell.row += count;
        }
        self.sync_record(cx);
        self.recount(cx);
        cx.notify();
    }

    pub fn has_inserts(&self, cx: &App) -> bool {
        self.source(cx).changes.inserted_len() > 0
    }

    pub fn row_lock(&self, is_new: bool, cx: &App) -> Option<Lock> {
        self.source(cx).row_lock(is_new)
    }

    pub fn freeze(&mut self, frozen: bool, cx: &mut Context<Self>) {
        if self.source(cx).frozen == frozen {
            return;
        }
        if frozen {
            self.commit_edit(cx);
        }
        self.loaded = None;
        self.update_source(|source| source.frozen = frozen, cx);
    }

    pub fn clear_rows(&mut self, cx: &mut Context<Self>) {
        self.update_source(
            |source| {
                source.result.rows.clear();
                source.result.truncated = false;
                source.changes.clear();
            },
            cx,
        );
        self.changed(cx);
    }

    pub fn discard(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| table.commit_edit(cx));
        self.loaded = None;
        self.update_source(|source| source.changes.clear(), cx);
        self.changed(cx);
    }

    pub fn set_access(&mut self, access: EditAccess, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        self.loaded = None;
        self.update_source(|source| source.access = access, cx);
    }

    pub fn row_count(&self, cx: &App) -> usize {
        self.source(cx).result.rows.len()
    }

    pub fn pending(&self, cx: &App) -> usize {
        self.source(cx).changes.count()
    }

    pub fn snapshot(&self, cx: &App) -> ResultSet {
        self.source(cx).result.clone()
    }

    pub fn access(&self, cx: &App) -> EditAccess {
        self.source(cx).access.clone()
    }

    pub fn cursor(&self, cx: &App) -> Option<CellPosition> {
        self.table.read(cx).cursor()
    }

    pub fn row_values(&self, row: usize, cx: &App) -> Vec<(String, Cell)> {
        let source = self.source(cx);
        source
            .result
            .columns
            .iter()
            .enumerate()
            .map(|(index, column)| {
                let cell = source.value(row, index).cloned().unwrap_or(Cell::Null);
                (column.name.clone(), cell)
            })
            .collect()
    }

    pub fn row_changes(&self, key_columns: &[String], cx: &App) -> Vec<RowChange> {
        let source = self.source(cx);
        source
            .changes
            .row_changes(&source.result.columns, &source.result.rows, key_columns)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.record_mode {
            self.record.focus_handle(cx).focus(window, cx);
        } else {
            self.table.focus_handle(cx).focus(window, cx);
        }
    }

    pub fn select_first(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if table.cursor().is_some() {
                table.select(CellPosition::default(), cx);
            }
        });
        self.sync_record(cx);
    }

    pub fn select_last(&mut self, cx: &mut Context<Self>) {
        self.table.update(cx, |table, cx| {
            if let Some(at) = table.cursor() {
                let row = table.source().total_rows().saturating_sub(1);
                table.select(CellPosition { row, ..at }, cx);
            }
        });
        self.sync_record(cx);
    }

    fn on_table(&mut self, event: &DataTableEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            DataTableEvent::Activated(at) => self.begin_edit(*at, window, cx),
            DataTableEvent::EditCommitted { cell, value } => {
                self.apply_text(*cell, value.to_string(), cx)
            }
            DataTableEvent::HeaderClicked(column) => {
                self.toggle_sort(*column, window.modifiers().alt, cx)
            }
            DataTableEvent::SelectionChanged => {
                self.apply_draft(cx);
                self.sync_record(cx);
                self.recount(cx);
                cx.emit(GridEvent::Selected);
                cx.notify();
            }
            DataTableEvent::LinkClicked(at) => {
                self.follow(*at, window.modifiers().secondary(cx), cx)
            }
            DataTableEvent::ReachedEnd => cx.emit(GridEvent::ReachedEnd),
            DataTableEvent::ColumnResized { .. } | DataTableEvent::EditCancelled(_) => {}
        }
    }

    fn on_record(&mut self, event: &DataTableEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.table.read(cx).cursor().map(|at| at.row) else {
            return;
        };
        match event {
            DataTableEvent::Activated(at) => {
                let cell = CellPosition {
                    row,
                    column: at.row,
                };
                if self.refuses(cell, window, cx) {
                    return;
                }
                let text = self.text_of(cell, cx);
                let line = at.row;
                self.record.update(cx, |record, cx| {
                    record.select(
                        CellPosition {
                            row: line,
                            column: 1,
                        },
                        cx,
                    );
                    record.begin_edit(Some(text.into()), window, cx);
                });
            }
            DataTableEvent::EditCommitted { cell, value } => self.apply_text(
                CellPosition {
                    row,
                    column: cell.row,
                },
                value.to_string(),
                cx,
            ),
            DataTableEvent::SelectionChanged => {
                if let Some(line) = self.record.read(cx).cursor().map(|at| at.row) {
                    self.table.update(cx, |table, cx| {
                        table.select(CellPosition { row, column: line }, cx)
                    });
                }
            }
            _ => {}
        }
    }

    fn sync_record(&mut self, cx: &mut Context<Self>) {
        if !self.record_mode {
            return;
        }
        let row = self.table.read(cx).cursor().map(|at| at.row);
        let source = self.source(cx);
        let strings = source.strings;
        let rows = row
            .map(|row| {
                source
                    .result
                    .columns
                    .iter()
                    .enumerate()
                    .map(|(index, column)| (column.name.clone().into(), source.display(row, index)))
                    .collect()
            })
            .unwrap_or_default();
        self.record.update(cx, |record, cx| {
            record.update_source(
                |source| {
                    source.rows = rows;
                    source.column_title = strings.column().into();
                    source.value_title = strings.value().into();
                },
                cx,
            )
        });
    }

    fn toggle_record(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        let Some(at) = self.table.read(cx).cursor() else {
            return;
        };
        self.record_mode = !self.record_mode;
        self.sync_record(cx);
        if self.record_mode {
            self.record.update(cx, |record, cx| {
                record.select(
                    CellPosition {
                        row: at.column,
                        column: 1,
                    },
                    cx,
                )
            });
        } else {
            self.table.update(cx, |table, _| table.reveal(at));
        }
        self.focus(window, cx);
        cx.notify();
    }

    pub fn toggle_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.apply_draft(cx);
        self.panel_open = !self.panel_open;
        self.loaded = None;
        if self.panel_open {
            self.sync_tree(cx);
            self.doc_mode = self.doc_inspectable;
        } else {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn toggle_sort(&mut self, column: usize, add: bool, cx: &mut Context<Self>) {
        if let Narrowing::Repeated(name) = &self.narrowing {
            let name = name.clone();
            return cx.emit(GridEvent::Notice(Message::new(move |strings| {
                strings.repeated_column(&name)
            })));
        }
        if !self.narrowing.available() {
            return;
        }
        let source = self.source(cx);
        let Some(header) = source.result.columns.get(column) else {
            return;
        };
        let requested = if add {
            let active: &[Sort] = if source.implicit_sort {
                &[]
            } else {
                &source.sort
            };
            added_sort(active, &header.name)
        } else {
            next_sort(&source.sort, &header.name).into_iter().collect()
        };
        cx.emit(GridEvent::SortRequested(requested));
    }

    fn text_of(&self, at: CellPosition, cx: &App) -> String {
        self.source(cx)
            .value(at.row, at.column)
            .and_then(Cell::as_text)
            .unwrap_or_default()
            .to_string()
    }

    fn lock_of(&self, at: CellPosition, cx: &App) -> Option<Lock> {
        let source = self.source(cx);
        match source.value(at.row, at.column) {
            Some(Cell::Binary(_)) => Some(Lock::BinaryValue),
            _ => source.cell_lock(at.row, at.column),
        }
    }

    fn refuse(&mut self, lock: Lock, cx: &mut Context<Self>) {
        let message = tr(cx).lock(&lock);
        let table = if self.record_mode {
            self.record
                .update(cx, |record, cx| record.show_refusal(message.clone(), cx));
            None
        } else {
            Some(self.table.clone())
        };
        match table {
            Some(table) if table.read(cx).cursor().is_some() => {
                table.update(cx, |table, cx| table.show_refusal(message, cx))
            }
            Some(_) => cx.emit(GridEvent::Notice(Message::new(move |strings| {
                strings.lock(&lock)
            }))),
            None => {}
        }
    }

    fn refuses(&mut self, at: CellPosition, _: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.lock_of(at, cx) {
            Some(lock) => {
                self.refuse(lock, cx);
                true
            }
            None => false,
        }
    }

    fn begin_edit(&mut self, at: CellPosition, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text_of(at, cx);
        if self.inspectable(at, &text, cx) || needs_panel(&text) {
            return self.open_value(window, cx);
        }
        if self.refuses(at, window, cx) {
            return;
        }
        self.table.update(cx, |table, cx| {
            table.begin_edit(Some(text.into()), window, cx)
        });
    }

    fn json_column(&self, column: usize, cx: &App) -> bool {
        self.source(cx)
            .result
            .columns
            .get(column)
            .is_some_and(|column| column.kind == ColumnKind::Json)
    }

    fn inspectable(&self, at: CellPosition, text: &str, cx: &App) -> bool {
        self.json_column(at.column, cx) && document::parse(text).is_some()
    }

    fn activate_doc(&mut self, id: &SharedString, cx: &mut Context<Self>) {
        let id = id.as_ref().to_string();
        if !self.doc_truncated.contains(&id) {
            return;
        }
        self.doc_truncated.remove(&id);
        self.doc_full.insert(id);
        if let Some((_, text)) = self.doc_of.clone() {
            self.rebuild_tree(&text, cx);
        }
    }

    fn sync_tree(&mut self, cx: &mut Context<Self>) {
        let cell = self.table.read(cx).cursor();
        let text = cell.map(|at| self.text_of(at, cx)).unwrap_or_default();
        if self
            .doc_of
            .as_ref()
            .is_some_and(|(loaded, loaded_text)| *loaded == cell && *loaded_text == text)
        {
            return;
        }
        self.doc_full.clear();
        self.doc_of = Some((cell, text.clone()));
        self.rebuild_tree(&text, cx);
    }

    fn rebuild_tree(&mut self, text: &str, cx: &mut Context<Self>) {
        let json = self
            .doc_of
            .as_ref()
            .and_then(|(cell, _)| *cell)
            .is_some_and(|at| self.json_column(at.column, cx));
        let built = if json {
            let parsed = document::parse(text);
            self.doc_inspectable = parsed.is_some();
            parsed
                .map(|value| document::build(&value, &self.doc_full))
                .unwrap_or_else(document::Document::empty)
        } else {
            self.doc_inspectable = false;
            document::Document::empty()
        };
        self.doc_truncated = built.truncated;
        let nodes = document::tree_nodes(&built.nodes);
        self.doc.update(cx, |tree, cx| tree.set_nodes(nodes, cx));
    }

    fn open_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.table.read(cx).cursor().is_none() {
            return;
        }
        self.panel_open = true;
        self.loaded = None;
        self.sync_panel(window, cx);
        self.sync_tree(cx);
        self.doc_mode = self.doc_inspectable;
        if self.doc_mode {
            self.doc.focus_handle(cx).focus(window, cx);
        } else {
            let shown = if self.sync_pretty(window, cx) && self.formatted {
                &self.pretty
            } else {
                &self.value
            };
            shown.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn apply_text(&mut self, at: CellPosition, text: String, cx: &mut Context<Self>) {
        let unchanged = match self.source(cx).value(at.row, at.column) {
            Some(Cell::Text(value)) => value.as_ref() == text,
            Some(Cell::Null) | None => text.is_empty(),
            Some(Cell::Binary(_)) => true,
        };
        if !unchanged {
            self.write(at, Cell::text(text), cx);
        }
    }

    fn write(&mut self, at: CellPosition, value: Cell, cx: &mut Context<Self>) {
        if let Some(lock) = self.lock_of(at, cx) {
            return self.refuse(lock, cx);
        }
        self.update_source(
            |source| {
                source
                    .changes
                    .set(&source.result.rows, at.row, at.column, value)
            },
            cx,
        );
        self.table.update(cx, |table, cx| table.fit_cell(at, cx));
        self.changed(cx);
    }

    fn draft(&self, cx: &App) -> Option<(CellPosition, String)> {
        let loaded = self.loaded.as_ref()?;
        let at = loaded.cell?;
        let text = self.value.read(cx).value().to_string();
        (loaded.lock.is_none() && text != loaded.text).then_some((at, text))
    }

    fn apply_draft(&mut self, cx: &mut Context<Self>) {
        if let Some((at, text)) = self.draft(cx) {
            if let Some(loaded) = &mut self.loaded {
                loaded.text = text.clone();
            }
            self.apply_text(at, text, cx);
        }
    }

    pub fn commit_edit(&mut self, cx: &mut Context<Self>) {
        if let Some((at, value)) = self.table.update(cx, |table, cx| table.commit_edit(cx)) {
            self.apply_text(at, value.to_string(), cx);
        }
        if let Some((line, value)) = self.record.update(cx, |record, cx| record.commit_edit(cx))
            && let Some(row) = self.table.read(cx).cursor().map(|at| at.row)
        {
            let at = CellPosition {
                row,
                column: line.row,
            };
            self.apply_text(at, value.to_string(), cx);
        }
        self.apply_draft(cx);
    }

    fn sync_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cell = self.table.read(cx).cursor();
        let wanted = Loaded {
            cell,
            text: cell.map(|at| self.text_of(at, cx)).unwrap_or_default(),
            lock: cell.and_then(|at| self.lock_of(at, cx)),
        };
        if self.loaded.as_ref() == Some(&wanted) {
            return;
        }
        let text = wanted.text.clone();
        self.value
            .update(cx, |value, cx| value.set_value(text, window, cx));
        let text = self.value.read(cx).value().to_string();
        self.loaded = Some(Loaded { text, ..wanted });
    }

    fn selected_result(&self, cx: &App) -> Option<ResultSet> {
        let table = self.table.read(cx);
        let rows = table.selected_rows()?;
        let columns = table.selected_columns()?;
        let source = table.source();
        Some(ResultSet {
            columns: columns
                .clone()
                .map(|column| source.result.columns[column].clone())
                .collect(),
            rows: rows
                .map(|row| {
                    columns
                        .clone()
                        .map(|column| source.value(row, column).cloned().unwrap_or(Cell::Null))
                        .collect()
                })
                .collect(),
            truncated: false,
        })
    }

    fn put(&mut self, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.emit(GridEvent::Notice(Message::text(|strings| strings.copied())));
    }

    fn copy_as(&mut self, format: CopyFormat, cx: &mut Context<Self>) {
        let Some(selected) = self.selected_result(cx) else {
            return;
        };
        let text = match format {
            CopyFormat::Csv => to_csv(&selected),
            CopyFormat::Json => to_json(&selected),
            CopyFormat::Markdown => to_markdown(&selected),
            CopyFormat::SqlInsert => {
                let Some((engine, table)) = &self.insert_target else {
                    return;
                };
                match to_sql_insert(engine.dialect(), table, &selected) {
                    Ok(text) => text,
                    Err(error) => {
                        return cx.emit(GridEvent::Notice(Message::error(error)));
                    }
                }
            }
        };
        self.put(text, cx);
    }

    fn copy_row(&mut self, cx: &mut Context<Self>) {
        let Some(rows) = self.table.read(cx).selected_rows() else {
            return;
        };
        let source = self.source(cx);
        let text = rows
            .map(|row| {
                (0..source.result.columns.len())
                    .map(|column| {
                        source
                            .value(row, column)
                            .and_then(Cell::as_text)
                            .unwrap_or_default()
                            .to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.put(text, cx);
    }

    fn paste(&mut self, cursor: CellPosition, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        self.commit_edit(cx);
        let cells = if self.record_mode {
            let column = self.record.read(cx).cursor().map(|at| at.row);
            vec![CellPosition {
                row: cursor.row,
                column: column.unwrap_or(cursor.column),
            }]
        } else {
            let table = self.table.read(cx);
            match (table.selected_rows(), table.selected_columns()) {
                (Some(rows), Some(columns)) => rows
                    .flat_map(|row| {
                        columns
                            .clone()
                            .map(move |column| CellPosition { row, column })
                    })
                    .collect(),
                _ => vec![cursor],
            }
        };
        self.loaded = None;
        for at in cells {
            if let Some(lock) = self.lock_of(at, cx) {
                return self.refuse(lock, cx);
            }
            self.apply_text(at, text.clone(), cx);
        }
    }

    pub fn add_row(&mut self, duplicate: bool, cx: &mut Context<Self>) {
        if let Some(lock) = self.source(cx).row_lock(true) {
            return self.refuse(lock, cx);
        }
        self.commit_edit(cx);
        let copied = self
            .table
            .read(cx)
            .cursor()
            .filter(|_| duplicate)
            .map(|at| at.row);
        self.update_source(
            |source| {
                let width = source.result.columns.len();
                source.changes.insert_row(width);
                let added = source.total_rows() - 1;
                let Some(from) = copied else {
                    return;
                };
                for column in 0..width {
                    if source.keys.contains(&source.result.columns[column].name) {
                        continue;
                    }
                    match source.value(from, column).cloned() {
                        Some(Cell::Binary(_)) | None => {}
                        Some(value) => {
                            source
                                .changes
                                .set(&source.result.rows, added, column, value)
                        }
                    }
                }
            },
            cx,
        );
        self.table.update(cx, |table, cx| {
            let row = table.source().total_rows() - 1;
            let column = table.cursor().map(|at| at.column).unwrap_or_default();
            table.select(CellPosition { row, column }, cx);
        });
        self.changed(cx);
    }

    pub fn delete_rows(&mut self, cx: &mut Context<Self>) {
        self.commit_edit(cx);
        let Some(rows) = self.table.read(cx).selected_rows() else {
            return cx.emit(GridEvent::Notice(Message::text(|strings| {
                strings.select_first()
            })));
        };
        let source = self.source(cx);
        if let Some(lock) = rows
            .clone()
            .find_map(|row| source.row_lock(source.is_new(row)))
        {
            return self.refuse(lock, cx);
        }
        self.update_source(
            |source| {
                let original = source.result.rows.len();
                for row in rows.rev() {
                    source.changes.delete(original, row);
                }
            },
            cx,
        );
        self.changed(cx);
    }

    fn follow(&mut self, at: CellPosition, new_tab: bool, cx: &mut Context<Self>) {
        let source = self.source(cx);
        let Some(column) = source.result.columns.get(at.column) else {
            return;
        };
        if source.links.contains(&column.name) && !source.is_new(at.row) {
            cx.emit(GridEvent::Follow {
                row: at.row,
                column: column.name.clone(),
                new_tab,
            });
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.table.read(cx).cursor();
        match (command, at) {
            (Command::AddRow, _) => self.add_row(false, cx),
            (Command::DuplicateRow, _) => self.add_row(true, cx),
            (Command::DeleteRow, _) => self.delete_rows(cx),
            (_, None) => cx.emit(GridEvent::Notice(Message::text(|strings| {
                strings.select_first()
            }))),
            (Command::Edit, Some(at)) => self.begin_edit(at, window, cx),
            (Command::OpenValue, Some(_)) => self.open_value(window, cx),
            (Command::SetNull, Some(at)) => self.write(at, Cell::Null, cx),
            (Command::RevertCell | Command::RevertRow, Some(_)) if self.source(cx).frozen => {
                self.refuse(Lock::Busy, cx)
            }
            (Command::RevertCell, Some(at)) => {
                self.loaded = None;
                self.update_source(
                    |source| {
                        if let Some(original) = source
                            .result
                            .rows
                            .get(at.row)
                            .and_then(|row| row.get(at.column))
                            .cloned()
                        {
                            source
                                .changes
                                .set(&source.result.rows, at.row, at.column, original);
                        }
                    },
                    cx,
                );
                self.changed(cx);
            }
            (Command::RevertRow, Some(at)) => {
                self.loaded = None;
                self.update_source(
                    |source| {
                        let original = source.result.rows.len();
                        source.changes.revert_row(original, at.row);
                    },
                    cx,
                );
                self.changed(cx);
            }
            (Command::CopyRow, Some(_)) => self.copy_row(cx),
            (Command::Paste, Some(at)) => self.paste(at, cx),
            (Command::TogglePanel, Some(_)) => self.toggle_panel(window, cx),
            (Command::CopyAs(format), Some(_)) => self.copy_as(format, cx),
            (Command::Filter(operator), Some(at)) => {
                let source = self.source(cx);
                if let (Some(column), Some(cell)) = (
                    source.result.columns.get(at.column).cloned(),
                    source.value(at.row, at.column).cloned(),
                ) {
                    cx.emit(GridEvent::FilterRequested {
                        column,
                        cell,
                        operator,
                    });
                }
            }
            (Command::Follow(new_tab), Some(at)) => self.follow(at, new_tab, cx),
            (Command::Referencing(index), Some(at)) => {
                cx.emit(GridEvent::Referencing { row: at.row, index })
            }
        }
    }

    fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found.get_or_insert_default();
        self.query.update(cx, |query, cx| {
            query.focus(window, cx);
            query.select_all(window, cx);
        });
        self.seek(Seek::From, cx);
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.found = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn seek(&mut self, direction: Seek, cx: &mut Context<Self>) {
        if self.found.is_none() {
            return;
        }
        let query = self.query.read(cx).value();
        let source = self.source(cx);
        let found = find::matches(
            source.row_count(),
            source.column_count(),
            |row, column| source.value(row, column).and_then(Cell::as_text),
            &query,
        );
        let cursor = self.table.read(cx).cursor().unwrap_or_default();
        let target = find::seek(&found, cursor, direction).map(|index| found[index]);
        self.found = Some(found);
        if let Some(target) = target {
            self.table.update(cx, |table, cx| table.select(target, cx));
            self.sync_record(cx);
        }
        cx.notify();
    }

    fn find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let found = self.found.as_ref()?;
        let loaded = self.source(cx).row_count() as u64;
        let cursor = self.table.read(cx).cursor();
        let status = if self.query.read(cx).value().is_empty() {
            tr(cx).searching_rows(loaded)
        } else if found.is_empty() {
            tr(cx).no_match_in_rows(loaded)
        } else {
            let at = found
                .iter()
                .position(|at| Some(*at) == cursor)
                .map_or(0, |index| index + 1);
            tr(cx).match_in_rows(at as u64, found.len() as u64, loaded)
        };
        let grid = cx.entity().downgrade();
        let previous = grid.clone();
        let next = grid.clone();
        let bar = FindBar::new(
            &self.query,
            move |_, cx| {
                previous
                    .update(cx, |grid, cx| grid.seek(Seek::Previous, cx))
                    .ok();
            },
            move |_, cx| {
                next.update(cx, |grid, cx| grid.seek(Seek::Next, cx)).ok();
            },
            move |window, cx| {
                grid.update(cx, |grid, cx| grid.close_find(window, cx)).ok();
            },
        )
        .status(status);
        Some(
            div()
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .capture_action(cx.listener(|grid, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    grid.close_find(window, cx);
                }))
                .child(bar),
        )
    }

    fn sync_pretty(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let current = self.value.read(cx).value();
        if let Some((source, formattable)) = &self.pretty_of
            && *source == current
        {
            return *formattable;
        }
        let formatted = pretty_json(&current);
        let formattable = formatted.is_some();
        self.pretty.update(cx, |pretty, cx| {
            pretty.set_value(formatted.unwrap_or_default(), window, cx)
        });
        self.pretty_of = Some((current, formattable));
        formattable
    }

    fn save_value(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.loaded.as_ref().and_then(|loaded| loaded.cell) else {
            return;
        };
        let column = &self.source(cx).result.columns[at.column];
        let text = self.value.read(cx).value().to_string();
        let extension = if pretty_json(&text).is_some() {
            "json"
        } else {
            "txt"
        };
        let name = format!("{}.{extension}", column.name.replace(['/', '\\'], "_"));
        export::save_value(text, name, window, cx);
    }

    fn value_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let formattable = self.sync_pretty(window, cx);
        let formatted = formattable && self.formatted;
        let strings = tr(cx);
        let loaded = self.loaded.clone();
        let at = loaded.as_ref().and_then(|loaded| loaded.cell);
        let lock = loaded.as_ref().and_then(|loaded| loaded.lock.clone());
        let title: SharedString = at
            .map(|at| {
                let column = &self.source(cx).result.columns[at.column];
                format!("{} · {}", column.name, column.type_name).into()
            })
            .unwrap_or_default();
        let note: Option<String> =
            at.and_then(|at| match self.source(cx).value(at.row, at.column) {
                _ if lock.is_some() => lock.as_ref().map(|lock| strings.lock(lock)),
                Some(Cell::Null) => Some(strings.value_is_null().to_string()),
                _ => None,
            });
        let locked = at.is_none() || lock.is_some();
        if self.doc_mode && !self.doc_inspectable {
            self.doc_mode = false;
        }
        let document_mode = self.doc_mode && self.doc_inspectable;
        let note = if document_mode {
            note
        } else {
            note.or_else(|| {
                (formatted && !locked).then(|| strings.formatted_value_note().to_string())
            })
        };
        let theme = Theme::of(cx);
        let hint = theme.palette.hint;
        let owner = cx.entity().downgrade();
        let apply = owner.clone();
        let null = owner.clone();
        let copy = owner.clone();
        let save = owner.clone();
        let format = owner.clone();
        let stored = at.and_then(|at| self.source(cx).value(at.row, at.column));
        let saveable = matches!(stored, Some(Cell::Text(_)));
        let shown = if formatted {
            self.pretty.clone()
        } else {
            self.value.clone()
        };
        let body = if document_mode {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap(size::GAP)
                .p(size::PADDING)
                .child(div().flex_none().truncate().child(title))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.doc.clone().into_any_element()),
                )
                .children(note.map(|note| div().text_color(hint).child(note)))
                .child(
                    div().flex().flex_wrap().gap(size::BAR_GAP).child(
                        Button::new("value-copy")
                            .dense()
                            .label(strings.copy())
                            .disabled(at.is_none())
                            .on_click(move |_, _, cx| {
                                copy.update(cx, |grid, cx| {
                                    let text = shown.read(cx).value().to_string();
                                    grid.put(text, cx);
                                })
                                .ok();
                            }),
                    ),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap(size::GAP)
                .p(size::PADDING)
                .child(div().flex_none().truncate().child(title))
                .child(
                    div()
                        .flex_1()
                        .min_h(size::value_height(cx))
                        .child(TextArea::new(&shown).code().readonly(locked || formatted)),
                )
                .children(formattable.then(|| {
                    Checkbox::new("value-format")
                        .label(strings.format_json())
                        .checked(formatted)
                        .on_change(move |checked, _, cx| {
                            format
                                .update(cx, |grid, cx| {
                                    grid.formatted = checked;
                                    cx.notify();
                                })
                                .ok();
                        })
                }))
                .children(note.map(|note| div().text_color(hint).child(note)))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(size::BAR_GAP)
                        .child(
                            Button::new("value-apply")
                                .dense()
                                .primary()
                                .label(strings.apply())
                                .disabled(locked || self.draft(cx).is_none())
                                .on_click(move |_, window, cx| {
                                    apply
                                        .update(cx, |grid, cx| {
                                            grid.apply_draft(cx);
                                            grid.focus(window, cx);
                                        })
                                        .ok();
                                }),
                        )
                        .child(
                            Button::new("value-null")
                                .dense()
                                .label(strings.set_null())
                                .disabled(locked)
                                .on_click(move |_, window, cx| {
                                    null.update(cx, |grid, cx| {
                                        grid.loaded = None;
                                        grid.run(Command::SetNull, window, cx)
                                    })
                                    .ok();
                                }),
                        )
                        .child(
                            Button::new("value-copy")
                                .dense()
                                .label(strings.copy())
                                .disabled(at.is_none())
                                .on_click(move |_, _, cx| {
                                    copy.update(cx, |grid, cx| {
                                        let text = shown.read(cx).value().to_string();
                                        grid.put(text, cx);
                                    })
                                    .ok();
                                }),
                        )
                        .child(
                            Button::new("value-save")
                                .dense()
                                .label(strings.save_to_file())
                                .disabled(!saveable)
                                .on_click(move |_, window, cx| {
                                    save.update(cx, |grid, cx| grid.save_value(window, cx)).ok();
                                }),
                        ),
                )
        };
        let mut panel = SidePanel::new("value-panel");
        if self.doc_inspectable {
            panel = panel.segment(strings.document());
        }
        let switch = owner.clone();
        panel
            .segment(strings.value())
            .selected(usize::from(document_mode))
            .on_select(move |index, window, cx| {
                switch
                    .update(cx, |grid, cx| {
                        grid.doc_mode = index == 0 && grid.doc_inspectable;
                        if grid.doc_mode {
                            grid.sync_tree(cx);
                            grid.doc.focus_handle(cx).focus(window, cx);
                        } else {
                            let shown = if grid.sync_pretty(window, cx) && grid.formatted {
                                &grid.pretty
                            } else {
                                &grid.value
                            };
                            shown.focus_handle(cx).focus(window, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            })
            .on_close(move |window, cx| {
                owner
                    .update(cx, |grid, cx| grid.toggle_panel(window, cx))
                    .ok();
            })
            .child(body)
    }
}

impl Render for DataGrid {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.panel_open {
            self.sync_panel(window, cx);
            self.sync_tree(cx);
        }
        macro_rules! forward {
            ($action:ty, $command:expr) => {
                cx.listener(|grid, _: &$action, window, cx| grid.run($command, window, cx))
            };
        }
        let body = if self.record_mode {
            self.record.clone().into_any_element()
        } else {
            self.table.clone().into_any_element()
        };
        let content = if self.panel_open {
            Split::horizontal(("grid-split", cx.entity_id()))
                .pane(Pane::new().child(body))
                .pane(
                    Pane::new()
                        .size(size::panel_width(cx))
                        .child(self.value_panel(window, cx)),
                )
                .into_any_element()
        } else {
            body
        };
        let find_bar = self.find_bar(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(
                cx.listener(|grid, _: &keymap::FindInGrid, window, cx| grid.open_find(window, cx)),
            )
            .children(find_bar)
            .on_action(forward!(keymap::AddRow, Command::AddRow))
            .on_action(forward!(keymap::DuplicateRow, Command::DuplicateRow))
            .on_action(forward!(keymap::DeleteRow, Command::DeleteRow))
            .on_action(forward!(keymap::SetNull, Command::SetNull))
            .on_action(forward!(keymap::OpenValue, Command::OpenValue))
            .on_action(forward!(keymap::CopyRow, Command::CopyRow))
            .on_action(forward!(keymap::PasteCells, Command::Paste))
            .on_action(forward!(keymap::FollowLink, Command::Follow(false)))
            .on_action(cx.listener(|grid, _: &keymap::ToggleRecord, window, cx| {
                grid.toggle_record(window, cx)
            }))
            .on_action(cx.listener(|grid, _: &keymap::TogglePanel, window, cx| {
                grid.toggle_panel(window, cx)
            }))
            .on_action(cx.listener(|grid, _: &keymap::RevertCell, window, cx| {
                let edited = grid.cursor(cx).is_some_and(|at| {
                    let source = grid.source(cx);
                    source.changes.is_edited(at.row, at.column)
                        || source.changes.mark(source.result.rows.len(), at.row)
                            == super::changes::RowMark::Deleted
                });
                if !edited {
                    return cx.propagate();
                }
                let command = if grid
                    .cursor(cx)
                    .is_some_and(|at| grid.source(cx).changes.is_edited(at.row, at.column))
                {
                    Command::RevertCell
                } else {
                    Command::RevertRow
                };
                grid.run(command, window, cx)
            }))
            .child(content)
    }
}

fn item(
    owner: &WeakEntity<DataGrid>,
    label: impl Into<SharedString>,
    command: Command,
) -> MenuItem {
    let owner = owner.clone();
    MenuItem::new(label).on_select(move |window, cx| {
        owner
            .update(cx, |grid, cx| grid.run(command, window, cx))
            .ok();
    })
}

fn cell_menu(owner: &WeakEntity<DataGrid>, at: CellPosition, menu: Menu, cx: &mut App) -> Menu {
    let Some(grid) = owner.upgrade() else {
        return menu;
    };
    let grid = grid.read(cx);
    let strings = tr(cx);
    let source = grid.source(cx);
    let locked = grid.lock_of(at, cx).is_some();
    let read_only = source.access.read_only();
    let linked = source
        .result
        .columns
        .get(at.column)
        .is_some_and(|column| source.links.contains(&column.name))
        && !source.is_new(at.row);
    let copy_as = [
        ("CSV", CopyFormat::Csv),
        ("JSON", CopyFormat::Json),
        ("Markdown", CopyFormat::Markdown),
        ("SQL INSERT", CopyFormat::SqlInsert),
    ]
    .into_iter()
    .filter(|(_, format)| {
        !matches!(format, CopyFormat::SqlInsert) || grid.language == QueryLanguage::Sql
    })
    .fold(Menu::new(), |menu, (label, format)| {
        let unavailable = matches!(format, CopyFormat::SqlInsert) && grid.insert_target.is_none();
        menu.item(item(owner, label, Command::CopyAs(format)).disabled(unavailable))
    });
    let mut menu = menu
        .item(
            MenuItem::new(strings.copy())
                .icon(IconName::Copy)
                .shortcut("Ctrl+C")
                .dispatch(Box::new(raica_ui::Copy)),
        )
        .item(item(owner, strings.copy_row(), Command::CopyRow).shortcut("Ctrl+Shift+C"))
        .submenu(strings.copy_as(), copy_as);
    if !read_only {
        menu = menu.item(
            item(owner, strings.paste(), Command::Paste)
                .icon(IconName::Paste)
                .shortcut("Ctrl+V")
                .disabled(locked),
        );
    }
    menu = menu
        .separator()
        .item(item(owner, strings.view_value(), Command::OpenValue).shortcut("Shift+Enter"));
    if !read_only {
        menu = menu
            .item(
                item(owner, strings.edit_cell(), Command::Edit)
                    .icon(IconName::Edit)
                    .shortcut("Enter")
                    .disabled(locked),
            )
            .item(
                item(owner, strings.set_null(), Command::SetNull)
                    .shortcut("Ctrl+Backspace")
                    .disabled(locked),
            )
            .item(
                item(owner, strings.revert_cell(), Command::RevertCell)
                    .shortcut("Esc")
                    .disabled(!source.changes.is_edited(at.row, at.column)),
            )
            .item(
                item(owner, strings.revert_row(), Command::RevertRow)
                    .disabled(!source.changes.touches(source.result.rows.len(), at.row)),
            )
            .separator()
            .item(
                item(owner, strings.add_row(), Command::AddRow)
                    .icon(IconName::Plus)
                    .shortcut("Alt+Insert"),
            )
            .item(
                item(owner, strings.duplicate_row(), Command::DuplicateRow)
                    .shortcut("Ctrl+Alt+Insert"),
            )
            .item(
                item(owner, strings.delete_row(), Command::DeleteRow)
                    .icon(IconName::Trash)
                    .shortcut("Alt+Delete"),
            );
    }
    if let Narrowing::Repeated(name) = &grid.narrowing {
        menu = menu
            .separator()
            .item(MenuItem::new(strings.repeated_column_short(name)).disabled(true));
    }
    if grid.narrowing.available() {
        if grid.language == QueryLanguage::Sql {
            let filters = FilterOperator::ALL
                .into_iter()
                .fold(Menu::new(), |menu, operator| {
                    let label = match operator {
                        FilterOperator::Equals => "=",
                        FilterOperator::NotEquals => "<>",
                        FilterOperator::Greater => ">",
                        FilterOperator::Less => "<",
                        FilterOperator::IsNull => "IS NULL",
                        FilterOperator::IsNotNull => "IS NOT NULL",
                    };
                    menu.item(item(owner, label, Command::Filter(operator)))
                });
            menu = menu.separator().submenu(strings.filter_by_value(), filters);
        }
        if let Some(column) = source.result.columns.get(at.column) {
            let order = sort_items(owner, &column.name, &source.sort, Menu::new(), strings);
            menu = menu.submenu(strings.order(), order);
        }
    }
    if linked || !grid.referencing.is_empty() {
        menu = menu.separator();
    }
    if linked {
        menu = menu
            .item(
                item(owner, strings.go_to_referenced(), Command::Follow(false))
                    .icon(IconName::Link)
                    .shortcut("Alt+Space"),
            )
            .item(item(
                owner,
                strings.go_to_referenced_new_tab(),
                Command::Follow(true),
            ));
    }
    if !grid.referencing.is_empty() {
        let referencing =
            grid.referencing
                .iter()
                .enumerate()
                .fold(Menu::new(), |menu, (index, label)| {
                    menu.item(item(owner, label.clone(), Command::Referencing(index)))
                });
        menu = menu.submenu(strings.referencing_tables(), referencing);
    }
    let export = [
        (strings.export_csv(), Format::Csv),
        (strings.export_json(), Format::Json),
        (strings.export_markdown(), Format::Markdown),
    ]
    .into_iter()
    .fold(Menu::new(), |menu, (label, format)| {
        menu.item(announce(owner, label, move || GridEvent::Export(format)))
    });
    menu = menu
        .separator()
        .item(
            item(owner, strings.value_panel(), Command::TogglePanel)
                .shortcut("F7")
                .checked(grid.panel_open),
        )
        .submenu(strings.export_data(), export);
    if matches!(grid.narrowing, Narrowing::Table) {
        if grid.language == QueryLanguage::Sql {
            let templates = [
                ("SELECT", Some(TemplateKind::Select)),
                ("INSERT", Some(TemplateKind::Insert)),
                ("UPDATE", Some(TemplateKind::Update)),
                ("DELETE", Some(TemplateKind::Delete)),
                ("DDL", None),
            ]
            .into_iter()
            .fold(Menu::new(), |menu, (label, template)| {
                menu.item(announce(owner, label, move || {
                    GridEvent::Generate(template)
                }))
            });
            menu = menu.submenu(strings.generate_sql(), templates);
        }
        menu = menu.item(
            announce(owner, strings.refresh(), || GridEvent::Refresh)
                .icon(IconName::Refresh)
                .shortcut("F5"),
        );
    }
    menu
}

fn announce(
    owner: &WeakEntity<DataGrid>,
    label: impl Into<SharedString>,
    event: impl Fn() -> GridEvent + 'static,
) -> MenuItem {
    let owner = owner.clone();
    MenuItem::new(label).on_select(move |_, cx| {
        owner.update(cx, |_, cx| cx.emit(event())).ok();
    })
}

fn sort_items(
    owner: &WeakEntity<DataGrid>,
    column: &str,
    active: &[Sort],
    menu: Menu,
    strings: &'static dyn Strings,
) -> Menu {
    let others: Vec<Sort> = active
        .iter()
        .filter(|sort| sort.column != column)
        .cloned()
        .collect();
    let sorted = |label: &'static str, descending: Option<bool>| {
        let name = column.to_string();
        let others = others.clone();
        announce(owner, label, move || {
            GridEvent::SortRequested(match descending {
                Some(descending) => vec![Sort {
                    column: name.clone(),
                    descending,
                }],
                None => others.clone(),
            })
        })
    };
    menu.item(sorted(strings.sort_ascending(), Some(false)).icon(IconName::ArrowUp))
        .item(sorted(strings.sort_descending(), Some(true)).icon(IconName::ArrowDown))
        .item(sorted(strings.sort_none(), None))
}

fn header_menu(owner: &WeakEntity<DataGrid>, column: usize, menu: Menu, cx: &mut App) -> Menu {
    let Some(grid) = owner.upgrade() else {
        return menu;
    };
    let strings = tr(cx);
    let grid = grid.read(cx);
    if let Narrowing::Repeated(name) = &grid.narrowing {
        return menu.item(MenuItem::new(strings.repeated_column_short(name)).disabled(true));
    }
    if !grid.narrowing.available() {
        return menu;
    }
    match grid.source(cx).result.columns.get(column) {
        Some(found) => sort_items(owner, &found.name, &grid.source(cx).sort, menu, strings),
        None => menu,
    }
}

#[cfg(test)]
mod tests {
    use super::{added_sort, needs_panel, next_sort};

    #[test]
    fn values_a_single_line_editor_would_damage_open_in_the_panel() {
        assert!(!needs_panel("Le Van Chi"));
        assert!(needs_panel("first\nsecond"));
        assert!(needs_panel("a\tb"));
        assert!(needs_panel("a\r"));
        assert!(needs_panel(&"x".repeat(121)));
    }

    #[test]
    fn alt_click_adds_reverses_and_removes_one_column_of_several() {
        let shape = |sort: &[raica_domain::Sort]| {
            sort.iter()
                .map(|sort| (sort.column.clone(), sort.descending))
                .collect::<Vec<_>>()
        };
        let one = added_sort(&[], "city");
        let two = added_sort(&one, "name");
        assert_eq!(
            shape(&two),
            [("city".into(), false), ("name".into(), false)]
        );
        let reversed = added_sort(&two, "city");
        assert_eq!(
            shape(&reversed),
            [("city".into(), true), ("name".into(), false)]
        );
        assert_eq!(
            shape(&added_sort(&reversed, "city")),
            [("name".into(), false)]
        );
    }

    #[test]
    fn a_header_click_cycles_ascending_descending_off() {
        let ascending = next_sort(&[], "id").unwrap();
        assert!(!ascending.descending);
        let descending = next_sort(std::slice::from_ref(&ascending), "id").unwrap();
        assert!(descending.descending);
        assert_eq!(next_sort(std::slice::from_ref(&descending), "id"), None);
        assert!(!next_sort(&[descending], "name").unwrap().descending);
    }
}
