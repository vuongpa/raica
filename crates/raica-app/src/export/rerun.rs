use std::{
    cell::Cell as Flag,
    fs::{self, File},
    io::{self, BufWriter},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use gpui::{App, Entity, IntoElement as _, ParentElement as _, Styled as _, Window, div};
use raica_domain::{Cell, Column, Environment, Error, Result, RowSink, TextWriter};
use raica_ui::{Button, Dialog, Spinner, Toast, WindowExt as _, theme::size};

use super::Format;
use crate::{
    connections::{ConnectionHub, SessionKey, Target},
    dialogs::{self, Confirmation},
    i18n::tr,
};

const REDRAW: Duration = Duration::from_millis(200);

type Stop = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct Rerun {
    pub hub: Entity<ConnectionHub>,
    pub key: SessionKey,
    pub database: String,
    pub statement: String,
    pub target: Target,
}

struct FileSink {
    writer: Option<TextWriter<BufWriter<File>>>,
    written: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
}

fn storage(error: io::Error) -> Error {
    Error::Storage(error.to_string())
}

impl RowSink for FileSink {
    fn row(&mut self, columns: &[Column], cells: Vec<Cell>) -> Result<()> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        if let Some(writer) = &mut self.writer {
            writer.row(columns, &cells).map_err(storage)?;
            self.written.fetch_add(1, Ordering::SeqCst);
        }
        Ok(())
    }

    fn finish(&mut self, columns: &[Column]) -> Result<()> {
        match self.writer.take() {
            Some(writer) => writer.finish(columns).map(drop).map_err(storage),
            None => Ok(()),
        }
    }
}

fn partial(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".raica-part");
    PathBuf::from(name)
}

pub fn confirm_and_run(
    rerun: Rerun,
    format: Format,
    path: PathBuf,
    window: &mut Window,
    cx: &mut App,
) {
    if rerun.target.environment != Environment::Prod {
        return run(rerun, format, path, window, cx);
    }
    let strings = tr(cx);
    let environment = rerun.target.environment.label().to_uppercase();
    dialogs::confirm(
        Confirmation {
            title: strings.export_prod_title(&environment).into(),
            message: strings.export_prod_message().into(),
            statements: vec![rerun.statement.clone()],
            ok_text: strings.export_run().into(),
            danger: false,
            target: Some(rerun.target.clone()),
        },
        window,
        cx,
        move |window, cx| {
            let (rerun, path) = (rerun.clone(), path.clone());
            window.defer(cx, move |window, cx| run(rerun, format, path, window, cx));
        },
    );
}

fn run(rerun: Rerun, format: Format, path: PathBuf, window: &mut Window, cx: &mut App) {
    let shown = path.display().to_string();
    let part = partial(&path);
    let file = match File::create(&part) {
        Ok(file) => file,
        Err(error) => {
            let note = tr(cx).export_failed(&shown, &error.to_string());
            return window.toast(Toast::error(note), cx);
        }
    };
    let written = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let sink = FileSink {
        writer: Some(TextWriter::new(BufWriter::new(file), format)),
        written: written.clone(),
        stop: stop.clone(),
    };
    let key = rerun.key.clone();
    let session = rerun.hub.update(cx, |hub, cx| hub.session(&key, cx));
    let open = Rc::new(Flag::new(true));
    progress(&rerun, &shown, &written, &stop, &open, window, cx);
    window
        .spawn(cx, async move |cx| {
            let (database, statement) = (rerun.database, rerun.statement);
            let outcome = async {
                let session = session.await?;
                cx.background_executor()
                    .spawn(async move {
                        session
                            .stream(Some(&database), &statement, Box::new(sink))
                            .await
                    })
                    .await?;
                fs::rename(&part, &path).map_err(storage)
            }
            .await;
            if outcome.is_err() {
                let _ = fs::remove_file(&part);
            }
            cx.update(|window, cx| {
                if open.replace(false) {
                    window.close_dialog(cx);
                }
                let strings = tr(cx);
                let note = match outcome {
                    Ok(()) => {
                        Toast::success(strings.exported(written.load(Ordering::SeqCst), &shown))
                    }
                    Err(Error::Cancelled) => Toast::warning(strings.export_cancelled()),
                    Err(error) => {
                        Toast::error(strings.export_failed(&shown, &strings.error(&error)))
                    }
                };
                window.toast(note, cx);
            })
            .ok();
        })
        .detach();
}

fn progress(
    rerun: &Rerun,
    path: &str,
    written: &Arc<AtomicU64>,
    stop: &Arc<AtomicBool>,
    open: &Rc<Flag<bool>>,
    window: &mut Window,
    cx: &mut App,
) {
    let path = path.to_string();
    let cancel: Stop = {
        let (hub, key) = (rerun.hub.clone(), rerun.key.clone());
        let (stop, open) = (stop.clone(), open.clone());
        Rc::new(move |_, cx| {
            open.set(false);
            stop.store(true, Ordering::SeqCst);
            hub.update(cx, |hub, cx| match hub.opened(&key) {
                Some(session) => cx
                    .background_executor()
                    .spawn(async move { session.cancel().await.ok() })
                    .detach(),
                None => hub.cancel_connecting(&key, cx),
            });
        })
    };
    let rows = written.clone();
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let cancel = cancel.clone();
        let pressed = cancel.clone();
        dialog
            .title(strings.exporting_title())
            .width(size::dialog_width(cx))
            .on_cancel(move |window, cx| cancel(window, cx))
            .child(div().truncate().child(path.clone()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(size::GAP)
                    .child(Spinner::new())
                    .child(strings.rows_written(rows.load(Ordering::SeqCst))),
            )
            .footer(
                Button::new("export-stop")
                    .label(strings.cancel())
                    .on_click(move |_, window, cx| {
                        pressed(window, cx);
                        window.close_dialog(cx);
                    })
                    .into_any_element(),
            )
    });
    let watching = open.clone();
    window
        .spawn(cx, async move |cx| {
            while watching.get() {
                cx.background_executor().timer(REDRAW).await;
                if cx.update(|window, _| window.refresh()).is_err() {
                    break;
                }
            }
        })
        .detach();
}
