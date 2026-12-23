use std::ops::Range;

use gpui::{App, SharedString, Task};

use crate::icon::IconName;

#[derive(Clone, Debug)]
pub struct Completion {
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub icon: Option<IconName>,
    pub insert: SharedString,
}

impl Completion {
    pub fn new(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            insert: label.clone(),
            label,
            detail: None,
            icon: None,
        }
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn insert(mut self, insert: impl Into<SharedString>) -> Self {
        self.insert = insert.into();
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct Completions {
    pub replace: Range<usize>,
    pub items: Vec<Completion>,
}

pub trait CompletionSource {
    fn completions(
        &self,
        text: &str,
        cursor: usize,
        manual: bool,
        cx: &mut App,
    ) -> Task<Completions>;

    fn is_trigger(&self, typed: char) -> bool {
        typed.is_alphanumeric() || typed == '_' || typed == '.'
    }
}
