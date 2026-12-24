use std::{ops::Range, rc::Rc};

use gpui::{
    Anchor, App, AppContext as _, Context, Edges, Entity, EventEmitter, FocusHandle, Focusable,
    HighlightStyle, Hsla, InteractiveElement, IntoElement, KeyBinding, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Render, ShapedLine, Styled, Subscription, Task, TextRun, TextStyle,
    UnderlineStyle, Window, actions, anchored, deferred, div, point, prelude::FluentBuilder as _,
    px,
};
use gpui_base::input::{
    Editor, EditorLineNumberRenderer, EditorState, Enter, Escape, IndentInline, InputEvent,
    InputHit, InputHitArea, LineDecoration, LineDecorationCollection, LineDecorationProvider,
    MoveDown, MoveUp, Paste, Redo, Replace, Search, TabSize, TextDecoration,
    TextDecorationCollection, Undo,
};

use crate::{
    comment,
    completion::{Completion, CompletionSource},
    completion_popup::CompletionPopup,
    editor_style::editor_style,
    highlight::{self, Highlighter},
    icon::IconName,
    text_menu::text_menu,
    theme::{Surface, Theme, Tone, settings, size},
};

mod find;

actions!(
    raica_editor,
    [ShowCompletion, ToggleLineComment, ToggleBlockComment]
);

const CONTEXT: &str = "RaicaEditor";
const POPUP_PRIORITY: usize = usize::MAX / 16;

pub(crate) fn init(cx: &mut App) {
    let context = Some("RaicaEditor > Input");
    let [line, block, shifted_block] = if cfg!(target_os = "macos") {
        ["cmd-/", "cmd-shift-/", "cmd-?"]
    } else {
        ["ctrl-/", "ctrl-shift-/", "ctrl-?"]
    };
    cx.bind_keys([
        KeyBinding::new("ctrl-space", ShowCompletion, context),
        KeyBinding::new(line, ToggleLineComment, context),
        KeyBinding::new(block, ToggleBlockComment, context),
        KeyBinding::new(shifted_block, ToggleBlockComment, context),
    ]);
}

struct LineNumbers {
    color: Hsla,
    size: Pixels,
    gutter: Pixels,
}

impl EditorLineNumberRenderer for LineNumbers {
    fn measure_line_numbers(
        &self,
        digit_count: usize,
        body_style: &TextStyle,
        window: &Window,
    ) -> (Pixels, Pixels) {
        if digit_count == 0 {
            return (px(0.), size::ICON_GAP);
        }
        let font = window.text_system().resolve_font(&body_style.font());
        let digit = window.text_system().layout_width(font, self.size, '0');
        let width = (digit * digit_count).max(self.gutter);
        (width, size::CELL_PADDING * 2.)
    }

    fn shape_line_number(
        &self,
        number: usize,
        _: bool,
        body_style: &TextStyle,
        window: &Window,
        _: &App,
    ) -> ShapedLine {
        let label: gpui::SharedString = format!("{number:>3}").into();
        let run = TextRun {
            len: label.len(),
            font: body_style.font(),
            color: self.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(label, self.size, &[run], None)
    }
}

#[derive(Clone, Default)]
struct Marks {
    current: Option<Range<usize>>,
    error: Option<usize>,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let theme = Theme::of(cx);
        rows.filter_map(|row| {
            let current = self
                .current
                .as_ref()
                .is_some_and(|lines| lines.contains(&row));
            let error = self.error == Some(row);
            if !current && !error {
                return None;
            }
            let mut decoration = LineDecoration::new(row);
            if current {
                decoration = decoration.with_background(theme.palette.current_statement);
            }
            if error {
                decoration =
                    decoration.with_gutter_icon(IconName::Error.path(), theme.ink(Tone::Danger));
            }
            Some(decoration)
        })
        .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        self.error.is_some()
    }
}

struct Popup {
    replace_from: usize,
    cursor: usize,
    items: Rc<Vec<Completion>>,
    selected: usize,
}

pub struct LinkClicked {
    pub offset: usize,
}

