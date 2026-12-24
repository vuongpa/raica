use std::{
    collections::HashSet,
    ops::{Range, RangeInclusive},
};

use gpui::{
    App, Axis, Bounds, ClipboardItem, Context, DragMoveEvent, EntityId, EventEmitter, FocusHandle,
    Focusable, FontFeatures, InteractiveElement, IntoElement, KeyBinding, MouseButton,
    ParentElement, Pixels, Point, Render, ScrollEvent, ScrollStrategy, SharedString, Styled,
    UniformListScrollHandle, Window, actions, div, point, prelude::FluentBuilder as _, px,
    uniform_list,
};
use gpui_base::{ElementExt as _, input::Copy};

use super::{
    edit::{Editing, Refusal},
    scroll::HorizontalScroll,
    selection::{CellPosition, Selection},
    source::TableSource,
    widths,
};
use crate::{
    menu::Menu,
    scrollbar::scrollbar,
    theme::{Surface, Theme, size},
    window_ext::WindowExt as _,
};

actions!(
    raica_table,
    [
        CellUp,
        CellDown,
        CellLeft,
        CellRight,
        ExtendUp,
        ExtendDown,
        ExtendLeft,
        ExtendRight,
        RowStart,
        RowEnd,
        TableStart,
        TableEnd,
        PageUp,
        PageDown,
        ActivateCell,
        SelectEverything
    ]
);

const CONTEXT: &str = "DataTable && !CellEditing";

macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", CellUp, Some(CONTEXT)),
        KeyBinding::new("down", CellDown, Some(CONTEXT)),
        KeyBinding::new("left", CellLeft, Some(CONTEXT)),
        KeyBinding::new("right", CellRight, Some(CONTEXT)),
        KeyBinding::new("shift-up", ExtendUp, Some(CONTEXT)),
        KeyBinding::new("shift-down", ExtendDown, Some(CONTEXT)),
        KeyBinding::new("shift-left", ExtendLeft, Some(CONTEXT)),
        KeyBinding::new("shift-right", ExtendRight, Some(CONTEXT)),
        KeyBinding::new("home", RowStart, Some(CONTEXT)),
        KeyBinding::new("end", RowEnd, Some(CONTEXT)),
        KeyBinding::new(primary!("home"), TableStart, Some(CONTEXT)),
        KeyBinding::new(primary!("end"), TableEnd, Some(CONTEXT)),
        KeyBinding::new("pageup", PageUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", PageDown, Some(CONTEXT)),
        KeyBinding::new("enter", ActivateCell, Some(CONTEXT)),
        KeyBinding::new("f2", ActivateCell, Some(CONTEXT)),
        KeyBinding::new(primary!("a"), SelectEverything, Some(CONTEXT)),
        KeyBinding::new(primary!("c"), Copy, Some(CONTEXT)),
    ]);
}

#[derive(Clone, Debug, PartialEq)]
pub enum DataTableEvent {
    SelectionChanged,
    Activated(CellPosition),
    HeaderClicked(usize),
    ColumnResized {
        column: usize,
        width: Pixels,
    },
    EditCommitted {
        cell: CellPosition,
        value: SharedString,
    },
    EditCancelled(CellPosition),
    LinkClicked(CellPosition),
    ReachedEnd,
}

type CellMenu = std::rc::Rc<dyn Fn(CellPosition, Menu, &mut Window, &mut App) -> Menu>;
type HeaderMenu = std::rc::Rc<dyn Fn(usize, Menu, &mut Window, &mut App) -> Menu>;

#[derive(Clone)]
pub(super) struct ColumnDrag {
    pub(super) table: EntityId,
    pub(super) column: usize,
}

pub struct DataTable<S: TableSource> {
    pub(super) source: S,
    pub(super) widths: Vec<Pixels>,
    titles: Vec<SharedString>,
    measured_as: Option<(SharedString, Pixels, SharedString)>,
    fill_last: bool,
    measure: bool,
    fitted: Option<CellPosition>,
    manual: HashSet<usize>,
    pub(super) row_number_width: Pixels,
    pub(super) selection: Selection,
    pub(super) focus: FocusHandle,
    pub(super) vertical: UniformListScrollHandle,
    pub(super) horizontal: HorizontalScroll,
    restored_left: Option<Pixels>,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) editing: Option<Editing>,
    pub(super) refusal: Option<Refusal>,
    pub(super) dragging: bool,
    pub(super) resized: Option<usize>,
    pub(super) reached: usize,
    cell_menu: Option<CellMenu>,
    header_menu: Option<HeaderMenu>,
}

