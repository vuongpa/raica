use std::ops::Range;

use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Styled, Window, div, prelude::FluentBuilder as _,
};

use super::{
    selection::{CellPosition, Selection},
    source::{RowMark, TableSource},
    view::{DataTable, DataTableEvent},
    widths::{display_text, null_text},
};
use crate::{
    icon::{Icon, IconName},
    theme::{Surface, Theme, size},
};
use raica_domain::GridLines;

impl<S: TableSource> DataTable<S> {
    pub(super) fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme = Theme::of(cx).clone();
        let columns = self.visible_columns(window);
        let rows = self.source.row_count();
        if rows > 0 && range.end >= rows && self.reached != rows {
            self.reached = rows;
            cx.emit(DataTableEvent::ReachedEnd);
        }
        range
            .map(|row| self.render_row(row, columns.clone(), &theme, cx))
            .collect()
    }

    fn render_row(
        &self,
        row: usize,
        columns: Range<usize>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = theme.surface(Surface::Header);
        let selected_row = self.selection.rows().contains(&row);
        let cells: Vec<AnyElement> = columns
            .map(|column| self.render_cell(CellPosition { row, column }, theme, cx))
            .collect();
        div()
            .id(("table-row", row))
            .flex()
            .w_full()
            .h(size::grid_row(cx))
            .whitespace_nowrap()
            .child(
                div()
                    .id(("row-number", row))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_end()
                    .w(self.row_number_width)
                    .h_full()
                    .px(size::CELL_PADDING)
                    .bg(header.background)
                    .border_l_1()
                    .border_r_1()
                    .when(theme.settings.grid.lines != GridLines::None, |this| {
                        this.border_b_1()
                    })
                    .border_color(header.border)
                    .text_color(header.text)
                    .when(selected_row, |this| this.bg(theme.palette.cell_range))
                    .child(self.source.row_label(row))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                            table.focus.focus(window, cx);
                            window.prevent_default();
                            table.press_row(row, event.modifiers.shift, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            table.focus.focus(window, cx);
                            if !table.selection.rows().contains(&row) {
                                table.press_row(row, false, cx);
                            }
                            table.open_cell_menu(event.position, window, cx);
                        }),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .children(cells),
            )
            .into_any_element()
    }

    fn press_row(&mut self, row: usize, extend: bool, cx: &mut Context<Self>) {
        let cell = CellPosition {
            row,
            column: self.selection.cursor.column,
        };
        let mut selection = if extend {
            self.selection
        } else {
            Selection::cell(cell)
        };
        selection.cursor = cell;
        selection.whole_rows = true;
        self.apply_selection(selection, cx);
    }

    fn render_cell(
        &self,
        position: CellPosition,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let CellPosition { row, column } = position;
        let cell = self.source.cell(row, column);
        let mark = self.source.row_mark(row);
        let numeric = self.source.column(column).numeric;
        let current = self.selection.cursor == position;
        let selected = self
            .selection
            .contains(position, self.source.column_count());
        let palette = &theme.palette;
        let background = if current {
            Some(palette.current_cell)
        } else if selected {
            Some(palette.cell_range)
        } else if mark == RowMark::Deleted {
            Some(palette.row_deleted)
        } else if mark == RowMark::Inserted {
            Some(palette.row_inserted)
        } else if cell.edited {
            Some(palette.cell_edited)
        } else if row % 2 == 1 && theme.settings.grid.stripes {
            Some(palette.stripe)
        } else {
            None
        };
        let null = cell.text.is_none();
        let link = cell.link && !null;
        let text = cell
            .text
            .map_or_else(|| null_text(&self.source, cx), |text| display_text(&text));
        let left = self.column_left(column) - self.horizontal.scrolled();
        let editor = self
            .editing
            .as_ref()
            .filter(|editing| editing.cell == position)
            .map(|editing| self.render_editor(editing, cx));

        let link_icon = link.then(|| {
            div()
                .id("cell-link")
                .flex_none()
                .cursor_pointer()
                .child(
                    Icon::new(IconName::Link)
                        .sized(size::grid_small_icon(cx))
                        .color(theme.palette.accent),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |table, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.prevent_default();
                        table.focus.focus(window, cx);
                        table.apply_selection(Selection::cell(position), cx);
                        cx.emit(DataTableEvent::LinkClicked(position));
                    }),
                )
                .into_any_element()
        });
        let tag = cell.tag.filter(|_| !null).map(|tag| {
            div()
                .flex_none()
                .text_size(size::grid_small_font(cx))
                .text_color(palette.hint)
                .child(tag)
                .into_any_element()
        });
        let has_icon = link_icon.is_some();
        let mut leading: Vec<AnyElement> = Vec::new();
        let mut trailing: Vec<AnyElement> = Vec::new();
        if numeric {
            if let Some(icon) = link_icon {
                leading.push(icon);
            }
            leading.extend(tag);
            if has_icon {
                leading.push(div().flex_1().into_any_element());
            }
        } else {
            if has_icon {
                trailing.push(div().flex_1().into_any_element());
            }
            trailing.extend(tag);
            if let Some(icon) = link_icon {
                trailing.push(icon);
            }
        }

        div()
            .id(("table-cell", column))
            .absolute()
            .top_0()
            .left(left)
            .w(self.widths[column])
            .h_full()
            .flex()
            .items_center()
            .px(size::CELL_PADDING)
            .overflow_hidden()
            .when(theme.settings.grid.lines == GridLines::Both, |this| {
                this.border_r_1()
            })
            .when(theme.settings.grid.lines != GridLines::None, |this| {
                this.border_b_1()
            })
            .border_color(palette.grid_line)
            .when_some(background, |this, background| this.bg(background))
            .when(numeric, |this| this.justify_end())
            .children(leading)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(null, |this| this.text_color(palette.null_text))
                    .when(mark == RowMark::Deleted, |this| {
                        this.text_color(palette.deleted_text).line_through()
                    })
                    .child(text),
            )
            .children(trailing)
            .when(current, |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_2()
                        .border_color(palette.current_border)
                        .rounded(theme.shape.radius),
                )
            })
            .children(editor)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                    table.focus.focus(window, cx);
                    window.prevent_default();
                    table.dragging = true;
                    if event.modifiers.shift {
                        table.extend_to(position, cx);
                    } else {
                        table.apply_selection(Selection::cell(position), cx);
                    }
                    if event.click_count == 2 {
                        table.dragging = false;
                        cx.emit(DataTableEvent::Activated(position));
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |table, event: &MouseMoveEvent, _, cx| {
                if table.dragging
                    && event.pressed_button == Some(MouseButton::Left)
                    && table.selection.cursor != position
                {
                    table.extend_to(position, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |table, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    table.focus.focus(window, cx);
                    let count = table.source.column_count();
                    if !table.selection.contains(position, count) {
                        table.apply_selection(Selection::cell(position), cx);
                    }
                    table.open_cell_menu(event.position, window, cx);
                }),
            )
            .into_any_element()
    }
}
