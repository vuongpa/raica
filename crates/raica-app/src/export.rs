mod form;
mod rerun;

use std::path::{Path, PathBuf};

use gpui::{App, Window};
use raica_domain::{ResultSet, to_csv, to_json, to_markdown, to_tsv};
use raica_ui::{Toast, WindowExt as _};

use crate::i18n::{Strings, tr};

pub use raica_domain::TextFormat as Format;
pub use rerun::Rerun;

fn extension(format: Format) -> &'static str {
    match format {
        Format::Csv => "csv",
        Format::Tsv => "tsv",
        Format::Json => "json",
        Format::Markdown => "md",
    }
}

fn render(format: Format, result: &ResultSet) -> String {
    match format {
        Format::Csv => to_csv(result),
        Format::Tsv => to_tsv(result),
        Format::Json => to_json(result),
        Format::Markdown => to_markdown(result),
    }
}

fn home_directory() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

pub fn default_directory() -> PathBuf {
    let home = home_directory();
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Folder {
    Downloads,
    Documents,
    Desktop,
    Home,
}

fn write(
    result: ResultSet,
    format: Format,
    path: PathBuf,
    unsaved: usize,
    window: &mut Window,
    cx: &mut App,
) {
    let rows = result.rows.len();
    let target = path.clone();
    let saved = cx
        .background_executor()
        .spawn(async move { std::fs::write(&target, render(format, &result)) });
    window
        .spawn(cx, async move |cx| {
            let outcome = saved.await;
            cx.update(|window, cx| {
                let note = match outcome {
                    Ok(()) => {
                        let done = tr(cx).exported(rows as u64, &path.display().to_string());
                        if unsaved == 0 {
                            Toast::success(done)
                        } else {
                            let left = tr(cx).export_unsaved(unsaved as u64);
                            Toast::warning(format!("{done}. {left}"))
                        }
                    }
                    Err(error) => Toast::error(
                        tr(cx).export_failed(&path.display().to_string(), &error.to_string()),
                    ),
                };
                window.toast(note, cx);
            })
            .ok();
        })
        .detach();
}

fn folder_shortcuts() -> Vec<(Folder, PathBuf)> {
    let home = home_directory();
    [
        (Folder::Downloads, home.join("Downloads")),
        (Folder::Documents, home.join("Documents")),
        (Folder::Desktop, home.join("Desktop")),
        (Folder::Home, home),
    ]
    .into_iter()
    .filter(|(_, path)| path.is_dir())
    .collect()
}

fn moved_to(path: &str, directory: &Path, fallback: &str) -> String {
    let name = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !path.ends_with('/') && !name.is_empty())
        .unwrap_or(fallback);
    directory.join(name).display().to_string()
}

fn every_note(strings: &dyn Strings, unsaved: usize) -> String {
    let scope = strings.export_rerun().to_string();
    if unsaved == 0 {
        scope
    } else {
        format!("{scope}\n{}", strings.export_unsaved(unsaved as u64))
    }
}

fn scope_note(strings: &dyn Strings, rows: usize, truncated: bool, unsaved: usize) -> String {
    let scope = if truncated {
        strings.export_partial(rows as u64)
    } else {
        strings.export_all(rows as u64)
    };
    if unsaved == 0 {
        scope
    } else {
        format!("{scope}\n{}", strings.export_unsaved(unsaved as u64))
    }
}

pub fn save_value(text: String, name: String, window: &mut Window, cx: &mut App) {
    let title = tr(cx).save_value_title().to_string();
    choose_path(title, name, window, cx, move |path, window, cx| {
        write_value(text.clone(), path, window, cx)
    });
}

pub fn choose_path(
    title: String,
    name: String,
    window: &mut Window,
    cx: &mut App,
    on_path: impl Fn(PathBuf, &mut Window, &mut App) + 'static,
) {
    let directory = default_directory();
    let fallback = directory.join(&name).display().to_string();
    let chosen = cx.prompt_for_new_path(&directory, Some(&name));
    window
        .spawn(cx, async move |cx| {
            let outcome = chosen.await;
            cx.update(|window, cx| match outcome {
                Ok(Ok(Some(path))) => on_path(path, window, cx),
                Ok(Ok(None)) => {}
                _ => form::open(
                    title,
                    String::new(),
                    None,
                    fallback,
                    name,
                    window,
                    cx,
                    move |path, _, window, cx| on_path(PathBuf::from(path), window, cx),
                ),
            })
            .ok();
        })
        .detach();
}