pub struct CodeEditor {
    state: Entity<EditorState>,
    source: Option<Rc<dyn CompletionSource>>,
    popup: Option<Popup>,
    request: Task<()>,
    inserting: bool,
    marks: Marks,
    find: Option<find::Find>,
    decorations: LineDecorationCollection,
    underline: TextDecorationCollection,
    applied: Option<(u8, bool, bool)>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<InputEvent> for CodeEditor {}

impl EventEmitter<LinkClicked> for CodeEditor {}

impl CodeEditor {
    pub fn new(
        highlighter: impl Highlighter + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(highlight::LANGUAGE)
                .folding(false)
                .line_number(true)
                .searchable(false)
        });
        let (decorations, underline) = state.update(cx, |state, cx| {
            state.set_highlighter_factory(highlight::factory(Rc::new(highlighter)), cx);
            (
                state.create_line_decorations_collection(Rc::new(Marks::default()), cx),
                state.create_decorations_collection(Vec::new(), cx),
            )
        });
        let subscriptions = [
            cx.subscribe_in(&state, window, Self::on_input),
            cx.observe(&state, Self::on_state),
        ];
        Self {
            state,
            source: None,
            popup: None,
            request: Task::ready(()),
            inserting: false,
            marks: Marks::default(),
            find: None,
            decorations,
            underline,
            applied: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn state(&self) -> &Entity<EditorState> {
        &self.state
    }

    pub fn set_completion_source(&mut self, source: Rc<dyn CompletionSource>) {
        self.source = Some(source);
    }

    pub fn set_current_lines(&mut self, lines: Option<Range<usize>>, cx: &mut Context<Self>) {
        if self.marks.current == lines {
            return;
        }
        self.marks.current = lines;
        self.apply_marks(cx);
    }

    pub fn set_error(
        &mut self,
        line: Option<usize>,
        underline: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let style = HighlightStyle {
            underline: Some(UnderlineStyle {
                thickness: size::BORDER,
                color: Some(Theme::of(cx).ink(Tone::Danger)),
                wavy: true,
            }),
            ..Default::default()
        };
        let underlined = underline.map(|range| TextDecoration::new(range, style));
        self.underline.set(underlined.into_iter().collect(), cx);
        if self.marks.error == line {
            return;
        }
        self.marks.error = line;
        self.apply_marks(cx);
    }

    fn apply_marks(&mut self, cx: &mut Context<Self>) {
        self.decorations
            .set_provider(Rc::new(self.marks.clone()), cx);
        self.state.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    pub fn dismiss_completion(&mut self, cx: &mut Context<Self>) -> bool {
        self.request = Task::ready(());
        let open = self.popup.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    pub fn show_completion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request_completion(true, window, cx);
    }

    fn request_completion(&mut self, manual: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        let state = self.state.read(cx);
        if state.is_composing() {
            return;
        }
        let text = state.value();
        let cursor = state.cursor();
        let typed = text
            .get(..cursor)
            .and_then(|before| before.chars().next_back());
        let suggests = settings(cx).editor.suggest;
        if !manual && !(suggests && typed.is_some_and(|typed| source.is_trigger(typed))) {
            self.dismiss_completion(cx);
            return;
        }
        let task = source.completions(&text, cursor, manual, cx);
        self.request = cx.spawn_in(window, async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                this.popup = (!found.items.is_empty()).then(|| Popup {
                    replace_from: found.replace.start,
                    cursor,
                    items: Rc::new(found.items),
                    selected: 0,
                });
                cx.notify();
            });
        });
    }

    fn accept(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(popup) = self.popup.take() else {
            return;
        };
        let Some(item) = popup.items.get(index) else {
            return;
        };
        let insert = item.insert.clone();
        self.inserting = true;
        self.state.update(cx, |state, cx| {
            let cursor = state.cursor();
            state.set_selected_range(popup.replace_from.min(cursor)..cursor, cx);
            state.replace(insert, window, cx);
        });
        cx.notify();
    }

    fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(popup) = &mut self.popup {
            let count = popup.items.len();
            popup.selected = if forward {
                (popup.selected + 1) % count
            } else {
                (popup.selected + count - 1) % count
            };
            cx.notify();
        }
    }

    fn accept_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(selected) = self.popup.as_ref().map(|popup| popup.selected) {
            cx.stop_propagation();
            self.accept(selected, window, cx);
        }
    }

    fn follow_link(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let modifiers = event.modifiers;
        if !modifiers.secondary(cx) || modifiers.alt || modifiers.shift {
            return;
        }
        if let Some(InputHit {
            area: InputHitArea::Text { offset, .. },
            ..
        }) = self.state.read(cx).hit_test(event.position)
        {
            cx.emit(LinkClicked { offset });
        }
    }

    fn comment(&mut self, block: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_completion(cx);
        let state = self.state.read(cx);
        let text = state.value();
        let selection = state.selected_range();
        let edit = if block {
            comment::toggle_block(&text, selection)
        } else {
            Some(comment::toggle_lines(&text, selection))
        };
        let Some(edit) = edit.filter(|edit| text[edit.range.clone()] != edit.insert) else {
            return;
        };
        self.rewrite(edit.range, edit.insert, edit.selection, window, cx);
    }

    pub fn rewrite(
        &mut self,
        range: Range<usize>,
        insert: String,
        selection: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_completion(cx);
        self.inserting = true;
        self.state.update(cx, |state, cx| {
            state.set_selected_range(range, cx);
            state.replace(insert, window, cx);
            state.set_selected_range(selection, cx);
        });
    }

    fn on_input(
        &mut self,
        _: &Entity<EditorState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Change => {
                if std::mem::take(&mut self.inserting) {
                    self.dismiss_completion(cx);
                } else {
                    self.request_completion(false, window, cx);
                }
            }
            InputEvent::Blur => {
                self.dismiss_completion(cx);
            }
            InputEvent::Focus | InputEvent::PressEnter { .. } => {}
        }
        cx.emit(event.clone());
    }

    fn on_state(&mut self, state: Entity<EditorState>, cx: &mut Context<Self>) {
        let cursor = state.read(cx).cursor();
        let text_moved = self
            .popup
            .as_ref()
            .is_some_and(|popup| cursor < popup.replace_from || cursor.abs_diff(popup.cursor) > 0);
        if text_moved && !self.inserting {
            self.popup = None;
            cx.notify();
        }
        if self.is_finding() {
            cx.notify();
        }
    }
}

