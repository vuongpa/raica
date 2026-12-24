use std::{sync::Arc, time::Duration};

use gpui::{App, AsyncWindowContext, Entity, Window};
use raica_domain::{
    Capture, Error, Refusal, Reversibility, SAFE_RUN_HOLD, UndoId, UndoRecord, UndoStore, Verdict,
    Work,
};
use raica_ui::{Toast, WindowExt as _, theme::Tone};

use crate::{
    connections::{ConnectionHub, HubEvent, Target},
    dialogs,
    i18n::{Message, tr},
    safe_run,
};

fn history_text(statement: &str) -> String {
    let words: Vec<&str> = statement.split_whitespace().collect();
    format!("-- Undo: {}", words.join(" "))
}

pub fn run(hub: Entity<ConnectionHub>, id: UndoId, window: &mut Window, cx: &mut App) {
    let preparing = Toast::new(Tone::Accent, tr(cx).undo_preparing());
    window.toast(preparing, cx);
    window
        .spawn(cx, async move |cx| {
            if let Err(problem) = restore(hub, id, cx).await {
                cx.update(|window, cx| {
                    let title = tr(cx).undo_failed();
                    dialogs::inform(title, vec![problem.render(cx)], window, cx);
                })
                .ok();
            }
        })
        .detach();
}

async fn restore(
    hub: Entity<ConnectionHub>,
    id: UndoId,
    cx: &mut AsyncWindowContext,
) -> Result<(), Message> {
    let Ok(store) = cx.update(|_, cx| hub.read(cx).services().undo.clone()) else {
        return Ok(());
    };
    let reading = store.clone();
    let record = cx
        .background_executor()
        .spawn(async move { reading.undo_record(id) })
        .await
        .map_err(Message::error)?
        .ok_or_else(|| Message::text(|strings| strings.undo_gone()))?;
    let Ok(found) = cx.update(|_, cx| {
        hub.update(cx, |hub, cx| {
            let profile = hub.profile(record.connection)?;
            let target = Target::from(profile);
            let engine = profile.engine;
            let key = hub.key(record.connection, &record.database);
            let session = hub.session(&key, cx);
            Some((target, engine, key, session))
        })
    }) else {
        return Ok(());
    };
    let (target, engine, key, session) =
        found.ok_or_else(|| Message::error(Error::Refused(Refusal::UnknownConnection)))?;
    let session = session.await.map_err(Message::error)?;
    let work = Work::Undo(Arc::new(record.capture.clone()));
    let database = record.database.clone();
    let run = cx
        .background_executor()
        .spawn(async move {
            session
                .safe_run(Some(&database), work, 0, SAFE_RUN_HOLD)
                .await
        })
        .await
        .map_err(Message::error)?;
    let Reversibility::Restores {
        restored, skipped, ..
    } = run.report().undo.clone()
    else {
        run.decide(false);
        return Err(Message::text(|strings| strings.undo_nothing()));
    };
    if restored.rows.is_empty() {
        run.decide(false);
        run.verdict().await.map_err(Message::error)?;
        cx.update(|window, cx| {
            let strings = tr(cx);
            let lines = safe_run::left_alone(&skipped, strings)
                .into_iter()
                .map(Into::into)
                .collect();
            dialogs::inform(strings.undo_nothing(), lines, window, cx);
        })
        .ok();
        return Ok(());
    }
    let elapsed = run
        .report()
        .executions
        .iter()
        .map(|execution| execution.elapsed)
        .sum::<Duration>()
        .as_millis() as u64;
    let verdict = safe_run::decide(target, engine, Vec::new(), run, None, cx)
        .await
        .verdict;
    let failure = match &verdict {
        Ok(Verdict::Committed) => None,
        Ok(_) => Some(Error::RolledBack.to_string()),
        Err(error) => Some(error.to_string()),
    };
    let statement = history_text(&record.statement);
    let connection = record.connection;
    let may_have_changed = matches!(
        verdict,
        Ok(Verdict::Committed) | Err(Error::Refused(Refusal::CommitUnknown))
    );
    cx.update(|_, cx| {
        hub.update(cx, |hub, cx| {
            hub.record(connection, statement, elapsed, failure, None, cx);
            if may_have_changed {
                cx.emit(HubEvent::RowsRestored(key));
            }
            cx.notify();
        })
    })
    .ok();
    let verdict = verdict.map_err(Message::error)?;
    if verdict == Verdict::Committed {
        cx.background_executor()
            .spawn(async move { keep_the_rest(store.as_ref(), record, &restored) })
            .await
            .map_err(Message::error)?;
    }
    cx.update(|window, cx| safe_run::announce(verdict, window, cx))
        .ok();
    Ok(())
}

fn keep_the_rest(
    store: &dyn UndoStore,
    record: UndoRecord,
    restored: &Capture,
) -> raica_domain::Result<()> {
    let id = record.id;
    match record.without(restored) {
        Some(rest) => store.keep_undo(&rest),
        None => store.forget_undo(id),
    }
}
