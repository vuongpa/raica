use std::{collections::HashSet, ops::Range, time::Duration};

use chrono::Local;
use gpui::{
    AnyElement, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, uniform_list,
};
use raica_domain::{HistoryEntry, HistoryOutcome, UndoId};
use raica_ui::{
    Button, IconName, InputEvent, InputState, TextField, Tooltip,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::ConnectionHub,
    i18n::{Message, tr},
};

const LIMIT: usize = 500;
const PREVIEW_LINES: usize = 20;
const PREVIEW_CHARACTERS: usize = 1_200;

fn preview_of(statement: &str) -> String {
    let lines: Vec<&str> = statement.trim().lines().collect();
    let mut text: String = lines
        .iter()
        .take(PREVIEW_LINES)
        .copied()
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(PREVIEW_CHARACTERS)
        .collect();
    if text.len() < statement.trim().len() {
        text.push('…');
    }
    text
}

pub enum HistoryEvent {
    Open(HistoryEntry),
    Undo(UndoId),
}

pub struct HistoryPanel {
    hub: Entity<ConnectionHub>,
    entries: Vec<HistoryEntry>,
    undoable: HashSet<UndoId>,
    visible: Vec<usize>,
    filter: Entity<InputState>,
    message: Message,
    _subscription: Subscription,
}

impl EventEmitter<HistoryEvent> for HistoryPanel {}

impl HistoryPanel {
    pub fn new(hub: Entity<ConnectionHub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx).history_filter()));
        let subscription = cx.subscribe(&filter, |panel, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                panel.apply_filter(cx);
            }
        });
        let store = hub.read(cx).services().history.clone();
        let undo = hub.read(cx).services().undo.clone();
        let load = cx
            .background_executor()
            .spawn(async move { (store.recent(LIMIT), undo.undo_ids()) });
        cx.spawn(async move |this, cx| {
            let (loaded, undoable) = load.await;
            this.update(cx, |panel, cx| {
                match undoable {
                    Ok(ids) => panel.undoable = ids.into_iter().collect(),
                    Err(error) => eprintln!("Could not list undo data: {error}"),
                }
                match loaded {
                    Ok(entries) => {
                        panel.entries = entries;
                        panel.message = Message::text(|strings| strings.no_history());
                    }
                    Err(error) => panel.message = Message::error(error),
                }
                panel.apply_filter(cx);
            })
            .ok();
        })
        .detach();
        Self {
            hub,
            entries: Vec::new(),
            undoable: HashSet::new(),
            visible: Vec::new(),
            filter,
            message: Message::text(|strings| strings.loading()),
            _subscription: subscription,
        }
    }

    fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let needle = self.filter.read(cx).value().to_lowercase();
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.statement.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .collect();
        cx.notify();
    }

    fn row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let entry = &self.entries[index];
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let connection = self
            .hub
            .read(cx)
            .profile(entry.connection)
            .map(|profile| {
                let environment = profile.environment.label().to_uppercase();
                format!("{environment} {}", profile.name)
            })
            .unwrap_or_else(|| strings.deleted_connection().into());
        let when = entry
            .executed_at
            .with_timezone(&Local)
            .format(&format!("{} (UTC%:z)", strings.date_time_format()))
            .to_string();
        let statement: String = entry
            .statement
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(160)
            .collect();
        let outcome = entry.outcome();
        let elapsed = strings.duration(Duration::from_millis(entry.elapsed_ms));
        let mut meta = format!("{when} · {connection} · {elapsed}");
        let mark = match outcome {
            HistoryOutcome::Succeeded => None,
            HistoryOutcome::Cancelled => Some(strings.history_cancelled()),
            HistoryOutcome::RolledBack => Some(strings.history_rolled_back()),
            HistoryOutcome::Failed => Some(strings.history_failed()),
        };
        if entry.from_ai {
            meta = format!("{meta} · {}", strings.history_from_ai());
        }
        if let Some(mark) = mark {
            meta = format!("{meta} · {mark}");
        }
        let meta_color = if outcome == HistoryOutcome::Failed {
            theme.ink(Tone::Danger)
        } else {
            theme.palette.hint
        };
        let full = SharedString::from(preview_of(&entry.statement));
        let undo = entry
            .undo
            .filter(|id| self.undoable.contains(id))
            .filter(|_| self.hub.read(cx).profile(entry.connection).is_some())
            .map(|id| {
                Button::new(("history-undo", index))
                    .label(strings.undo_button())
                    .compact()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(HistoryEvent::Undo(id));
                    }))
            });
        let entry = entry.clone();
        div()
            .id(("history", index))
            .flex()
            .items_center()
            .gap(size::GAP)
            .w_full()
            .h(size::row(cx) * 2. + size::GAP)
            .px(size::PADDING)
            .border_b_1()
            .border_color(theme.palette.grid_line)
            .cursor_pointer()
            .hover(|style| style.bg(theme.palette.cell_range))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .font_family(theme.code_font.clone())
                            .child(statement),
                    )
                    .child(div().truncate().text_color(meta_color).child(meta)),
            )
            .children(undo)
            .tooltip(Tooltip::text(full))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(HistoryEvent::Open(entry.clone()));
            }))
            .into_any_element()
    }
}

impl Render for HistoryPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.visible.len();
        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(size::GAP)
            .child(
                div().px(size::PADDING).pt(size::PADDING).child(
                    TextField::new(&self.filter)
                        .dense()
                        .prefix(IconName::Search)
                        .cleanable(),
                ),
            )
            .child(if count == 0 {
                div()
                    .flex_1()
                    .px(size::PADDING)
                    .child(self.message.render(cx))
                    .into_any_element()
            } else {
                uniform_list(
                    "history-list",
                    count,
                    cx.processor(|panel, range: Range<usize>, _, cx| {
                        range
                            .map(|position| panel.row(panel.visible[position], cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_1()
                .min_h_0()
                .into_any_element()
            })
    }
}