impl CodeEditor {
    fn apply_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = &settings(cx).editor;
        let wanted = (editor.tab_width, editor.wrap, editor.line_numbers);
        if self.applied == Some(wanted) {
            return;
        }
        self.applied = Some(wanted);
        let (tab_width, wrap, line_numbers) = wanted;
        self.state.update(cx, |state, cx| {
            let tab = TabSize {
                tab_size: usize::from(tab_width),
                hard_tabs: false,
            };
            state.set_tab_size(tab, cx);
            state.set_soft_wrap(wrap, window, cx);
            state.set_line_number(line_numbers, window, cx);
        });
    }
}

impl Focusable for CodeEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.state.read(cx).presentation().focus_handle().clone()
    }
}

impl Render for CodeEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.apply_settings(window, cx);
        let theme = Theme::of(cx).clone();
        let content = theme.surface(Surface::Content);
        let style = editor_style(&theme, Surface::Content);
        self.state.update(cx, |state, _| {
            state.set_editor_style(style);
            state.set_editor_paddings(Edges {
                top: size::TIGHT_GAP,
                right: size::CELL_PADDING,
                bottom: size::TIGHT_GAP,
                left: px(0.),
            });
            state.on_context_menu(text_menu());
        });
        let find_bar = self.find_bar(cx);
        let popup = self.popup.as_ref().and_then(|popup| {
            let anchor = popup.replace_from..popup.replace_from;
            let bounds = self.state.read(cx).range_to_bounds(&anchor)?;
            let editor = cx.entity().downgrade();
            let list = CompletionPopup::new(popup.items.clone(), popup.selected, {
                move |index, window, cx| {
                    let _ = editor.update(cx, |editor, cx| editor.accept(index, window, cx));
                }
            });
            Some(
                deferred(
                    anchored()
                        .position(point(bounds.left(), bounds.bottom()))
                        .anchor(Anchor::TopLeft)
                        .snap_to_window_with_margin(size::TAB_PADDING)
                        .child(list),
                )
                .with_priority(POPUP_PRIORITY),
            )
        });

        div()
            .key_context(CONTEXT)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(content.background)
            .font_family(theme.code_font.clone())
            .text_size(size::editor_font(cx))
            .line_height(size::editor_line(cx))
            .text_color(content.text)
            .on_action(cx.listener(|this, _: &Search, window, cx| {
                this.open_find(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Replace, window, cx| {
                this.open_find(true, window, cx);
            }))
            .when_some(find_bar, |this, bar| this.child(bar))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event, _, cx| this.follow_link(event, cx)),
                    )
                    .on_action(cx.listener(|this, _: &ShowCompletion, window, cx| {
                        this.show_completion(window, cx);
                    }))
                    .capture_action(cx.listener(|this, _: &Undo, _, _| this.inserting = true))
                    .capture_action(cx.listener(|this, _: &Redo, _, _| this.inserting = true))
                    .capture_action(cx.listener(|this, _: &Paste, _, _| this.inserting = true))
                    .capture_action(cx.listener(|this, action: &Enter, window, cx| {
                        if !action.secondary {
                            this.accept_selected(window, cx);
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                        this.accept_selected(window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &ToggleLineComment, window, cx| {
                        this.comment(false, window, cx);
                    }))
                    .on_action(cx.listener(|this, _: &ToggleBlockComment, window, cx| {
                        this.comment(true, window, cx);
                    }))
                    .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                        if this.dismiss_completion(cx) || this.close_find(window, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                        if this.popup.is_some() {
                            cx.stop_propagation();
                            this.step(false, cx);
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                        if this.popup.is_some() {
                            cx.stop_propagation();
                            this.step(true, cx);
                        }
                    }))
                    .child(
                        Editor::new(&self.state).with_line_number_renderer(LineNumbers {
                            color: theme.palette.null_text,
                            size: size::editor_small_font(cx),
                            gutter: size::gutter(cx),
                        }),
                    ),
            )
            .when_some(popup, |this, popup| this.child(popup))
    }
}
