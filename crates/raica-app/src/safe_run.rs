use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use chrono::Utc;
use gpui::{
    AnyElement, App, AsyncWindowContext, IntoElement, ParentElement as _, Styled as _, Window, div,
};
use raica_domain::{
    Capture, ConnectionId, Engine, Error, Outcome, Refusal, Result, Reversibility, RowEffect,
    RunReport, SafeRun, ServerMessages, Skipped, UNDO_DAYS, Uncounted, UndoId, UndoRecord,
    UndoStore, Verdict, sql::hazards,
};
use raica_ui::{
    Button, Dialog, Toast, WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::Target,
    dialogs::{preview, target_line},
    i18n::{Message, Strings, tr},
    server_messages::server_messages,
};

const REDRAW: Duration = Duration::from_millis(500);
const BLOCKED_SHOWN: usize = 3;
const SKIPPED_SHOWN: usize = 5;
const SAMPLE_ROWS: usize = 3;
const SAMPLE_VALUES: usize = 6;

pub struct Journal {
    pub store: Arc<dyn UndoStore>,
    pub connection: ConnectionId,
    pub database: String,
    pub statement: String,
}

pub struct Decision {
    pub verdict: Result<Verdict>,
    pub undo: Option<UndoId>,
}

struct Pending {
    target: Target,
    engine: Engine,
    statements: Vec<String>,
    run: Arc<dyn SafeRun>,
    unsaved: Option<Error>,
    opened: Instant,
    open: Cell<bool>,
}

impl Pending {
    fn choose(&self, commit: bool) -> bool {
        let first = self.open.replace(false);
        if first {
            self.run.decide(commit);
        }
        first
    }
}

fn affected(report: &RunReport) -> u64 {
    report
        .executions
        .iter()
        .map(|execution| match execution.outcome {
            Outcome::Affected(rows) => rows,
            Outcome::Rows(_) => 0,
        })
        .sum()
}

fn counts(report: &RunReport, strings: &dyn Strings) -> Vec<String> {
    if !report.impacts.is_empty() {
        report
            .impacts
            .iter()
            .map(|impact| strings.rows_changed(&impact.table, impact.effect, impact.rows))
            .collect()
    } else if affected(report) == 0 && !report.uncounted.contains(&Uncounted::NotARowCount) {
        vec![strings.no_rows_changed().to_string()]
    } else {
        vec![strings.counts_not_reported().to_string()]
    }
}

pub fn left_alone(skipped: &[Skipped], strings: &dyn Strings) -> Vec<String> {
    let mut lines = vec![strings.undo_skipped(skipped.len() as u64)];
    lines.extend(
        skipped
            .iter()
            .take(SKIPPED_SHOWN)
            .map(|skipped| strings.skipped_row(&skipped.key, skipped.why)),
    );
    if skipped.len() > SKIPPED_SHOWN {
        lines.push(strings.more_rows((skipped.len() - SKIPPED_SHOWN) as u64));
    }
    lines
}

fn sample(capture: &Capture, backwards: bool, strings: &dyn Strings) -> Vec<String> {
    let mut lines: Vec<String> = capture
        .sample(SAMPLE_ROWS)
        .into_iter()
        .map(|row| {
            let mut values: Vec<String> = row
                .values
                .iter()
                .take(SAMPLE_VALUES)
                .map(|value| {
                    let column = &value.column;
                    match (&value.before, &value.after) {
                        (Some(before), Some(after)) if backwards => {
                            format!("{column}: {after} → {before}")
                        }
                        (Some(before), Some(after)) => format!("{column}: {before} → {after}"),
                        (before, after) => {
                            let only = before.as_ref().or(after.as_ref());
                            format!("{column}: {}", only.map_or("", String::as_str))
                        }
                    }
                })
                .collect();
            if row.values.len() > SAMPLE_VALUES {
                values.push("…".into());
            }
            let mark = match (row.effect, backwards) {
                (RowEffect::Inserted, false) | (RowEffect::Deleted, true) => "+ ",
                (RowEffect::Deleted, false) | (RowEffect::Inserted, true) => "- ",
                _ => "",
            };
            format!("{mark}{}   {}", row.key, values.join(" · "))
        })
        .collect();
    if capture.rows.len() > SAMPLE_ROWS {
        lines.push(strings.more_rows((capture.rows.len() - SAMPLE_ROWS) as u64));
    }
    lines
}