impl<S: TableSource> EventEmitter<DataTableEvent> for DataTable<S> {}

impl<S: TableSource> DataTable<S> {
    pub fn new(source: S, cx: &mut Context<Self>) -> Self {
        Self {
            source,
            widths: Vec::new(),
            titles: Vec::new(),
            measured_as: None,
            fill_last: false,
            measure: true,
            fitted: None,
            manual: HashSet::new(),
            row_number_width: px(0.),
            selection: Selection::default(),
            focus: cx.focus_handle(),
            vertical: UniformListScrollHandle::new(),
            horizontal: HorizontalScroll::default(),
            restored_left: None,
            bounds: Bounds::default(),
            editing: None,
            refusal: None,
            dragging: false,
            resized: None,
            reached: 0,
            cell_menu: None,
            header_menu: None,
        }
    }

    pub fn fill_last_column(mut self) -> Self {
        self.fill_last = true;
        self
    }

    pub fn source(&self) -> &S {
        &self.source
    }

    pub fn update_source(&mut self, change: impl FnOnce(&mut S), cx: &mut Context<Self>) {
        change(&mut self.source);
        self.refresh(cx);
    }

    pub fn set_source(&mut self, source: S, cx: &mut Context<Self>) {
        self.source = source;
        self.editing = None;
        self.refusal = None;
        self.selection = Selection::default();
        self.reached = 0;
        self.vertical.scroll_to_item(0, ScrollStrategy::Top);
        self.horizontal.scroll_to(px(0.));
        self.restored_left = None;
        self.refresh(cx);
    }

    pub fn scrolled(&self) -> Point<Pixels> {
        let down = self.vertical.0.borrow().base_handle.offset().y;
        point(self.horizontal.scrolled(), down)
    }

    pub fn restore(
        &mut self,
        cursor: CellPosition,
        scrolled: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.apply_selection(Selection::cell(cursor), cx);
        let mut vertical = self.vertical.0.borrow_mut();
        vertical.deferred_scroll_to_item = None;
        vertical.base_handle.set_offset(point(px(0.), scrolled.y));
        drop(vertical);
        self.restored_left = Some(scrolled.x);
    }

    pub fn rows_inserted(&mut self, at: usize, count: usize, cx: &mut Context<Self>) {
        let cursor = self.selection.cursor;
        self.selection = self
            .selection
            .shifted(at, count)
            .clamped(self.source.row_count(), self.source.column_count());
        if let Some(editing) = &mut self.editing
            && editing.cell.row >= at
        {
            editing.cell.row += count;
        }
        if cursor.row >= at {
            self.reveal(self.selection.cursor);
        }
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.measure = true;
        self.selection = self
            .selection
            .clamped(self.source.row_count(), self.source.column_count());
        cx.notify();
    }

    pub fn set_cell_menu(
        &mut self,
        build: impl Fn(CellPosition, Menu, &mut Window, &mut App) -> Menu + 'static,
    ) {
        self.cell_menu = Some(std::rc::Rc::new(build));
    }

    pub fn set_header_menu(
        &mut self,
        build: impl Fn(usize, Menu, &mut Window, &mut App) -> Menu + 'static,
    ) {
        self.header_menu = Some(std::rc::Rc::new(build));
    }

    pub fn cursor(&self) -> Option<CellPosition> {
        self.has_cells().then_some(self.selection.cursor)
    }

    pub fn selected_rows(&self) -> Option<RangeInclusive<usize>> {
        self.has_cells().then(|| self.selection.rows())
    }

    pub fn selected_columns(&self) -> Option<RangeInclusive<usize>> {
        self.has_cells()
            .then(|| self.selection.columns(self.source.column_count()))
    }

    pub fn selected_text(&self) -> String {
        let (Some(rows), Some(columns)) = (self.selected_rows(), self.selected_columns()) else {
            return String::new();
        };
        rows.map(|row| {
            columns
                .clone()
                .map(|column| {
                    self.source
                        .cell(row, column)
                        .text
                        .map_or_else(String::new, |text| text.to_string())
                })
                .collect::<Vec<_>>()
                .join("\t")
        })
        .collect::<Vec<_>>()
        .join("\n")
    }

