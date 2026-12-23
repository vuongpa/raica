use gpui::{
    App, AppContext as _, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, Styled, Subscription, Window, div,
    prelude::FluentBuilder as _,
};
use gpui_base::input::{Escape, InputEvent, InputState};

use super::CodeEditor;
use crate::{
    button::Button,
    icon::IconName,
    icon_button::icon_button,
    labels::Labels,
    text_field::TextField,
    theme::{Surface, Theme, size},
    toolbar::Toolbar,
};

pub(super) struct Find {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    open: bool,
    replacing: bool,
    match_case: bool,
    whole_word: bool,
    replaced: Option<usize>,
    _subscriptions: [Subscription; 2],
}

#[derive(Clone, Copy)]
enum MatchOption {
    MatchCase,
    WholeWord,
}

impl CodeEditor {
    fn new_find(window: &mut Window, cx: &mut Context<Self>) -> Find {
        let placeholders = Labels::of(cx);
        let (find, replace_with) = (placeholders.find.clone(), placeholders.replace_with.clone());
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(find));
        let replacement = cx.new(|cx| InputState::new(window, cx).placeholder(replace_with));
        let subscriptions = [
            cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
                InputEvent::Change => this.search(cx),
                InputEvent::PressEnter { shift, .. } => this.step_match(!shift, cx),
                InputEvent::Focus | InputEvent::Blur => {}
            }),
            cx.subscribe_in(&replacement, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.replace_match(window, cx);
                }
            }),
        ];
        Find {
            query,
            replacement,
            open: false,
            replacing: false,
            match_case: false,
            whole_word: false,
            replaced: None,
            _subscriptions: subscriptions,
        }
    }

    pub(super) fn open_find(
        &mut self,
        replacing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_completion(cx);
        let mut find = match self.find.take() {
            Some(find) => find,
            None => Self::new_find(window, cx),
        };
        find.open = true;
        find.replacing = replacing;
        find.replaced = None;
        let selected = self.state.read(cx).selected_text().to_string();
        let query = find.query.clone();
        self.find = Some(find);
        query.update(cx, |query, cx| {
            if !selected.is_empty() && !selected.contains('\n') {
                query.set_value(selected, window, cx);
            }
            query.focus(window, cx);
            query.select_all(window, cx);
        });
        self.search(cx);
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return false;
        };
        find.open = false;
        self.state.update(cx, |state, cx| {
            state.close_search(cx);
            state.focus(window, cx);
        });
        cx.notify();
        true
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut().filter(|find| find.open) else {
            return;
        };
        find.replaced = None;
        let query = find.query.read(cx).value();
        let (match_case, whole_word) = (find.match_case, find.whole_word);
        self.state.update(cx, |state, cx| {
            state.set_search_whole_word(whole_word, cx);
            state.set_search_query(query, !match_case, cx);
            if state.next_search_match(cx).is_some() {
                state.previous_search_match(cx);
            }
        });
        cx.notify();
    }

    fn step_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| {
            let found = if forward {
                state.next_search_match(cx)
            } else {
                state.previous_search_match(cx)
            };
            if let Some(found) = found {
                state.set_selected_range(found.start..found.start, cx);
            }
        });
        cx.notify();
    }

    fn replace_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_ref().filter(|find| find.open) else {
            return;
        };
        let replacement = find.replacement.read(cx).value();
        self.inserting = true;
        let replaced = self.state.update(cx, |state, cx| {
            state.replace_current_search_match(&replacement, window, cx)
        });
        self.inserting = replaced;
        cx.notify();
    }

    fn replace_every_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_ref().filter(|find| find.open) else {
            return;
        };
        let replacement = find.replacement.read(cx).value();
        self.inserting = true;
        let count = self.state.update(cx, |state, cx| {
            let cursor = state.cursor();
            let count = state.replace_all_search_matches(&replacement, window, cx);
            if count > 0 {
                state.set_selected_range(cursor..cursor, cx);
            }
            count
        });
        self.inserting = count > 0;
        if let Some(find) = &mut self.find {
            find.replaced = Some(count);
        }
        cx.notify();
    }

    fn toggle_option(&mut self, option: MatchOption, cx: &mut Context<Self>) {
        if let Some(find) = &mut self.find {
            match option {
                MatchOption::MatchCase => find.match_case = !find.match_case,
                MatchOption::WholeWord => find.whole_word = !find.whole_word,
            }
        }
        self.search(cx);
    }

    pub(super) fn is_finding(&self) -> bool {
        self.find.as_ref().is_some_and(|find| find.open)
    }

    fn match_status(&self, find: &Find, cx: &Context<Self>) -> SharedString {
        let labels = Labels::of(cx);
        if let Some(count) = find.replaced {
            return format!("{}: {count}", labels.replaced).into();
        }
        if find.query.read(cx).value().is_empty() {
            return SharedString::default();
        }
        let matcher = &self.state.read(cx).search_session().matcher;
        if matcher.is_empty() {
            labels.no_results.clone()
        } else {
            format!("{}/{}", matcher.current_match_index() + 1, matcher.len()).into()
        }
    }

    fn click(
        cx: &mut Context<Self>,
        run: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<> {
        let editor = cx.entity().downgrade();
        move |_, window, cx| {
            let _ = editor.update(cx, |editor, cx| run(editor, window, cx));
        }
    }

    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let find = self.find.as_ref().filter(|find| find.open)?;
        let labels = Labels::of(cx).clone();
        let color = Theme::of(cx).surface(Surface::SubBar).text;
        let status = self.match_status(find, cx);
        let search_row = Toolbar::new(Surface::SubBar)
            .child(
                TextField::new(&find.query)
                    .compact()
                    .code()
                    .width(size::MENU_WIDTH),
            )
            .child(
                Button::new("find-match-case")
                    .ghost()
                    .compact()
                    .label("Aa")
                    .tooltip(labels.match_case.clone())
                    .selected(find.match_case)
                    .on_click(Self::click(cx, |this, _, cx| {
                        this.toggle_option(MatchOption::MatchCase, cx)
                    })),
            )
            .child(
                Button::new("find-whole-word")
                    .ghost()
                    .compact()
                    .label("W")
                    .tooltip(labels.whole_word.clone())
                    .selected(find.whole_word)
                    .on_click(Self::click(cx, |this, _, cx| {
                        this.toggle_option(MatchOption::WholeWord, cx)
                    })),
            )
            .child(
                icon_button("find-previous", IconName::ChevronUp)
                    .compact()
                    .tooltip(labels.previous_match.clone())
                    .on_click(Self::click(cx, |this, _, cx| this.step_match(false, cx))),
            )
            .child(
                icon_button("find-next", IconName::ChevronDown)
                    .compact()
                    .tooltip(labels.next_match.clone())
                    .on_click(Self::click(cx, |this, _, cx| this.step_match(true, cx))),
            )
            .child(div().text_color(color).child(status))
            .end(
                icon_button("find-close", IconName::Close)
                    .compact()
                    .tooltip(labels.close.clone())
                    .on_click(Self::click(cx, |this, window, cx| {
                        this.close_find(window, cx);
                    })),
            );
        let replace_row = find.replacing.then(|| {
            Toolbar::new(Surface::SubBar)
                .child(
                    TextField::new(&find.replacement)
                        .compact()
                        .code()
                        .width(size::MENU_WIDTH),
                )
                .child(
                    Button::new("find-replace")
                        .compact()
                        .label(labels.replace.clone())
                        .on_click(Self::click(cx, |this, window, cx| {
                            this.replace_match(window, cx)
                        })),
                )
                .child(
                    Button::new("find-replace-all")
                        .compact()
                        .label(labels.replace_all.clone())
                        .on_click(Self::click(cx, |this, window, cx| {
                            this.replace_every_match(window, cx)
                        })),
                )
        });
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    if this.close_find(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .child(search_row)
                .when_some(replace_row, |bar, row| bar.child(row)),
        )
    }
}