fn write_value(text: String, path: PathBuf, window: &mut Window, cx: &mut App) {
    let target = path.clone();
    let saved = cx
        .background_executor()
        .spawn(async move { std::fs::write(&target, text) });
    window
        .spawn(cx, async move |cx| {
            let outcome = saved.await;
            cx.update(|window, cx| {
                let shown = path.display().to_string();
                let note = match outcome {
                    Ok(()) => Toast::success(tr(cx).saved_to(&shown)),
                    Err(error) => Toast::error(tr(cx).export_failed(&shown, &error.to_string())),
                };
                window.toast(note, cx);
            })
            .ok();
        })
        .detach();
}

pub fn export(
    result: ResultSet,
    format: Format,
    stem: &str,
    unsaved: usize,
    rerun: Option<Rerun>,
    window: &mut Window,
    cx: &mut App,
) {
    let name = format!("{stem}.{}", extension(format));
    let directory = default_directory();
    let fallback = directory.join(&name).display().to_string();
    let rerun = rerun.filter(|_| result.truncated);
    if unsaved > 0 || rerun.is_some() {
        ask_path(result, format, fallback, name, unsaved, rerun, window, cx);
        return;
    }
    let chosen = cx.prompt_for_new_path(&directory, Some(&name));
    window
        .spawn(cx, async move |cx| {
            let outcome = chosen.await;
            cx.update(|window, cx| match outcome {
                Ok(Ok(Some(path))) => write(result, format, path, unsaved, window, cx),
                Ok(Ok(None)) => {}
                _ => ask_path(result, format, fallback, name, unsaved, None, window, cx),
            })
            .ok();
        })
        .detach();
}

#[allow(clippy::too_many_arguments)]
fn ask_path(
    result: ResultSet,
    format: Format,
    path: String,
    file_name: String,
    unsaved: usize,
    rerun: Option<Rerun>,
    window: &mut Window,
    cx: &mut App,
) {
    let strings = tr(cx);
    let title = strings.export_title(&extension(format).to_ascii_uppercase());
    let note = scope_note(strings, result.rows.len(), result.truncated, unsaved);
    let every = rerun.as_ref().map(|_| form::Every {
        fetched: strings.export_fetched(result.rows.len() as u64),
        note: every_note(strings, unsaved),
    });
    form::open(
        title,
        note,
        every,
        path,
        file_name,
        window,
        cx,
        move |path, every, window, cx| match (&rerun, every) {
            (Some(rerun), true) => {
                let rerun = rerun.clone();
                window.defer(cx, move |window, cx| {
                    rerun::confirm_and_run(rerun, format, PathBuf::from(path), window, cx)
                });
            }
            _ => write(
                result.clone(),
                format,
                PathBuf::from(path),
                unsaved,
                window,
                cx,
            ),
        },
    )
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use raica_domain::{Cell, Column, ColumnKind, Language, ResultSet};

    use super::{Format, extension, moved_to, render, scope_note};
    use crate::i18n::strings;

    #[test]
    fn markdown_lands_in_a_markdown_file() {
        let result = ResultSet {
            columns: vec![Column {
                name: "status".into(),
                type_name: String::new(),
                kind: ColumnKind::Text,
            }],
            rows: vec![vec![Cell::text("paid")]],
            truncated: false,
        };
        assert_eq!(extension(Format::Markdown), "md");
        assert_eq!(
            render(Format::Markdown, &result),
            "| status |\n| --- |\n| paid |\n"
        );
    }

    #[test]
    fn picking_a_folder_keeps_the_file_name() {
        let directory = Path::new("/srv/out");
        assert_eq!(
            moved_to("/home/a/users.csv", directory, "x.csv"),
            "/srv/out/users.csv"
        );
        assert_eq!(moved_to("/home/a/", directory, "x.csv"), "/srv/out/x.csv");
        assert_eq!(moved_to("", directory, "x.csv"), "/srv/out/x.csv");
    }

    #[test]
    fn says_when_only_the_loaded_rows_are_written() {
        let english = strings(Language::English);
        assert_eq!(scope_note(english, 5, false, 0), "Exports 5 rows");
        assert_eq!(
            scope_note(english, 1_500, true, 0),
            "Exports only the 1,500 rows loaded so far, more rows are not loaded"
        );
    }

    #[test]
    fn says_when_unsaved_changes_are_left_out() {
        let english = strings(Language::English);
        assert_eq!(
            scope_note(english, 5, false, 2),
            "Exports 5 rows\nNot included because they are not saved: 2 changes"
        );
    }
}
