use std::{path::PathBuf, rc::Rc};

use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{
    Cell, CsvFormat, CsvImport, CsvRecord, Error, ImportColumn, ImportRow, Result, RowsDone,
    TableRef, open_csv,
};
use raica_ui::{
    Button, Checkbox, Dialog, InputEvent, InputState, Segmented, Select, TextField, WindowExt as _,
    theme::{Surface, Theme, Tone, settings, size},
};

use crate::{
    connections::Target,
    dialogs::target_line,
    i18n::{Message, tr},
};

const PREVIEW_ROWS: usize = 20;
const DELIMITERS: [u8; 4] = *b",;\t|";

struct Source {
    first: Vec<String>,
    sample: Vec<String>,
}

struct ImportForm {
    target: Target,
    table: TableRef,
    columns: Vec<String>,
    path: Entity<InputState>,
    null: Entity<InputState>,
    delimiter: usize,
    header: bool,
    source: Option<Source>,
    mapping: Vec<Option<usize>>,
    rows: Vec<ImportRow>,
    problem: Option<Message>,
    _subscriptions: Vec<Subscription>,
}

fn read_source(path: &str, format: &CsvFormat) -> Result<Option<Source>> {
    let mut records = open_csv(PathBuf::from(path).as_path(), format.delimiter)?;
    let Some(first) = records.next().transpose()? else {
        return Ok(None);
    };
    let texts = |record: CsvRecord| -> Vec<String> {
        record.fields.into_iter().map(|field| field.text).collect()
    };
    let sample = if format.header {
        records.next().and_then(Result::ok).map(texts)
    } else {
        Some(texts(first.clone()))
    };
    Ok(Some(Source {
        first: texts(first),
        sample: sample.unwrap_or_default(),
    }))
}

fn mapped_by_name(header: &[String], columns: &[String]) -> Vec<Option<usize>> {
    let mut mapping = vec![None; header.len()];
    let rules: [fn(&str, &str) -> bool; 2] = [
        |name, column| name == column,
        |name, column| name.to_lowercase() == column.to_lowercase(),
    ];
    for matches in rules {
        for (source, name) in header.iter().enumerate() {
            if mapping[source].is_none() {
                mapping[source] = columns.iter().enumerate().position(|(target, column)| {
                    matches(name.trim(), column) && !mapping.contains(&Some(target))
                });
            }
        }
    }
    mapping
}

fn mapped_by_position(width: usize, columns: usize) -> Vec<Option<usize>> {
    (0..width)
        .map(|source| (source < columns).then_some(source))
        .collect()
}

impl ImportForm {
    fn format(&self, cx: &App) -> CsvFormat {
        CsvFormat {
            delimiter: DELIMITERS[self.delimiter],
            header: self.header,
            null: self.null.read(cx).value().to_string(),
        }
    }

    fn file(&self, cx: &App) -> String {
        self.path.read(cx).value().trim().to_string()
    }

    fn import(&self, cx: &App) -> Option<CsvImport> {
        let source = self.source.as_ref()?;
        let columns: Vec<ImportColumn> = self
            .mapping
            .iter()
            .enumerate()
            .filter_map(|(source, target)| {
                target.map(|target| ImportColumn {
                    source,
                    name: self.columns[target].clone(),
                })
            })
            .collect();
        (!columns.is_empty()).then(|| CsvImport {
            path: PathBuf::from(self.file(cx)),
            format: self.format(cx),
            table: self.table.clone(),
            columns,
            first: source.first.clone(),
            done: RowsDone::default(),
        })
    }

    fn ready(&self, cx: &App) -> Option<CsvImport> {
        self.import(cx).filter(|_| self.problem.is_none())
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        let path = self.file(cx);
        let before = self.source.take().map(|source| source.first);
        self.problem = None;
        if !path.is_empty() {
            match read_source(&path, &self.format(cx)) {
                Ok(Some(source)) => self.source = Some(source),
                Ok(None) => {
                    self.problem = Some(Message::text(|strings| strings.csv_empty()));
                }
                Err(error) => self.problem = Some(Message::error(error)),
            }
        }
        if let Some(source) = &self.source
            && (before.as_ref() != Some(&source.first) || self.mapping.len() != source.first.len())
        {
            self.mapping = if self.header {
                mapped_by_name(&source.first, &self.columns)
            } else {
                mapped_by_position(source.first.len(), self.columns.len())
            };
        }
        self.preview(cx);
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        self.rows.clear();
        if self.source.is_some() {
            self.problem = None;
            match self.import(cx) {
                Some(import) => {
                    let read = import.rows().and_then(|rows| {
                        for row in rows.take(PREVIEW_ROWS) {
                            self.rows.push(row?);
                        }
                        Ok::<_, Error>(())
                    });
                    if let Err(error) = read {
                        self.problem = Some(Message::error(error));
                    } else if self.rows.is_empty() {
                        self.problem = Some(Message::text(|strings| strings.csv_empty()));
                    }
                }
                None => {
                    self.problem = Some(Message::text(|strings| strings.csv_no_columns()));
                }
            }
        }
        cx.notify();
    }

