use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

use gpui::{Context, Window};
use raica_domain::{
    Engine, Error, Execution, Failure, Outcome, Refusal, Result,
    sql::{error_in_explained, explain_of, plan_of},
};

use super::{DEFAULT_FETCH, Running, SqlTab, Then};
use crate::{
    i18n::{Message, tr},
    sql::{
        plan::{RunScope, Segment, plan},
        results::ResultTab,
        spot::spot,
    },
};

pub(super) fn as_plan(engine: Engine, mut execution: Execution) -> Result<Execution> {
    let Outcome::Rows(raw) = &execution.outcome else {
        return Ok(execution);
    };
    if let Some(tree) = plan_of(engine, raw) {
        execution.outcome = Outcome::Rows(tree);
    }
    Ok(execution)
}

impl SqlTab {
    pub fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            self.notice = Some(Message::text(|strings| strings.previous_still_running()));
            return cx.notify();
        }
        self.editor.update(cx, |editor, cx| {
            editor.dismiss_completion(cx);
        });
        let engine = self.engine(cx);
        let segments: Vec<Segment> = {
            let state = self.editor.read(cx).state().read(cx);
            plan(
                &state.value(),
                engine,
                state.selected_range(),
                state.cursor(),
                RunScope::Current,
            )
            .into_iter()
            .take(1)
            .collect()
        };
        self.with_values(segments, Then::Explain, window, cx);
    }

    pub(super) fn explain_segment(
        &mut self,
        segments: Vec<Segment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            return;
        }
        let engine = self.engine(cx);
        let Some((segment, statement)) = segments.into_iter().next().and_then(|segment| {
            let statement = explain_of(&segment.text, engine)?;
            Some((segment, statement))
        }) else {
            self.notice = Some(Message::text(|strings| strings.nothing_to_explain()));
            return cx.notify();
        };
        if self.hub.read(cx).profile(self.connection).is_none() {
            self.notice = Some(Message::error(Error::Refused(Refusal::UnknownConnection)));
            return cx.notify();
        }
        let key = self.key(cx);
        let session = self.hub.update(cx, |hub, cx| hub.session(&key, cx));
        let database = self.database.clone();
        self.notice = None;
        self.show_results = true;
        self.editor
            .update(cx, |editor, cx| editor.set_error(None, None, cx));
        let task = cx.spawn_in(window, async move |this, cx| {
            let started = Instant::now();
            let result = match session.await {
                Ok(session) => {
                    this.update(cx, |tab, _| {
                        if let Some(running) = &mut tab.running {
                            running.session = Some(session.clone());
                        }
                    })
                    .ok();
                    let text = statement.clone();
                    cx.background_executor()
                        .spawn(async move {
                            session
                                .execute_reporting(
                                    Some(&database),
                                    &text,
                                    DEFAULT_FETCH as usize,
                                    false,
                                )
                                .await
                        })
                        .await
                        .and_then(|execution| Ok(as_plan(engine, execution)?))
                }
                Err(error) => Err(error.into()),
            };
            this.update_in(cx, |tab, window, cx| {
                tab.running = None;
                tab.planned(segment, statement, started.elapsed(), result, window, cx);
            })
            .ok();
        });
        let ticker = self.ticker(cx);
        self.running = Some(Running {
            started: Instant::now(),
            _ticker: ticker,
            session: None,
            cancelled: Arc::new(AtomicBool::new(false)),
            _task: task,
        });
        cx.notify();
    }

    fn planned(
        &mut self,
        segment: Segment,
        statement: String,
        waited: Duration,
        result: std::result::Result<Execution, Failure>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let engine = self.engine(cx);
        let elapsed = result
            .as_ref()
            .map_or(waited, |execution| execution.elapsed);
        let error = result
            .as_ref()
            .err()
            .map(|failure| failure.error.to_string());
        self.record(statement.clone(), elapsed, error, None, cx);
        let (result, messages) = match result {
            Ok(mut execution) => {
                let messages = std::mem::take(&mut execution.messages);
                (Ok(execution), messages)
            }
            Err(failure) => (
                Err(error_in_explained(failure.error, engine)),
                failure.messages,
            ),
        };
        if let Err(failure) = &result
            && let Some(spot) = spot(&self.content(cx), engine, &segment, failure)
        {
            self.editor.update(cx, |editor, cx| {
                editor.set_error(Some(spot.line), spot.underline, cx)
            });
        }
        let (grid, events) = self.make_grid(&statement, &result, window, cx);
        let slot = self
            .results
            .get(self.shown)
            .filter(|shown| shown.plan && !shown.pinned)
            .map(|shown| shown.id);
        self.produced += 1;
        let tab = ResultTab {
            id: self.produced,
            title: Some(tr(cx).plan_title().into()),
            statement,
            origin: (self.connection, self.database.clone()),
            limit: DEFAULT_FETCH as usize,
            pinned: false,
            plan: true,
            execution: result,
            messages,
            grid,
            filter: None,
            applied: String::new(),
            sort: Vec::new(),
            repeated: None,
            _events: events,
        };
        self.place(tab, slot, cx);
    }
}
