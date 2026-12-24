use std::time::Duration;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement, IntoElement, MouseButton,
    ParentElement, SharedString, Styled, Subscription, Task, Window, anchored, deferred, div,
    point,
};
use gpui_base::input::{Escape, InputEvent, InputState};

use super::{
    selection::{CellPosition, Selection},
    source::TableSource,
    view::{DataTable, DataTableEvent},
};
use crate::{
    text_field::TextField,
    theme::{Theme, Tone, size},
};

const REFUSAL_LIFETIME: Duration = Duration::from_secs(4);
const REFUSAL_PRIORITY: usize = usize::MAX / 16;

pub(super) struct Editing {
    pub(super) cell: CellPosition,
    state: Entity<InputState>,
    _subscription: Subscription,
}

pub(super) struct Refusal {
    message: SharedString,
    _expiry: Task<()>,
}

impl<S: TableSource> DataTable<S> {
    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn begin_edit(
        &mut self,
        initial: Option<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cell) = self.cursor() else {
            return;
        };
        let value = initial.unwrap_or_else(|| {
            self.source
                .cell(cell.row, cell.column)
                .text
                .unwrap_or_default()
        });
        self.apply_selection(Selection::cell(cell), cx);
        self.reveal(cell);
        let state = cx.new(|cx| InputState::new(window, cx).default_value(value));
        let subscription =
            cx.subscribe_in(&state, window, |table, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    table.commit_edit(cx);
                    table.focus.focus(window, cx);
                }
                InputEvent::Blur => {
                    table.commit_edit(cx);
                }
                InputEvent::Change | InputEvent::Focus => {}
            });
        state.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        self.editing = Some(Editing {
            cell,
            state,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub fn commit_edit(&mut self, cx: &mut Context<Self>) -> Option<(CellPosition, SharedString)> {
        let editing = self.editing.take()?;
        let value = editing.state.read(cx).value();
        cx.emit(DataTableEvent::EditCommitted {
            cell: editing.cell,
            value: value.clone(),
        });
        cx.notify();
        Some((editing.cell, value))
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        self.focus.focus(window, cx);
        cx.emit(DataTableEvent::EditCancelled(editing.cell));
        cx.notify();
    }

    pub fn show_refusal(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        let expiry = cx.spawn(async move |table, cx| {
            cx.background_executor().timer(REFUSAL_LIFETIME).await;
            let _ = table.update(cx, |table, cx| {
                table.refusal = None;
                cx.notify();
            });
        });
        self.refusal = Some(Refusal {
            message: message.into(),
            _expiry: expiry,
        });
        cx.notify();
    }

    pub(super) fn render_editor(&self, editing: &Editing, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(cx);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .px(size::CELL_PADDING - size::BORDER)
            .bg(theme.palette.content_color)
            .border_1()
            .border_color(theme.palette.accent)
            .rounded(theme.shape.radius)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|table, _: &Escape, window, cx| {
                cx.stop_propagation();
                table.cancel_edit(window, cx);
            }))
            .child(TextField::new(&editing.state).bare().grid())
            .into_any_element()
    }

    pub(super) fn render_refusal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let refusal = self.refusal.as_ref()?;
        let cell = self.cursor()?;
        let theme = Theme::of(cx);
        let tone = theme.tone(Tone::Danger);
        let scrolled = self.vertical.0.borrow().base_handle.offset().y;
        let position = point(
            self.bounds.left() + self.row_number_width + self.column_left(cell.column)
                - self.horizontal.scrolled(),
            self.bounds.top()
                + size::grid_header(cx)
                + size::grid_row(cx) * (cell.row + 1)
                + scrolled,
        );
        Some(
            deferred(
                anchored()
                    .position(position)
                    .snap_to_window_with_margin(size::TAB_PADDING)
                    .child(
                        div()
                            .max_w(size::menu_max_width(cx))
                            .px(size::FIELD_PADDING)
                            .py(size::TIGHT_GAP)
                            .bg(tone.soft)
                            .border_1()
                            .border_color(tone.solid)
                            .rounded(theme.shape.radius)
                            .shadow(theme.shadows.menu.clone())
                            .text_color(tone.soft_text)
                            .font_family(theme.font.clone())
                            .text_size(size::font(cx))
                            .line_height(size::line(cx))
                            .child(refusal.message.clone()),
                    ),
            )
            .with_priority(REFUSAL_PRIORITY)
            .into_any_element(),
        )
    }
}
