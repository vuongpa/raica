use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{App, AsyncWindowContext, IntoElement, ParentElement as _, Styled as _, Window, div};
use raica_domain::{Engine, Outcome, Result, RunReport, SafeRun, Verdict, sql::hazards};
use raica_ui::{
    Button, Dialog, Toast, WindowExt as _,
    theme::{Theme, Tone, size},
};

use crate::{
    connections::Target,
    dialogs::{preview, target_line},
    i18n::{Message, Strings, tr},
};

const REDRAW: Duration = Duration::from_millis(500);
const BLOCKED_SHOWN: usize = 3;

struct Pending {
    target: Target,
    engine: Engine,
    statements: Vec<String>,
    run: Arc<dyn SafeRun>,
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
    } else if affected(report) == 0 {
        vec![strings.no_rows_changed().to_string()]
    } else {
        vec![strings.counts_not_reported().to_string()]
    }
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
        .flat_map(|statement| hazards(statement, pending.engine))
        .map(|hazard| strings.hazard(&hazard))
        .collect();
    let uncounted: Vec<String> = report
        .uncounted
        .iter()
        .map(|uncounted| strings.uncounted(uncounted))
        .collect();
    let blocked = pending.run.waiting();
    let waiting = (!blocked.is_empty()).then(|| {
        std::iter::once(strings.sessions_waiting(blocked.len() as u64))
            .chain(blocked.iter().take(BLOCKED_SHOWN).cloned())
            .collect()
    });
    let left = report.hold.saturating_sub(pending.opened.elapsed());
    let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
    div()
        .flex()
        .flex_col()
        .gap(size::GAP)
        .child(target_line(&pending.target))
        .child(preview(&pending.statements, cx))
        .children((!dangers.is_empty()).then(|| lines(dangers, Some(Tone::Danger))))
        .child(lines(counts(report, strings), None))
        .children((!uncounted.is_empty()).then(|| lines(uncounted, Some(Tone::Warning))))
        .children(waiting.map(|waiting| lines(waiting, Some(Tone::Danger))))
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
            .width(size::DIALOG_WIDTH * 1.2)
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

pub async fn decide(
    target: Target,
    engine: Engine,
    statements: Vec<String>,
    run: Arc<dyn SafeRun>,
    cx: &mut AsyncWindowContext,
) -> Result<Verdict> {
    let pending = Rc::new(Pending {
        target,
        engine,
        statements,
        run: run.clone(),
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
    verdict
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
