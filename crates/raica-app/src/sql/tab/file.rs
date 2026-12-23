use std::{
    fs, io,
    path::{Path, PathBuf},
};

use gpui::{Context, Window};
use raica_domain::ScriptFile;
use raica_ui::{Toast, WindowExt as _};

use super::SqlTab;
use crate::{
    dialogs::{self, Confirmation},
    export,
    i18n::{Strings, tr},
};

const LARGEST_FILE: u64 = 5 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Unreadable {
    TooLarge,
    NotText,
    Failed(String),
}

impl Unreadable {
    pub fn message(&self, strings: &dyn Strings, path: &str) -> String {
        match self {
            Unreadable::TooLarge => strings.file_too_large(path),
            Unreadable::NotText => strings.file_not_text(path),
            Unreadable::Failed(error) => strings.file_unreadable(path, error),
        }
    }
}

pub fn read_script(path: &Path) -> Result<ScriptFile, Unreadable> {
    let failed = |error: io::Error| Unreadable::Failed(error.to_string());
    let path = path.canonicalize().map_err(failed)?;
    if fs::metadata(&path).map_err(failed)?.len() > LARGEST_FILE {
        return Err(Unreadable::TooLarge);
    }
    let bytes = fs::read(&path).map_err(failed)?;
    let synced = String::from_utf8(bytes).map_err(|_| Unreadable::NotText)?;
    Ok(ScriptFile { path, synced })
}

fn overwrites_other_edit(disk: &[u8], file: &ScriptFile, content: &str) -> bool {
    disk != file.synced.as_bytes() && disk != file.encode(content).as_bytes()
}

impl SqlTab {
    pub fn differs_from_file(&self, cx: &gpui::App) -> bool {
        self.file
            .as_ref()
            .is_some_and(|file| self.editor.read(cx).state().read(cx).value() != file.text())
    }

    pub fn file_path(&self) -> Option<&Path> {
        self.file.as_ref().map(|file| file.path.as_path())
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_script(cx);
        let Some(file) = self.file.clone() else {
            return;
        };
        let path = file.path.clone();
        let disk = cx
            .background_executor()
            .spawn(async move { fs::read(path) });
        cx.spawn_in(window, async move |this, cx| {
            let disk = disk.await;
            this.update_in(cx, |tab, window, cx| {
                let path = file.path.clone();
                let shown = path.display().to_string();
                match disk {
                    Ok(bytes) if overwrites_other_edit(&bytes, &file, &tab.content(cx)) => {
                        let weak = cx.entity().downgrade();
                        let strings = tr(cx);
                        dialogs::confirm(
                            Confirmation {
                                target: None,
                                title: strings.file_changed_title().into(),
                                message: strings.file_changed_message(&shown).into(),
                                statements: Vec::new(),
                                ok_text: strings.overwrite().into(),
                                danger: true,
                            },
                            window,
                            cx,
                            move |window, cx| {
                                weak.update(cx, |tab, cx| tab.write_file(path.clone(), window, cx))
                                    .ok();
                            },
                        );
                    }
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        let note = tr(cx).file_unreadable(&shown, &error.to_string());
                        window.toast(Toast::error(note), cx);
                    }
                    _ => tab.write_file(path, window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self
            .file_path()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.sql", self.name));
        let title = tr(cx).save_script_as().to_string();
        let weak = cx.entity().downgrade();
        export::choose_path(title, name, window, cx, move |path, window, cx| {
            weak.update(cx, |tab, cx| tab.write_file(path, window, cx))
                .ok();
        });
    }

    fn write_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let content = self.content(cx);
        let synced = match &self.file {
            Some(file) => file.encode(&content),
            None => content,
        };
        let shown = path.display().to_string();
        let written = cx.background_executor().spawn(async move {
            fs::write(&path, &synced)?;
            let path = path.canonicalize()?;
            io::Result::Ok(ScriptFile { path, synced })
        });
        cx.spawn_in(window, async move |this, cx| {
            let outcome = written.await;
            this.update_in(cx, |tab, window, cx| {
                let note = match outcome {
                    Ok(file) => match tab.link(file, cx) {
                        Ok(()) => Toast::success(tr(cx).saved_to(&shown)),
                        Err(error) => Toast::error(tr(cx).error(&error)),
                    },
                    Err(error) => Toast::error(tr(cx).file_unwritable(&shown, &error.to_string())),
                };
                window.toast(note, cx);
            })
            .ok();
        })
        .detach();
    }

    fn link(&mut self, file: ScriptFile, cx: &mut Context<Self>) -> raica_domain::Result<()> {
        let store = self.hub.read(cx).services().scripts.clone();
        let moved = self.file_path() != Some(file.path.as_path());
        let info = store.link_script(self.script, file.clone())?;
        self.name = info.name.into();
        if moved
            && let Some(stem) = file.path.file_stem()
            && let Ok(renamed) = store.rename_script(self.script, &stem.to_string_lossy())
        {
            self.name = renamed.name.into();
        }
        self.file = Some(file);
        cx.notify();
        Ok(())
    }

    pub fn rename_to(&mut self, name: &str, cx: &mut Context<Self>) {
        self.name = name.to_string().into();
        cx.notify();
    }

    pub fn reload_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.hub.read(cx).services().scripts.clone();
        match store.script(self.script) {
            Ok((info, content)) => {
                self.file = info.file;
                if self.content(cx) != content {
                    let state = self.editor.read(cx).state().clone();
                    state.update(cx, |state, cx| state.set_value(content, window, cx));
                }
                cx.notify();
            }
            Err(error) => window.toast(Toast::error(tr(cx).error(&error)), cx),
        }
    }

    pub fn forget_script(&mut self) {
        self.unsaved = false;
        self.save_task = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_before_overwriting_an_edit_made_elsewhere() {
        let file = ScriptFile {
            path: "report.sql".into(),
            synced: "\u{feff}select 1;".into(),
        };
        let asks = |disk: &str| overwrites_other_edit(disk.as_bytes(), &file, "select 2;");
        assert!(!asks("\u{feff}select 1;"));
        assert!(!asks("\u{feff}select 2;"));
        assert!(asks("\u{feff}select 3;"));
        assert!(asks(""));
    }

    #[test]
    fn reads_only_text_files_of_a_sensible_size() {
        let folder = std::env::temp_dir().join(format!("raica-open-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, bytes: &[u8]| {
            fs::write(folder.join(name), bytes).unwrap();
            read_script(&folder.join(name))
        };

        assert_eq!(
            write("good.sql", "select 'é';\r\n".as_bytes())
                .unwrap()
                .synced,
            "select 'é';\r\n"
        );
        assert_eq!(write("binary.sql", &[0xff, 0x00]), Err(Unreadable::NotText));
        let large = vec![b' '; LARGEST_FILE as usize + 1];
        assert_eq!(write("large.sql", &large), Err(Unreadable::TooLarge));
        assert!(matches!(
            read_script(&folder.join("missing.sql")),
            Err(Unreadable::Failed(_))
        ));
        fs::remove_dir_all(folder).unwrap();
    }
}