fn reversal(pending: &Pending, cx: &App) -> Option<AnyElement> {
    let strings = tr(cx);
    let theme = Theme::of(cx);
    let (notes, tone, rows) = match &pending.run.report().undo {
        Reversibility::Nothing => return None,
        Reversibility::Refused(reason) => (
            vec![strings.undo_refused(reason)],
            Some(Tone::Warning),
            Vec::new(),
        ),
        Reversibility::Ready(capture) => match &pending.unsaved {
            Some(error) => (
                vec![strings.undo_not_saved(error)],
                Some(Tone::Warning),
                Vec::new(),
            ),
            None => (
                vec![strings.undo_ready(UNDO_DAYS as u64)],
                None,
                sample(capture, false, strings),
            ),
        },
        Reversibility::Restores {
            restored, skipped, ..
        } => {
            let mut notes = vec![strings.undo_restores(restored.rows.len() as u64)];
            if !skipped.is_empty() {
                notes.extend(left_alone(skipped, strings));
            }
            let tone = (!skipped.is_empty()).then_some(Tone::Warning);
            (notes, tone, sample(restored, true, strings))
        }
    };
    let mut said = div().flex().flex_col();
    if let Some(tone) = tone {
        said = said.text_color(theme.ink(tone));
    }
    let mut block = div()
        .flex()
        .flex_col()
        .gap(size::GAP)
        .child(said.children(notes.into_iter().map(|note| div().child(note))));
    if !rows.is_empty() {
        block = block.child(
            div()
                .flex()
                .flex_col()
                .font_family(theme.code_font.clone())
                .children(rows.into_iter().map(|row| div().child(row))),
        );
    }
    Some(block.into_any_element())
}

fn waiting_lines(
    engine: Engine,
    blocked: &[String],
    strings: &dyn Strings,
) -> Option<(Vec<String>, Tone)> {
    let capabilities = engine.capabilities();
    if capabilities.on_a_server() && !capabilities.sessions {
        let unknown = strings.waiting_unknown(capabilities.name);
        return Some((vec![unknown], Tone::Warning));
    }
    (!blocked.is_empty()).then(|| {
        let lines = std::iter::once(strings.sessions_waiting(blocked.len() as u64))
            .chain(blocked.iter().take(BLOCKED_SHOWN).cloned())
            .collect();
        (lines, Tone::Danger)
    })
}

fn body(pending: &Pending, cx: &App) -> impl IntoElement + use<> {
    let strings = tr(cx);
    let theme = Theme::of(cx);
    let report = pending.run.report();
    let lines = |lines: Vec<String>, tone: Option<Tone>| {
        let mut block = div().flex().flex_col();
        if let Some(tone) = tone {
            block = block.text_color(theme.ink(tone));
        }
        block.children(lines.into_iter().map(|line| div().child(line)))
    };
    let dangers: Vec<String> = pending
        .statements
        .iter()
        .flat_map(|statement| hazards(statement, pending.engine.dialect()))
        .map(|hazard| strings.hazard(&hazard))
        .collect();
    let uncounted: Vec<String> = report
        .uncounted
        .iter()
        .map(|uncounted| strings.uncounted(uncounted))
        .collect();
    let waiting = waiting_lines(pending.engine, &pending.run.waiting(), strings);
    let left = report.hold.saturating_sub(pending.opened.elapsed());
    let statements = match &report.undo {
        Reversibility::Restores { statements, .. } => statements,
        _ => &pending.statements,
    };
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    let mut said = ServerMessages::default();
    for execution in &report.executions {
        said.append(execution.messages.clone());
    }
    div()
        .flex()
        .flex_col()
        .gap(size::GAP)
        .child(target_line(&pending.target))
        .child(preview(statements, cx))
        .children((!dangers.is_empty()).then(|| lines(dangers, Some(Tone::Danger))))
        .child(lines(counts(report, strings), None))
        .children((!uncounted.is_empty()).then(|| lines(uncounted, Some(Tone::Warning))))
        .children((!said.is_empty()).then(|| server_messages(&said, cx)))
        .children(reversal(pending, cx))
        .children(waiting.map(|(waiting, tone)| lines(waiting, Some(tone))))
        .child(lines(
            vec![strings.rolls_back_in(seconds)],
            Some(Tone::Warning),
        ))
}

