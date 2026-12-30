use gpui::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity,
    Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{ConnectionId, QueryLanguage, ScriptInfo, TableKind, TableRef};
use raica_ui::{
    Button, Dialog, Icon, IconName, InputEvent, InputState, TextField, WindowExt as _,
    theme::{Theme, size},
};

use crate::{connections::ConnectionHub, i18n::tr, workbench::Workbench};

const LIMIT: usize = 200;

#[derive(Clone)]
enum Choice {
    Script(ScriptInfo),
    Table {
        database: String,
        table: TableRef,
        kind: TableKind,
    },
}

pub struct Picker {
    shell: WeakEntity<Workbench>,
    connection: ConnectionId,
    input: Entity<InputState>,
    choices: Vec<(SharedString, Choice)>,
    visible: Vec<usize>,
    selected: usize,
    _subscription: Subscription,
}

impl Picker {
    fn new(
        shell: WeakEntity<Workbench>,
        connection: ConnectionId,
        choices: Vec<(SharedString, Choice)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let subscription =
            cx.subscribe_in(&input, window, |picker, _, event, window, cx| match event {
                InputEvent::Change => picker.filter(cx),
                InputEvent::PressEnter { .. } => picker.open(picker.selected, window, cx),
                _ => {}
            });
        let mut picker = Self {
            shell,
            connection,
            input,
            choices,
            visible: Vec::new(),
            selected: 0,
            _subscription: subscription,
        };
        picker.filter(cx);
        picker
    }

    fn filter(&mut self, cx: &mut Context<Self>) {
        let needle = self.input.read(cx).value().to_lowercase();
        self.visible = self
            .choices
            .iter()
            .enumerate()
            .filter(|(_, (label, _))| label.to_lowercase().contains(&needle))
            .map(|(index, _)| index)
            .take(LIMIT)
            .collect();
        self.selected = 0;
        cx.notify();
    }

    fn manage(
        &mut self,
        position: usize,
        delete: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Choice::Script(script)) = self
            .visible
            .get(position)
            .map(|index| self.choices[*index].1.clone())
        else {
            return;
        };
        let shell = self.shell.clone();
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| {
                    if delete {
                        shell.delete_script(script.id, window, cx)
                    } else {
                        shell.rename_script(script.id, window, cx)
                    }
                })
                .ok();
        });
    }

    fn open(&mut self, position: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(choice) = self
            .visible
            .get(position)
            .map(|index| self.choices[*index].1.clone())
        else {
            return;
        };
        let shell = self.shell.clone();
        let connection = self.connection;
        window.close_dialog(cx);
        window.defer(cx, move |window, cx| {
            shell
                .update(cx, |shell, cx| match choice {
                    Choice::Script(script) => {
                        shell.open_script(script.id, String::new(), window, cx)
                    }
                    Choice::Table {
                        database,
                        table,
                        kind,
                    } => shell.open_table(connection, database, table, kind, None, window, cx),
                })
                .ok();
        });
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(cx).clone();
        let entity = cx.entity();
        let rows = self.visible.iter().enumerate().map(|(position, index)| {
            let (label, choice) = &self.choices[*index];
            let icon = match choice {
                Choice::Script(_) => IconName::Terminal,
                Choice::Table { kind, .. } if *kind == TableKind::Table => IconName::Table,
                Choice::Table { .. } => IconName::View,
            };
            let actions = matches!(choice, Choice::Script(_)).then(|| {
                let button = |id: &'static str, icon, tooltip: &'static str, delete: bool| {
                    let entity = entity.clone();
                    Button::new((id, position))
                        .icon(icon)
                        .compact()
                        .tooltip(tooltip)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            entity.update(cx, |picker, cx| {
                                picker.manage(position, delete, window, cx)
                            })
                        })
                };
                let strings = tr(cx);
                [
                    button("rename", IconName::Edit, strings.rename_script(), false),
                    button("delete", IconName::Trash, strings.delete_script(), true),
                ]
            });
            let entity = entity.clone();
            div()
                .id(("choice", position))
                .flex()
                .items_center()
                .gap(size::ICON_GAP)
                .h(size::row(cx))
                .flex_none()
                .px(size::PADDING)
                .rounded(theme.shape.radius - size::BORDER)
                .cursor_pointer()
                .when(position == self.selected, |this| {
                    this.bg(theme.palette.cell_range)
                })
                .hover(|style| style.bg(theme.palette.cell_range))
                .child(Icon::new(icon))
                .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                .children(actions.into_iter().flatten())
                .on_click(move |_, window, cx| {
                    entity.update(cx, |picker, cx| picker.open(position, window, cx))
                })
        });
        div()
            .flex()
            .flex_col()
            .gap(size::GAP)
            .child(
                TextField::new(&self.input)
                    .prefix(IconName::Search)
                    .cleanable(),
            )
            .child(
                div()
                    .id("choices")
                    .flex()
                    .flex_col()
                    .h(size::row(cx) * 18.)
                    .overflow_y_scroll()
                    .border_1()
                    .border_color(theme.palette.strong_border)
                    .rounded(theme.shape.radius)
                    .bg(theme.palette.content_color)
                    .children(rows),
            )
            .on_key_down(cx.listener(|picker, event: &gpui::KeyDownEvent, _, cx| {
                let last = picker.visible.len().saturating_sub(1);
                picker.selected = match event.keystroke.key.as_str() {
                    "down" => (picker.selected + 1).min(last),
                    "up" => picker.selected.saturating_sub(1),
                    _ => return,
                };
                cx.notify();
            }))
    }
}

