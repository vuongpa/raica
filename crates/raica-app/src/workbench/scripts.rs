use std::path::PathBuf;

use gpui::{Context, PathPromptOptions, SharedString, Window};
use raica_domain::{ConnectionId, ScriptId};
use raica_ui::{Toast, WindowExt as _};

use super::{Workbench, work_tab::WorkTab};
use crate::{
    connections::open_connection_dialog,
    dialogs::{self, Confirmation},
    export,
    i18n::tr,
    sql::{SqlTab, read_script},
};

impl Workbench {
    fn script_tab(
        &self,
        script: ScriptId,
        cx: &gpui::App,
    ) -> Option<(usize, gpui::Entity<SqlTab>)> {
        self.tabs
            .iter()
            .enumerate()
            .find_map(|(index, tab)| match tab {
                WorkTab::Sql(sql) if sql.read(cx).script == script => Some((index, sql.clone())),
                _ => None,
            })
    }

    pub(super) fn active_script(&self, cx: &gpui::App) -> Option<ScriptId> {
        self.tabs.get(self.active)?.script(cx)
    }

    pub(super) fn open_sql_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.scoped_target(window, cx) {
            Some((connection, database)) => self.choose_sql_file(connection, database, window, cx),
            None => open_connection_dialog(self.hub.clone(), None, window, cx),
        }
    }

    pub(super) fn choose_sql_file(
        &mut self,
        connection: ConnectionId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |shell, cx| {
            let outcome = chosen.await;
            shell
                .update_in(cx, |shell, window, cx| match outcome {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            shell.open_sql_file(connection, database, path, window, cx)
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => shell.ask_sql_path(connection, database, window, cx),
                })
                .ok();
        })
        .detach();
    }

    fn ask_sql_path(
        &mut self,
        connection: ConnectionId,
        database: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = cx.entity().downgrade();
        let folder = export::default_directory().join("").display().to_string();
        let strings = tr(cx);
        dialogs::prompt(
            strings.open_sql_file(),
            folder,
            strings.open_file(),
            window,
            cx,
            move |path, window, cx| {
                let path = PathBuf::from(path.trim());
                if let Err(problem) = read_script(&path) {
                    let shown = path.display().to_string();
                    return Err(problem.message(tr(cx), &shown).into());
                }
                shell
                    .update(cx, |_, cx| {
                        let database = database.clone();
                        cx.defer_in(window, move |shell, window, cx| {
                            shell.open_sql_file(connection, database, path, window, cx)
                        })
                    })
                    .ok();
                Ok(())
            },
        );
    }

    fn open_sql_file(
        &mut self,
        connection: ConnectionId,
        database: String,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reading = path.clone();
        let read = cx
            .background_executor()
            .spawn(async move { read_script(&reading) });
        cx.spawn_in(window, async move |shell, cx| {
            let read = read.await;
            shell
                .update_in(cx, |shell, window, cx| match read {
                    Ok(file) => {
                        for tab in &shell.tabs {
                            if let WorkTab::Sql(sql) = tab {
                                sql.update(cx, |sql, cx| sql.save_script(cx));
                            }
                        }
                        let name = file
                            .path
                            .file_stem()
                            .map(|stem| stem.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let store = shell.hub.read(cx).services().scripts.clone();
                        match store.open_script_file(connection, &name, file) {
                            Ok(script) => {
                                if let Some((_, tab)) = shell.script_tab(script.id, cx) {
                                    tab.update(cx, |tab, cx| tab.reload_script(window, cx));
                                }
                                shell.open_script(script.id, database, window, cx)
                            }
                            Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
                        }
                    }
                    Err(problem) => {
                        let shown = path.display().to_string();
                        window.toast(Toast::error(problem.message(tr(cx), &shown)), cx)
                    }
                })
                .ok();
        })
        .detach();
    }

    pub(super) fn save_script_as(
        &mut self,
        script: ScriptId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, tab)) = self.script_tab(script, cx) {
            tab.update(cx, |tab, cx| tab.save_as(window, cx));
        }
    }

    pub(super) fn rename_script(
        &mut self,
        script: ScriptId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_dialog(cx) {
            return;
        }
        let store = self.hub.read(cx).services().scripts.clone();
        let name = match store.script(script) {
            Ok((info, _)) => info.name,
            Err(error) => return window.toast(Toast::error(tr(cx).error(&error)), cx),
        };
        let shell = cx.entity().downgrade();
        let strings = tr(cx);
        dialogs::prompt(
            strings.rename_script(),
            name,
            strings.rename(),
            window,
            cx,
            move |name, _, cx| {
                let renamed = store
                    .rename_script(script, name)
                    .map_err(|error| SharedString::from(tr(cx).error(&error)))?;
                shell
                    .update(cx, |shell, cx| {
                        if let Some((_, tab)) = shell.script_tab(script, cx) {
                            tab.update(cx, |tab, cx| tab.rename_to(&renamed.name, cx));
                        }
                        cx.notify();
                    })
                    .ok();
                Ok(())
            },
        );
    }

    pub(super) fn delete_script(
        &mut self,
        script: ScriptId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_dialog(cx) {
            return;
        }
        let store = self.hub.read(cx).services().scripts.clone();
        let info = match store.script(script) {
            Ok((info, _)) => info,
            Err(error) => return window.toast(Toast::error(tr(cx).error(&error)), cx),
        };
        let shell = cx.entity().downgrade();
        let strings = tr(cx);
        let mut message = strings.delete_script_message(&info.name);
        if let Some(file) = info.file {
            let path = file.path.display().to_string();
            message = format!("{message}\n{}", strings.delete_script_keeps_file(&path));
        }
        dialogs::confirm(
            Confirmation {
                target: None,
                title: strings.delete_script().into(),
                message: message.into(),
                statements: Vec::new(),
                ok_text: strings.delete().into(),
                danger: true,
            },
            window,
            cx,
            move |window, cx| {
                if let Err(error) = store.delete_script(script) {
                    return window.toast(Toast::error(tr(cx).error(&error)), cx);
                }
                shell
                    .update(cx, |shell, cx| {
                        if let Some((index, tab)) = shell.script_tab(script, cx) {
                            tab.update(cx, |tab, _| tab.forget_script());
                            shell.remove_tab(index, window, cx);
                        }
                        cx.notify();
                    })
                    .ok();
            },
        );
    }
}