    pub fn column_width(&self, column: usize) -> Option<Pixels> {
        self.widths.get(column).copied()
    }

    pub fn set_column_width(&mut self, column: usize, width: Pixels, cx: &mut Context<Self>) {
        if let Some(current) = self.widths.get_mut(column) {
            *current = width.max(size::COLUMN_MIN_WIDTH);
            cx.notify();
        }
    }

    pub fn fit_cell(&mut self, cell: CellPosition, cx: &mut Context<Self>) {
        self.fitted = Some(cell);
        cx.notify();
    }

    pub fn select(&mut self, cell: CellPosition, cx: &mut Context<Self>) {
        self.apply_selection(Selection::cell(cell), cx);
        self.reveal(cell);
    }

    pub fn select_row(&mut self, row: usize, cx: &mut Context<Self>) {
        let column = self.selection.cursor.column;
        let mut selection = Selection::cell(CellPosition { row, column });
        selection.whole_rows = true;
        self.apply_selection(selection, cx);
        self.reveal(CellPosition { row, column });
    }

    pub fn reveal(&mut self, cell: CellPosition) {
        self.vertical
            .scroll_to_item(cell.row, ScrollStrategy::Nearest);
        if let Some(width) = self.widths.get(cell.column) {
            self.horizontal
                .reveal(self.column_left(cell.column), *width);
        }
    }

    pub(super) fn has_cells(&self) -> bool {
        self.source.row_count() > 0 && self.source.column_count() > 0
    }

    pub(super) fn column_left(&self, column: usize) -> Pixels {
        self.widths
            .iter()
            .take(column)
            .fold(px(0.), |left, width| left + *width)
    }

    pub(super) fn visible_columns(&self, window: &Window) -> Range<usize> {
        let measured = self.horizontal.viewport_width();
        let viewport = if measured > px(0.) {
            measured
        } else {
            window.viewport_size().width
        };
        let start = self.horizontal.scrolled();
        let end = start + viewport;
        let mut left = px(0.);
        let mut first = None;
        let mut past = 0;
        for (column, width) in self.widths.iter().enumerate() {
            if left >= end {
                break;
            }
            if left + *width > start && first.is_none() {
                first = Some(column);
            }
            left += *width;
            past = column + 1;
        }
        first.unwrap_or(0)..past
    }

    pub(super) fn apply_selection(&mut self, selection: Selection, cx: &mut Context<Self>) {
        let selection = selection.clamped(self.source.row_count(), self.source.column_count());
        self.refusal = None;
        if selection != self.selection {
            self.selection = selection;
            cx.emit(DataTableEvent::SelectionChanged);
        }
        cx.notify();
    }

    pub(super) fn extend_to(&mut self, cell: CellPosition, cx: &mut Context<Self>) {
        let mut selection = self.selection;
        selection.cursor = cell;
        self.apply_selection(selection, cx);
    }

    fn step(&mut self, rows: isize, columns: isize, extend: bool, cx: &mut Context<Self>) {
        if !self.has_cells() {
            return;
        }
        let cursor = self.selection.cursor;
        let cell = CellPosition {
            row: cursor
                .row
                .saturating_add_signed(rows)
                .min(self.source.row_count() - 1),
            column: cursor
                .column
                .saturating_add_signed(columns)
                .min(self.source.column_count() - 1),
        };
        if extend {
            self.extend_to(cell, cx);
        } else {
            self.apply_selection(Selection::cell(cell), cx);
        }
        self.reveal(cell);
    }

    fn page_rows(&self, cx: &App) -> isize {
        let below = self.bounds.size.height - size::grid_header(cx);
        (below / size::grid_row(cx)).max(1.) as isize
    }

    fn activate(&mut self, cx: &mut Context<Self>) {
        if let Some(cell) = self.cursor() {
            cx.emit(DataTableEvent::Activated(cell));
        }
    }