fn show(
    picker: Entity<Picker>,
    title: &'static str,
    new_script: Option<(WeakEntity<Workbench>, ConnectionId, String, QueryLanguage)>,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let input = picker.read(cx).input.clone();
    window.open_dialog(cx, move |dialog: Dialog, _, cx| {
        let dialog = dialog
            .title(title)
            .width(size::dialog_width(cx))
            .child(picker.clone());
        let Some((shell, connection, database, language)) = new_script.clone() else {
            return dialog;
        };
        let dialog = if language == QueryLanguage::Sql {
            let opening = shell.clone();
            let folder = database.clone();
            let open_file = Button::new("open-sql-file")
                .icon(IconName::FolderOpen)
                .label(tr(cx).open_sql_file())
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let shell = opening.clone();
                    let database = folder.clone();
                    window.defer(cx, move |window, cx| {
                        shell
                            .update(cx, |shell, cx| {
                                shell.choose_sql_file(connection, database, window, cx)
                            })
                            .ok();
                    });
                });
            dialog.footer_start(open_file)
        } else {
            dialog
        };
        let new_label = match language {
            QueryLanguage::Sql => tr(cx).new_sql_tab(),
            QueryLanguage::Json | QueryLanguage::Commands => tr(cx).new_query_tab(),
        };
        dialog.footer(
            Button::new("new-script")
                .icon(IconName::Plus)
                .label(new_label)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    let database = database.clone();
                    shell
                        .update(cx, |shell, cx| {
                            shell.new_script(connection, database, String::new(), window, cx)
                        })
                        .ok();
                }),
        )
    });
    input.update(cx, |input, cx| input.focus(window, cx));
}

pub fn scripts(
    hub: &Entity<ConnectionHub>,
    connection: ConnectionId,
    database: String,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let store = hub.read(cx).services().scripts.clone();
    let strings = tr(cx);
    let choices = store
        .scripts(connection)
        .unwrap_or_default()
        .into_iter()
        .map(|script| {
            let first = store
                .script(script.id)
                .ok()
                .and_then(|(_, content)| {
                    content
                        .lines()
                        .find(|line| !line.trim().is_empty())
                        .map(str::to_string)
                })
                .unwrap_or_default();
            let when = script
                .saved_at
                .with_timezone(&chrono::Local)
                .format(strings.date_time_format());
            let label = format!("{} · {when} · {first}", script.name);
            (SharedString::from(label), Choice::Script(script))
        })
        .collect();
    let language = hub.read(cx).engine(connection).capabilities().language;
    let shell = cx.entity().downgrade();
    let picker = cx.new(|cx| Picker::new(shell.clone(), connection, choices, window, cx));
    let title = match language {
        QueryLanguage::Sql => strings.open_script(),
        QueryLanguage::Json | QueryLanguage::Commands => strings.query_console(),
    };
    show(
        picker,
        title,
        Some((shell, connection, database, language)),
        window,
        cx,
    );
}

pub fn objects(
    hub: &Entity<ConnectionHub>,
    connection: ConnectionId,
    database: String,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let state = hub.read(cx);
    let key = state.key(connection, &database);
    let choices = state
        .catalog(&key)
        .into_iter()
        .flat_map(|catalog| catalog.all_tables())
        .map(|summary| {
            let table = summary.table.clone();
            let label = format!("{}.{}", table.schema, table.name);
            let database = match state.engine(connection).capabilities().layout {
                raica_domain::Layout::Databases => table.schema.clone(),
                raica_domain::Layout::Files => String::new(),
                raica_domain::Layout::DatabasesOfSchemas => key.database.clone(),
            };
            (
                SharedString::from(label),
                Choice::Table {
                    database,
                    table,
                    kind: summary.kind,
                },
            )
        })
        .collect();
    let shell = cx.entity().downgrade();
    let picker = cx.new(|cx| Picker::new(shell, connection, choices, window, cx));
    show(picker, tr(cx).open_object(), None, window, cx);
}