    fn map(&mut self, source: usize, target: Option<usize>, cx: &mut Context<Self>) {
        if target.is_some() {
            for other in &mut self.mapping {
                if *other == target {
                    *other = None;
                }
            }
        }
        if let Some(mapped) = self.mapping.get_mut(source) {
            *mapped = target;
        }
        self.preview(cx);
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = chosen.await;
            this.update_in(cx, |form, window, cx| match outcome {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        let path = path.display().to_string();
                        form.path
                            .update(cx, |input, cx| input.set_value(path, window, cx));
                        form.reload(cx);
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    form.problem = Some(Message::text(|strings| strings.no_file_picker()));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let form = cx.entity();
        let browsed = form.clone();
        let delimited = form.clone();
        let headed = form.clone();
        let label = |text: &'static str| {
            div()
                .flex()
                .flex_none()
                .justify_end()
                .w(size::form_label(cx))
                .text_color(theme.palette.hint)
                .child(text)
        };
        let row = || div().flex().items_center().gap(size::GAP);
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .child(
                row()
                    .child(label(strings.csv_file()))
                    .child(div().flex_1().child(TextField::new(&self.path)))
                    .child(
                        Button::new("csv-browse")
                            .label(strings.choose_file())
                            .on_click(move |_, window, cx| {
                                browsed.update(cx, |form, cx| form.browse(window, cx))
                            }),
                    ),
            )
            .child(
                row()
                    .child(label(strings.csv_delimiter()))
                    .child(
                        Segmented::new("csv-delimiter")
                            .item(",")
                            .item(";")
                            .item(strings.csv_tab())
                            .item("|")
                            .selected(self.delimiter)
                            .on_select(move |index, _, cx| {
                                delimited.update(cx, |form, cx| {
                                    form.delimiter = index;
                                    form.reload(cx);
                                })
                            }),
                    )
                    .child(
                        Checkbox::new("csv-header")
                            .label(strings.csv_header())
                            .checked(self.header)
                            .on_change(move |checked, _, cx| {
                                headed.update(cx, |form, cx| {
                                    form.header = checked;
                                    form.mapping.clear();
                                    form.reload(cx);
                                })
                            }),
                    ),
            )
            .child(
                row().child(label(strings.csv_null())).child(
                    div()
                        .w(size::select_wide(cx))
                        .child(TextField::new(&self.null)),
                ),
            )
    }

    fn mapping_rows(&self, source: &Source, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let strings = tr(cx);
        let theme = Theme::of(cx);
        let form = cx.entity();
        let targets: Vec<SharedString> = std::iter::once(strings.csv_skip().into())
            .chain(self.columns.iter().map(|column| column.clone().into()))
            .collect();
        let rows = self.mapping.iter().enumerate().map(|(index, mapped)| {
            let name = match source.first.get(index) {
                Some(name) if self.header => name.clone(),
                _ => strings.csv_column(index as u64 + 1),
            };
            let sample = source.sample.get(index).cloned().unwrap_or_default();
            let form = form.clone();
            div()
                .flex()
                .items_center()
                .gap(size::GAP)
                .child(
                    div()
                        .flex_none()
                        .w(size::select_wide(cx))
                        .truncate()
                        .child(name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.palette.hint)
                        .child(sample.replace(['\r', '\n'], " ")),
                )
                .child(
                    Select::new(("csv-column", index))
                        .width(size::select_wide(cx) * 1.5)
                        .options(targets.clone())
                        .selected(Some(mapped.map_or(0, |target| target + 1)))
                        .on_select(move |choice, _, cx| {
                            form.update(cx, |form, cx| form.map(index, choice.checked_sub(1), cx))
                        }),
                )
        });
        let head = div()
            .flex()
            .items_center()
            .gap(size::GAP)
            .text_color(theme.palette.hint)
            .child(
                div()
                    .flex_none()
                    .w(size::select_wide(cx))
                    .child(strings.csv_file_column()),
            )
            .child(div().flex_1().child(strings.csv_first_value()))
            .child(
                div()
                    .flex_none()
                    .w(size::select_wide(cx) * 1.5)
                    .child(strings.csv_table_column()),
            );
        let list = div()
            .id("csv-mapping")
            .flex()
            .flex_col()
            .gap(size::TIGHT_GAP)
            .max_h(size::control(cx) * 7.)
            .overflow_y_scroll()
            .children(rows.collect::<Vec<_>>());
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(size::TIGHT_GAP)
            .child(head)
            .child(list)
    }

    fn preview_grid(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = Theme::of(cx);
        let headers: Vec<String> = self
            .mapping
            .iter()
            .filter_map(|target| target.map(|target| self.columns[target].clone()))
            .collect();
        let line = || {
            div()
                .flex()
                .flex_none()
                .h(size::grid_row(cx))
                .items_center()
        };
        let missing = SharedString::from(settings(cx).grid.null_text.clone());
        let cell = || {
            div()
                .flex_none()
                .w(size::select_wide(cx))
                .px(size::CELL_PADDING)
                .truncate()
        };
        let head = line()
            .bg(theme.surface(Surface::Toolbar).background)
            .children(headers.into_iter().map(|name| cell().child(name)));
        let body = self.rows.iter().map(|row| {
            line().children(row.cells.iter().map(|value| {
                match value {
                    Cell::Null => cell().text_color(theme.palette.hint).child(missing.clone()),
                    value => cell().child(
                        value
                            .as_text()
                            .unwrap_or_default()
                            .chars()
                            .take(80)
                            .collect::<String>()
                            .replace(['\r', '\n'], " "),
                    ),
                }
            }))
        });
        div()
            .id("csv-preview")
            .flex()
            .flex_col()
            .flex_none()
            .max_h(size::grid_row(cx) * 10.)
            .text_size(size::grid_font(cx))
            .line_height(size::grid_line(cx))
            .overflow_scroll()
            .border_1()
            .border_color(theme.palette.strong_border)
            .bg(theme.palette.content_color)
            .font_family(theme.code_font.clone())
            .child(head)
            .children(body.collect::<Vec<_>>())
    }
}

impl Render for ImportForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let warning = Theme::of(cx).ink(Tone::Warning);
        let into = tr(cx).csv_into(&format!("{}.{}", self.table.schema, self.table.name));
        let options = self.options(cx);
        let mapping = self
            .source
            .as_ref()
            .map(|source| self.mapping_rows(source, cx));
        let preview = (!self.rows.is_empty()).then(|| self.preview_grid(cx));
        let previewed = tr(cx).csv_preview(self.rows.len() as u64);
        div()
            .flex()
            .flex_col()
            .h(size::dialog_rows(cx, 18.))
            .gap(size::GAP)
            .child(target_line(&self.target))
            .child(div().child(into))
            .child(options)
            .children(mapping)
            .when_some(preview, |this, preview| {
                this.child(div().child(previewed)).child(preview)
            })
            .children(
                self.problem
                    .as_ref()
                    .map(|problem| div().text_color(warning).child(problem.render(cx))),
            )
    }
}