    pub(super) fn open_cell_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(build), Some(cell)) = (self.cell_menu.clone(), self.cursor()) else {
            return;
        };
        window.defer(cx, move |window, cx| {
            let menu = build(cell, Menu::new(), window, cx);
            window.show_menu(menu, position, cx);
        });
    }

    pub(super) fn open_header_menu(
        &mut self,
        column: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(build) = self.header_menu.clone() else {
            return;
        };
        window.defer(cx, move |window, cx| {
            let menu = build(column, Menu::new(), window, cx);
            window.show_menu(menu, position, cx);
        });
    }

    pub(super) fn fit_column(&mut self, column: usize, window: &Window, cx: &mut Context<Self>) {
        let width = widths::column_width(&self.source, column, cx, window);
        self.manual.remove(&column);
        self.set_column_width(column, width, cx);
        cx.emit(DataTableEvent::ColumnResized { column, width });
    }

    fn drag_column(
        &mut self,
        event: &DragMoveEvent<ColumnDrag>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drag = event.drag(cx).clone();
        if drag.table != cx.entity_id() {
            return;
        }
        let left = event.bounds.left() + self.row_number_width + self.column_left(drag.column)
            - self.horizontal.scrolled();
        self.resized = Some(drag.column);
        self.manual.insert(drag.column);
        self.set_column_width(drag.column, event.event.position.x - left, cx);
    }

    fn release(&mut self, cx: &mut Context<Self>) {
        self.dragging = false;
        if let Some(column) = self.resized.take()
            && let Some(width) = self.column_width(column)
        {
            cx.emit(DataTableEvent::ColumnResized { column, width });
        }
    }

    fn scroll_sideways(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(window.line_height());
        let sideways = if event.modifiers.shift && delta.x == px(0.) {
            delta.y
        } else {
            delta.x
        };
        if sideways.abs() > delta.y.abs() || event.modifiers.shift {
            cx.stop_propagation();
            if self
                .horizontal
                .scroll_to(self.horizontal.scrolled() - sideways)
            {
                cx.notify();
            }
        }
    }

    fn fill_width(&mut self) {
        let viewport = self.horizontal.viewport_width();
        let Some(last) = self.widths.len().checked_sub(1) else {
            return;
        };
        if !self.fill_last || viewport <= px(0.) || self.manual.contains(&last) {
            return;
        }
        let rest = viewport - self.column_left(last);
        self.widths[last] = rest.max(size::COLUMN_MIN_WIDTH);
    }

    fn measure_columns(&mut self, window: &Window, cx: &mut Context<Self>) {
        let typeface = (
            Theme::of(cx).grid_font(),
            size::grid_font(cx),
            widths::null_text(&self.source, cx),
        );
        if self.measured_as.as_ref() != Some(&typeface) {
            self.measured_as = Some(typeface);
            self.titles.clear();
            self.measure = true;
        }
        if let Some(cell) = self.fitted.take()
            && cell.row < self.source.row_count()
            && !self.manual.contains(&cell.column)
            && let Some(current) = self.widths.get_mut(cell.column)
        {
            let width = widths::cell_width(&self.source, cell.row, cell.column, cx, window);
            *current = (*current).max(width);
        }
        if !std::mem::take(&mut self.measure) {
            return;
        }
        let titles: Vec<SharedString> = (0..self.source.column_count())
            .map(|column| self.source.column(column).title)
            .collect();
        let measured =
            (0..titles.len()).map(|column| widths::column_width(&self.source, column, cx, window));
        if titles != self.titles || titles.is_empty() {
            self.widths = measured.collect();
            self.manual.clear();
            self.titles = titles;
        } else {
            for (column, width) in measured.enumerate() {
                if !self.manual.contains(&column) {
                    self.widths[column] = self.widths[column].max(width);
                }
            }
        }
        self.row_number_width = widths::row_number_width(&self.source, cx, window);
    }
}

impl<S: TableSource> Focusable for DataTable<S> {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl<S: TableSource> Render for DataTable<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.measure_columns(window, cx);
        self.fill_width();
        self.horizontal
            .set_content(self.column_left(self.widths.len()));
        if let Some(left) = self.restored_left.take() {
            self.horizontal.scroll_to(left);
        }
        let theme = Theme::of(cx).clone();
        let content = theme.surface(Surface::Content);
        let header = self.render_header(window, cx);
        let editing = self.editing.is_some();
        let table = cx.entity().downgrade();
        let empty = (self.source.row_count() == 0)
            .then(|| self.source.empty_message())
            .flatten();
        let overflows = self.horizontal.overflows();
        let refusal = self.render_refusal(cx);

