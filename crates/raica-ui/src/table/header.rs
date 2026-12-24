use gpui::{
    AnyElement, AppContext as _, Context, Empty, FontWeight, InteractiveElement, IntoElement,
    MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_base::ElementExt as _;

use super::{
    source::{SortDirection, TableSource},
    view::{ColumnDrag, DataTable, DataTableEvent},
};
use crate::{
    icon::{Icon, IconName},
    theme::{Surface, Theme, size},
};

impl<S: TableSource> DataTable<S> {
    pub(super) fn render_header(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(cx).clone();
        let style = theme.surface(Surface::Header);
        let table = cx.entity().downgrade();
        let owner = cx.entity_id();
        let columns: Vec<AnyElement> = self
            .visible_columns(window)
            .map(|index| {
                let column = self.source.column(index);
                let width = self.widths[index];
                let left = self.column_left(index) - self.horizontal.scrolled();
                div()
                    .id(("table-header", index))
                    .absolute()
                    .top_0()
                    .left(left)
                    .w(width)
                    .h(size::grid_header(cx))
                    .flex()
                    .items_center()
                    .gap(size::ICON_GAP)
                    .px(size::HEADER_PADDING)
                    .overflow_hidden()
                    .bg(style.background)
                    .border_r_1()
                    .border_b_1()
                    .border_color(style.border)
                    .children(
                        column
                            .icon
                            .map(|icon| Icon::new(icon).sized(size::grid_small_icon(cx))),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(column.title),
                    )
                    .when_some(column.detail, |this, detail| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(size::grid_small_font(cx))
                                .text_color(theme.palette.hint)
                                .child(detail),
                        )
                    })
                    .when_some(column.sort, |this, sort| {
                        let icon = match sort {
                            SortDirection::Ascending => IconName::ArrowUp,
                            SortDirection::Descending => IconName::ArrowDown,
                        };
                        let arrow = Icon::new(icon).sized(size::grid_small_icon(cx));
                        this.child(div().flex_1())
                            .child(arrow.color(theme.palette.accent))
                            .children(column.sort_rank.map(|rank| {
                                div()
                                    .flex_none()
                                    .text_size(size::grid_small_font(cx))
                                    .text_color(theme.palette.accent)
                                    .child(rank.to_string())
                            }))
                    })
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(DataTableEvent::HeaderClicked(index));
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |table, event: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.prevent_default();
                            table.open_header_menu(index, event.position, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .id(("column-handle", index))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right_0()
                            .w(size::COLUMN_HANDLE)
                            .occlude()
                            .cursor_col_resize()
                            .on_drag(
                                ColumnDrag {
                                    table: owner,
                                    column: index,
                                },
                                |_, _, _, cx| cx.new(|_| Empty),
                            )
                            .on_click(cx.listener(
                                move |table, event: &gpui::ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    if event.click_count() == 2 {
                                        table.fit_column(index, window, cx);
                                    }
                                },
                            )),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .flex()
            .flex_none()
            .w_full()
            .h(size::grid_header(cx))
            .whitespace_nowrap()
            .bg(style.background)
            .text_color(style.text)
            .child(
                div()
                    .flex_none()
                    .w(self.row_number_width)
                    .h_full()
                    .border_r_1()
                    .border_b_1()
                    .border_color(style.border),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .border_b_1()
                    .border_color(style.border)
                    .on_prepaint(move |bounds, _, cx| {
                        let _ = table.update(cx, |table, cx| {
                            if table.horizontal.set_viewport(bounds) {
                                cx.notify();
                            }
                        });
                    })
                    .children(columns),
            )
            .into_any_element()
    }
}