pub fn open(
    target: Target,
    table: TableRef,
    columns: Vec<String>,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(CsvImport, &mut Window, &mut App) + 'static,
) {
    let path = cx.new(|cx| InputState::new(window, cx));
    let null = cx.new(|cx| InputState::new(window, cx).placeholder(tr(cx).csv_empty_value()));
    let form = cx.new(|cx| {
        let subscriptions = vec![
            cx.subscribe(&path, |form: &mut ImportForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.reload(cx);
                }
            }),
            cx.subscribe(&null, |form: &mut ImportForm, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    form.preview(cx);
                }
            }),
        ];
        ImportForm {
            target,
            table,
            columns,
            path: path.clone(),
            null: null.clone(),
            delimiter: 0,
            header: true,
            source: None,
            mapping: Vec::new(),
            rows: Vec::new(),
            problem: None,
            _subscriptions: subscriptions,
        }
    });
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let strings = tr(cx);
        let on_ok = on_ok.clone();
        let chosen = form.clone();
        let submit = Rc::new(move |window: &mut Window, cx: &mut App| {
            let Some(import) = chosen.read(cx).ready(cx) else {
                return false;
            };
            window.close_dialog(cx);
            on_ok(import, window, cx);
            true
        });
        let entered = submit.clone();
        let ready = form.read(cx).ready(cx).is_some();
        dialog
            .title(strings.csv_title())
            .width(size::dialog_width(cx) * 1.4)
            .on_confirm(move |window, cx| {
                entered(window, cx);
                false
            })
            .child(form.clone())
            .footer(
                div()
                    .flex()
                    .gap(size::BAR_GAP)
                    .child(
                        Button::new("csv-cancel")
                            .label(strings.cancel())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("csv-ok")
                            .primary()
                            .label(strings.import_short())
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                submit(window, cx);
                            }),
                    ),
            )
    });
    path.update(cx, |input, cx| input.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn columns_map_by_exact_name_first_and_never_twice() {
        let columns = names(&["id", "Name", "name", "note"]);
        assert_eq!(
            mapped_by_name(&names(&["name", "NAME", "ID", "other"]), &columns),
            [Some(2), Some(1), Some(0), None]
        );
        assert_eq!(mapped_by_position(3, 2), [Some(0), Some(1), None]);
    }
}
