use std::ops::Range;

use gpui::{Context, Window};
use raica_domain::{
    QueryLanguage,
    sql::{format_sql, position_after_formatting},
};
use raica_ui::theme::settings;

use super::SqlTab;
use crate::i18n::Message;

impl SqlTab {
    pub(super) fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.engine(cx).capabilities().language != QueryLanguage::Sql {
            return;
        }
        let state = self.editor.read(cx).state().read(cx);
        let text = state.value().to_string();
        let selection = state.selected_range();
        let cursor = state.cursor();
        let whole = selection.is_empty();
        let within = if whole {
            0..text.len()
        } else {
            selection.clone()
        };
        let case = settings(cx).editor.keyword_case;
        let Some(formatted) = format_sql(&text, self.engine(cx).dialect(), within, case) else {
            self.notice = Some(Message::text(|strings| strings.format_refused()));
            return cx.notify();
        };
        if formatted == text {
            return;
        }
        let selected = if whole {
            let cursor = position_after_formatting(&text, &formatted, cursor);
            cursor..cursor
        } else {
            selection.start..selection.end + formatted.len() - text.len()
        };
        let (range, insert) = changed(&text, &formatted);
        self.editor.update(cx, |editor, cx| {
            editor.rewrite(range, insert, selected, window, cx)
        });
    }
}

fn changed(before: &str, after: &str) -> (Range<usize>, String) {
    let start: usize = before
        .chars()
        .zip(after.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let end: usize = before[start..]
        .chars()
        .rev()
        .zip(after[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    (
        start..before.len() - end,
        after[start..after.len() - end].to_string(),
    )
}