fn open(pending: Rc<Pending>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let environment = pending.target.environment.label().to_uppercase();
        let button = |id: &'static str, label: &'static str, commit: bool| {
            let pending = pending.clone();
            Button::new(id).label(label).on_click(move |_, window, cx| {
                if pending.choose(commit) {
                    window.close_dialog(cx);
                }
            })
        };
        let entered = pending.clone();
        let escaped = pending.clone();
        dialog
            .title(strings.safe_run_title(&environment))
            .width(size::dialog_width(cx) * 1.2)
            .on_confirm(move |_, _| {
                entered.choose(false);
                true
            })
            .on_cancel(move |_, _| {
                escaped.choose(false);
            })
            .child(body(&pending, cx))
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(button("safe-run-commit", "Commit", true).danger())
                    .child(button("safe-run-rollback", "Rollback", false).primary()),
            )
    });
}

async fn keep(
    journal: Journal,
    capture: &Capture,
    cx: &mut AsyncWindowContext,
) -> Result<(Arc<dyn UndoStore>, UndoId)> {
    let record = UndoRecord {
        id: UndoId::new(),
        connection: journal.connection,
        database: journal.database,
        statement: journal.statement,
        saved_at: Utc::now(),
        capture: capture.clone(),
    };
    let store = journal.store;
    cx.background_executor()
        .spawn(async move { store.keep_undo(&record).map(|()| (store, record.id)) })
        .await
}

pub async fn decide(
    target: Target,
    engine: Engine,
    statements: Vec<String>,
    run: Arc<dyn SafeRun>,
    journal: Option<Journal>,
    cx: &mut AsyncWindowContext,
) -> Decision {
    let kept = match (journal, &run.report().undo) {
        (Some(journal), Reversibility::Ready(capture)) => Some(keep(journal, capture, cx).await),
        _ => None,
    };
    let pending = Rc::new(Pending {
        target,
        engine,
        statements,
        run: run.clone(),
        unsaved: kept.as_ref().and_then(|kept| kept.as_ref().err().cloned()),
        opened: Instant::now(),
        open: Cell::new(true),
    });
    let shown = pending.clone();
    if cx.update(|window, cx| open(shown, window, cx)).is_err() {
        pending.choose(false);
    }
    let watched = pending.clone();
    cx.spawn(async move |cx| {
        while watched.open.get() {
            cx.background_executor().timer(REDRAW).await;
            if cx.update(|window, _| window.refresh()).is_err() {
                break;
            }
        }
    })
    .detach();
    let verdict = cx
        .background_executor()
        .spawn(async move { run.verdict().await })
        .await;
    if pending.open.replace(false) {
        cx.update(|window, cx| window.close_dialog(cx)).ok();
    }
    let may_have_committed = matches!(
        verdict,
        Ok(Verdict::Committed) | Err(Error::Refused(Refusal::CommitUnknown))
    );
    let undo = match kept {
        Some(Ok((_, id))) if may_have_committed => Some(id),
        Some(Ok((store, id))) => {
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = store.forget_undo(id) {
                        eprintln!("Could not delete undo data: {error}");
                    }
                })
                .detach();
            None
        }
        _ => None,
    };
    Decision { verdict, undo }
}

fn outcome_text(verdict: Verdict, strings: &dyn Strings) -> &'static str {
    match verdict {
        Verdict::Committed => strings.safe_committed(),
        Verdict::RolledBack => strings.safe_rolled_back(),
        Verdict::Expired => strings.safe_expired(),
        Verdict::PartlyRolledBack => strings.safe_partly(),
    }
}

pub fn announce(verdict: Verdict, window: &mut Window, cx: &mut App) -> Message {
    let tone = match verdict {
        Verdict::Committed => Tone::Success,
        Verdict::RolledBack => Tone::Accent,
        Verdict::Expired => Tone::Warning,
        Verdict::PartlyRolledBack => Tone::Danger,
    };
    window.toast(Toast::new(tone, outcome_text(verdict, tr(cx))), cx);
    Message::new(move |strings| outcome_text(verdict, strings).to_string())
}

#[cfg(test)]
mod tests {
    use raica_domain::Language;

    use super::*;
    use crate::i18n::strings;

    #[test]
    fn a_safe_run_says_when_waiting_sessions_cannot_be_listed() {
        let english = strings(Language::English);
        for (engine, name) in [(Engine::Cockroach, "CockroachDB"), (Engine::Tidb, "TiDB")] {
            let (lines, tone) = waiting_lines(engine, &[], english).unwrap();
            assert_eq!(tone, Tone::Warning);
            assert!(lines[0].starts_with(name), "{lines:?}");
            assert!(lines[0].contains("cannot list"), "{lines:?}");
        }
        for engine in [
            Engine::Postgres,
            Engine::Mysql,
            Engine::Mariadb,
            Engine::Sqlite,
        ] {
            assert!(waiting_lines(engine, &[], english).is_none(), "{engine:?}");
        }
    }
}
