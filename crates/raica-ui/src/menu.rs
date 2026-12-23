use std::rc::Rc;

use gpui::{Action, App, SharedString, Window};

use crate::{icon::IconName, theme::Tone};

pub type MenuHandler = Rc<dyn Fn(&mut Window, &mut App)>;
pub type MenuBuilder = Rc<dyn Fn(Menu, &mut Window, &mut App) -> Menu>;

pub struct MenuItem {
    pub(crate) label: SharedString,
    pub(crate) icon: Option<IconName>,
    pub(crate) shortcut: Option<SharedString>,
    pub(crate) action: Option<Box<dyn Action>>,
    pub(crate) handler: Option<MenuHandler>,
    pub(crate) disabled: bool,
    pub(crate) checked: bool,
    pub(crate) tone: Tone,
}

impl MenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            action: None,
            handler: None,
            disabled: false,
            checked: false,
            tone: Tone::Neutral,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    pub fn dispatch(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.handler = Some(Rc::new(handler));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn danger(mut self) -> Self {
        self.tone = Tone::Danger;
        self
    }
}

pub(crate) enum MenuEntry {
    Item(MenuItem),
    Submenu {
        label: SharedString,
        disabled: bool,
        menu: Rc<Menu>,
    },
    Separator,
    Header(SharedString),
    Note(SharedString),
}

impl MenuEntry {
    pub(crate) fn selectable(&self) -> bool {
        match self {
            Self::Item(item) => !item.disabled,
            Self::Submenu { disabled, .. } => !disabled,
            Self::Separator | Self::Header(_) | Self::Note(_) => false,
        }
    }
}

#[derive(Default)]
pub struct Menu {
    pub(crate) entries: Vec<MenuEntry>,
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn item(mut self, item: MenuItem) -> Self {
        self.entries.push(MenuEntry::Item(item));
        self
    }

    pub fn action(self, label: impl Into<SharedString>, action: Box<dyn Action>) -> Self {
        self.item(MenuItem::new(label).dispatch(action))
    }

    pub fn entry(
        self,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.item(MenuItem::new(label).on_select(handler))
    }

    pub fn submenu(mut self, label: impl Into<SharedString>, menu: Menu) -> Self {
        self.entries.push(MenuEntry::Submenu {
            label: label.into(),
            disabled: menu.is_empty(),
            menu: Rc::new(menu),
        });
        self
    }

    pub fn separator(mut self) -> Self {
        if !matches!(self.entries.last(), None | Some(MenuEntry::Separator)) {
            self.entries.push(MenuEntry::Separator);
        }
        self
    }

    pub fn header(mut self, text: impl Into<SharedString>) -> Self {
        self.entries.push(MenuEntry::Header(text.into()));
        self
    }

    pub fn note(mut self, text: impl Into<SharedString>) -> Self {
        self.entries.push(MenuEntry::Note(text.into()));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(crate) fn has_marks(&self) -> bool {
        self.entries.iter().any(
            |entry| matches!(entry, MenuEntry::Item(item) if item.checked || item.icon.is_some()),
        )
    }

    pub(crate) fn step(&self, from: Option<usize>, forward: bool) -> Option<usize> {
        let count = self.entries.len();
        if count == 0 {
            return None;
        }
        let start = from.unwrap_or(if forward { count - 1 } else { 0 });
        (1..=count)
            .map(|offset| {
                if forward {
                    (start + offset) % count
                } else {
                    (start + count - offset) % count
                }
            })
            .find(|index| self.entries[*index].selectable())
    }
}