        div()
            .id("data-table")
            .key_context(if editing {
                "DataTable CellEditing"
            } else {
                "DataTable"
            })
            .track_focus(&self.focus)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(content.background)
            .text_color(content.text)
            .font_family(theme.grid_font())
            .text_size(size::grid_font(cx))
            .line_height(size::grid_line(cx))
            .font_features(FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)])))
            .on_prepaint(move |bounds, window, cx| {
                let resized = table.update(cx, |table, _| {
                    let resized = table.fill_last && table.bounds.size.width != bounds.size.width;
                    table.bounds = bounds;
                    resized
                });
                if resized.unwrap_or(false) {
                    let table = table.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = table.update(cx, |_, cx| cx.notify());
                    });
                }
            })
            .on_action(cx.listener(|table, _: &CellUp, _, cx| table.step(-1, 0, false, cx)))
            .on_action(cx.listener(|table, _: &CellDown, _, cx| table.step(1, 0, false, cx)))
            .on_action(cx.listener(|table, _: &CellLeft, _, cx| table.step(0, -1, false, cx)))
            .on_action(cx.listener(|table, _: &CellRight, _, cx| table.step(0, 1, false, cx)))
            .on_action(cx.listener(|table, _: &ExtendUp, _, cx| table.step(-1, 0, true, cx)))
            .on_action(cx.listener(|table, _: &ExtendDown, _, cx| table.step(1, 0, true, cx)))
            .on_action(cx.listener(|table, _: &ExtendLeft, _, cx| table.step(0, -1, true, cx)))
            .on_action(cx.listener(|table, _: &ExtendRight, _, cx| table.step(0, 1, true, cx)))
            .on_action(cx.listener(|table, _: &RowStart, _, cx| {
                table.step(0, isize::MIN, false, cx);
            }))
            .on_action(cx.listener(|table, _: &RowEnd, _, cx| {
                table.step(0, isize::MAX, false, cx);
            }))
            .on_action(cx.listener(|table, _: &TableStart, _, cx| {
                table.step(isize::MIN, isize::MIN, false, cx);
            }))
            .on_action(cx.listener(|table, _: &TableEnd, _, cx| {
                table.step(isize::MAX, isize::MAX, false, cx);
            }))
            .on_action(cx.listener(|table, _: &PageUp, _, cx| {
                table.step(-table.page_rows(cx), 0, false, cx);
            }))
            .on_action(cx.listener(|table, _: &PageDown, _, cx| {
                table.step(table.page_rows(cx), 0, false, cx);
            }))
            .on_action(cx.listener(|table, _: &ActivateCell, _, cx| table.activate(cx)))
            .on_action(cx.listener(|table, _: &SelectEverything, _, cx| {
                let last = CellPosition {
                    row: usize::MAX,
                    column: usize::MAX,
                };
                let mut selection = Selection::cell(last);
                selection.anchor = CellPosition::default();
                table.apply_selection(selection, cx);
            }))
            .on_action(cx.listener(|table, _: &Copy, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(table.selected_text()));
            }))
            .on_drag_move(cx.listener(Self::drag_column))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|table, _, _, cx| table.release(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|table, _, _, cx| table.release(cx)),
            )
            .on_scroll(cx.listener(Self::scroll_sideways))
            .child(header)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "table-rows",
                            self.source.row_count(),
                            cx.processor(|table, range, window, cx| {
                                table.render_rows(range, window, cx)
                            }),
                        )
                        .track_scroll(&self.vertical)
                        .size_full(),
                    )
                    .when_some(empty, |this, message| {
                        this.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(theme.palette.hint)
                                .child(message),
                        )
                    })
                    .child(
                        div().absolute().inset_0().child(
                            scrollbar("table-vertical", &self.vertical, Axis::Vertical, cx)
                                .viewport_from_layout(),
                        ),
                    ),
            )
            .when(overflows, |this| {
                this.child(
                    div()
                        .relative()
                        .flex_none()
                        .h(size::SCROLLBAR)
                        .ml(self.row_number_width)
                        .child(
                            scrollbar("table-horizontal", &self.horizontal, Axis::Horizontal, cx)
                                .viewport_from_layout(),
                        ),
                )
            })
            .children(refusal)
    }
}
