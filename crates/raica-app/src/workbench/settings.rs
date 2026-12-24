use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Subscription, WeakEntity, Window, div,
};
use raica_domain::{
    Accent, CORNER_RADII, Density, EDITOR_FONT_SIZES, GRID_FONT_SIZES, GridFont, GridLines,
    INTERFACE_FONT_SIZES, KeywordCase, Language, LineSpacing, NULL_TEXT_LIMIT, ROWS_PER_LOAD,
    Settings, TAB_WIDTHS, ThemeChoice, TreeSide,
};
use raica_ui::{
    Button, Checkbox, Dialog, Form, InputEvent, InputState, Segmented, Select, TextField,
    WindowExt as _, code_families, interface_families,
    theme::{Surface, Theme, accent_color, settings, size},
};

use crate::{
    i18n::{self, tr},
    workbench::Workbench,
};

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Appearance,
    Tree,
    Editor,
    Grid,
    Window,
}

impl Section {
    const ALL: [Self; 5] = [
        Self::Appearance,
        Self::Tree,
        Self::Editor,
        Self::Grid,
        Self::Window,
    ];
}

fn change(
    shell: &WeakEntity<Workbench>,
    window: &mut Window,
    cx: &mut App,
    edit: impl FnOnce(&mut Settings),
) {
    let mut chosen = settings(cx).clone();
    edit(&mut chosen);
    shell
        .update(cx, |shell, cx| shell.change_settings(chosen, window, cx))
        .ok();
}

struct SettingsForm {
    shell: WeakEntity<Workbench>,
    section: Section,
    null_text: Entity<InputState>,
    fonts: Vec<SharedString>,
    code_fonts: Vec<SharedString>,
    _subscription: Subscription,
}

impl SettingsForm {
    fn new(shell: WeakEntity<Workbench>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shown = settings(cx).grid.null_text.clone();
        let null_text = cx.new(|cx| InputState::new(window, cx).default_value(shown));
        let subscription = cx.subscribe_in(&null_text, window, |form, input, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let typed: String = input
                    .read(cx)
                    .value()
                    .chars()
                    .take(NULL_TEXT_LIMIT)
                    .collect();
                change(&form.shell, window, cx, |chosen| {
                    chosen.grid.null_text = typed
                });
            }
        });
        Self {
            shell,
            section: Section::Appearance,
            null_text,
            fonts: interface_families(cx),
            code_fonts: code_families(cx),
            _subscription: subscription,
        }
    }

    fn restore(&mut self, only: Option<Section>, window: &mut Window, cx: &mut Context<Self>) {
        let defaults = Settings::default();
        if matches!(only, None | Some(Section::Appearance)) {
            self.shell
                .update(cx, |shell, cx| {
                    shell.set_theme(ThemeChoice::default(), window, cx)
                })
                .ok();
        }
        change(&self.shell, window, cx, |chosen| match only {
            None => *chosen = defaults,
            Some(Section::Appearance) => chosen.interface = defaults.interface,
            Some(Section::Tree) => chosen.tree = defaults.tree,
            Some(Section::Editor) => chosen.editor = defaults.editor,
            Some(Section::Grid) => chosen.grid = defaults.grid,
            Some(Section::Window) => chosen.window = defaults.window,
        });
        if matches!(only, None | Some(Section::Grid)) {
            let shown = settings(cx).grid.null_text.clone();
            self.null_text
                .update(cx, |input, cx| input.set_value(shown, window, cx));
        }
        cx.notify();
    }

    fn segments<T: Copy + PartialEq + 'static, L: Into<SharedString>>(
        &self,
        id: &'static str,
        choices: impl IntoIterator<Item = (T, L)>,
        current: T,
        set: fn(&mut Settings, T),
    ) -> Segmented {
        let (values, labels): (Vec<T>, Vec<L>) = choices.into_iter().unzip();
        let selected = values
            .iter()
            .position(|value| *value == current)
            .unwrap_or_default();
        let shell = self.shell.clone();
        labels
            .into_iter()
            .fold(Segmented::new(id), Segmented::item)
            .selected(selected)
            .on_select(move |index, window, cx| {
                if let Some(value) = values.get(index).copied() {
                    change(&shell, window, cx, |chosen| set(chosen, value));
                }
            })
    }

    fn size_select(
        &self,
        id: &'static str,
        sizes: std::ops::RangeInclusive<u8>,
        current: u8,
        set: fn(&mut Settings, u8),
        cx: &App,
    ) -> Select {
        let sizes: Vec<u8> = sizes.collect();
        let shell = self.shell.clone();
        Select::new(id)
            .width(size::select_narrow(cx))
            .options(sizes.iter().map(u8::to_string))
            .selected(sizes.iter().position(|size| *size == current))
            .on_select(move |index, window, cx| {
                if let Some(size) = sizes.get(index).copied() {
                    change(&shell, window, cx, |chosen| set(chosen, size));
                }
            })
    }

    fn font_select(
        &self,
        id: &'static str,
        families: &[SharedString],
        current: Option<&str>,
        set: fn(&mut Settings, Option<String>),
        cx: &App,
    ) -> Select {
        let mut families = families.to_vec();
        if let Some(current) = current
            && !families.iter().any(|family| family.as_ref() == current)
        {
            families.push(current.to_string().into());
        }
        let selected = match current {
            None => Some(0),
            Some(current) => families
                .iter()
                .position(|family| family.as_ref() == current)
                .map(|index| index + 1),
        };
        let options: Vec<SharedString> = std::iter::once(tr(cx).font_default().into())
            .chain(families.iter().cloned())
            .collect();
        let shell = self.shell.clone();
        Select::new(id)
            .width(size::select_connection(cx))
            .options(options)
            .selected(selected)
            .on_select(move |index, window, cx| {
                let family = index
                    .checked_sub(1)
                    .and_then(|index| families.get(index))
                    .map(ToString::to_string);
                change(&shell, window, cx, |chosen| set(chosen, family));
            })
    }

    fn flag(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        set: fn(&mut Settings, bool),
    ) -> Checkbox {
        let shell = self.shell.clone();
        Checkbox::new(id)
            .label(label)
            .checked(checked)
            .on_change(move |checked, window, cx| {
                change(&shell, window, cx, |chosen| set(chosen, checked));
            })
    }

    fn appearance(&self, form: Form, cx: &App) -> Form {
        let strings = tr(cx);
        let interface = &settings(cx).interface;
        let (theme, language) = self
            .shell
            .upgrade()
            .map(|shell| {
                let shell = shell.read(cx);
                (shell.theme, shell.language)
            })
            .unwrap_or_default();
        let shell = self.shell.clone();
        let themes = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark];
        let theme_choice = [
            strings.theme_system(),
            strings.theme_light(),
            strings.theme_dark(),
        ]
        .into_iter()
        .fold(Segmented::new("settings-theme"), Segmented::item)
        .selected(
            themes
                .iter()
                .position(|choice| *choice == theme)
                .unwrap_or_default(),
        )
        .on_select(move |index, window, cx| {
            shell
                .update(cx, |shell, cx| shell.set_theme(themes[index], window, cx))
                .ok();
        });
        let shell = self.shell.clone();
        let languages = [Language::English, Language::Vietnamese];
        let language_choice = languages
            .iter()
            .fold(Segmented::new("settings-language"), |choice, language| {
                choice.item(i18n::strings(*language).language_name())
            })
            .selected(
                languages
                    .iter()
                    .position(|choice| *choice == language)
                    .unwrap_or_default(),
            )
            .on_select(move |index, _, cx| {
                shell
                    .update(cx, |shell, cx| shell.set_language(languages[index], cx))
                    .ok();
            });
        let shell = self.shell.clone();
        let accent = Accent::ALL
            .iter()
            .fold(Segmented::new("settings-accent"), |choice, accent| {
                choice.swatch(accent_color(*accent, cx))
            })
            .selected(
                Accent::ALL
                    .iter()
                    .position(|choice| *choice == interface.accent)
                    .unwrap_or_default(),
            )
            .on_select(move |index, window, cx| {
                change(&shell, window, cx, |chosen| {
                    chosen.interface.accent = Accent::ALL[index]
                });
            });
        let [compact, comfortable] = strings.densities();
        form.row(strings.theme(), theme_choice)
            .row(strings.language(), language_choice)
            .row(strings.accent_colour(), accent)
            .row(
                strings.font(),
                self.font_select(
                    "settings-font",
                    &self.fonts,
                    interface.font.as_deref(),
                    |chosen, font| chosen.interface.font = font,
                    cx,
                ),
            )
            .row(
                strings.text_size(),
                self.size_select(
                    "settings-font-size",
                    INTERFACE_FONT_SIZES,
                    interface.font_size,
                    |chosen, size| chosen.interface.font_size = size,
                    cx,
                ),
            )
            .row(
                strings.density(),
                self.segments(
                    "settings-density",
                    [
                        (Density::Compact, compact),
                        (Density::Comfortable, comfortable),
                    ],
                    interface.density,
                    |chosen, density| chosen.interface.density = density,
                ),
            )
            .row(
                strings.corners(),
                self.segments(
                    "settings-corners",
                    CORNER_RADII.map(|radius| (radius, radius.to_string())),
                    interface.radius,
                    |chosen, radius| chosen.interface.radius = radius,
                ),
            )
    }

    fn tree(&self, form: Form, cx: &App) -> Form {
        let strings = tr(cx);
        let tree = &settings(cx).tree;
        let [left, right] = strings.tree_sides();
        form.row(
            strings.text_size(),
            self.size_select(
                "settings-tree-size",
                INTERFACE_FONT_SIZES,
                tree.font_size,
                |chosen, size| chosen.tree.font_size = size,
                cx,
            ),
        )
        .row(
            strings.tree_side(),
            self.segments(
                "settings-tree-side",
                [(TreeSide::Left, left), (TreeSide::Right, right)],
                tree.side,
                |chosen, side| chosen.tree.side = side,
            ),
        )
        .unlabeled(self.flag(
            "settings-row-counts",
            strings.row_counts(),
            tree.row_counts,
            |chosen, shown| chosen.tree.row_counts = shown,
        ))
    }

    fn editor(&self, form: Form, cx: &App) -> Form {
        let strings = tr(cx);
        let editor = &settings(cx).editor;
        let [tight, medium, loose] = strings.line_spacings();
        let [upper, lower, keep] = strings.keyword_cases();
        form.row(
            strings.font(),
            self.font_select(
                "settings-code-font",
                &self.code_fonts,
                editor.font.as_deref(),
                |chosen, font| chosen.editor.font = font,
                cx,
            ),
        )
        .row(
            strings.text_size(),
            self.size_select(
                "settings-code-size",
                EDITOR_FONT_SIZES,
                editor.font_size,
                |chosen, size| chosen.editor.font_size = size,
                cx,
            ),
        )
        .row(
            strings.line_spacing(),
            self.segments(
                "settings-spacing",
                [
                    (LineSpacing::Tight, tight),
                    (LineSpacing::Medium, medium),
                    (LineSpacing::Loose, loose),
                ],
                editor.spacing,
                |chosen, spacing| chosen.editor.spacing = spacing,
            ),
        )
        .row(
            strings.tab_width(),
            self.segments(
                "settings-tab-width",
                TAB_WIDTHS.map(|width| (width, width.to_string())),
                editor.tab_width,
                |chosen, width| chosen.editor.tab_width = width,
            ),
        )
        .row(
            strings.keyword_case(),
            self.segments(
                "settings-keyword-case",
                [
                    (KeywordCase::Upper, upper),
                    (KeywordCase::Lower, lower),
                    (KeywordCase::Keep, keep),
                ],
                editor.keyword_case,
                |chosen, case| chosen.editor.keyword_case = case,
            ),
        )
        .unlabeled(self.flag(
            "settings-wrap",
            strings.wrap_lines(),
            editor.wrap,
            |chosen, wrap| chosen.editor.wrap = wrap,
        ))
        .unlabeled(self.flag(
            "settings-line-numbers",
            strings.line_numbers(),
            editor.line_numbers,
            |chosen, shown| chosen.editor.line_numbers = shown,
        ))
        .unlabeled(self.flag(
            "settings-suggest",
            strings.suggest_while_typing(),
            editor.suggest,
            |chosen, suggest| chosen.editor.suggest = suggest,
        ))
    }

    fn grid(&self, form: Form, cx: &App) -> Form {
        let strings = tr(cx);
        let grid = &settings(cx).grid;
        let [interface, code] = strings.grid_fonts();
        let [compact, comfortable] = strings.densities();
        let [both, horizontal, none] = strings.grid_line_choices();
        form.row(
            strings.font(),
            self.segments(
                "settings-grid-font",
                [(GridFont::Interface, interface), (GridFont::Code, code)],
                grid.font,
                |chosen, font| chosen.grid.font = font,
            ),
        )
        .row(
            strings.text_size(),
            self.size_select(
                "settings-grid-size",
                GRID_FONT_SIZES,
                grid.font_size,
                |chosen, size| chosen.grid.font_size = size,
                cx,
            ),
        )
        .row(
            strings.row_density(),
            self.segments(
                "settings-row-density",
                [
                    (Density::Compact, compact),
                    (Density::Comfortable, comfortable),
                ],
                grid.density,
                |chosen, density| chosen.grid.density = density,
            ),
        )
        .row(
            strings.grid_lines(),
            self.segments(
                "settings-grid-lines",
                [
                    (GridLines::Both, both),
                    (GridLines::Horizontal, horizontal),
                    (GridLines::None, none),
                ],
                grid.lines,
                |chosen, lines| chosen.grid.lines = lines,
            ),
        )
        .row(
            strings.null_text(),
            div()
                .w(size::select_wide(cx))
                .child(TextField::new(&self.null_text)),
        )
        .row(
            strings.rows_per_load(),
            self.segments(
                "settings-rows",
                ROWS_PER_LOAD.map(|rows| (rows, strings.number(u64::from(rows)))),
                grid.rows_per_load,
                |chosen, rows| chosen.grid.rows_per_load = rows,
            ),
        )
        .unlabeled(self.flag(
            "settings-stripes",
            strings.striped_rows(),
            grid.stripes,
            |chosen, stripes| chosen.grid.stripes = stripes,
        ))
    }

    fn window(&self, form: Form, cx: &App) -> Form {
        let strings = tr(cx);
        let window = &settings(cx).window;
        let secondary = Theme::of(cx).surface(Surface::Content).secondary;
        form.unlabeled(self.flag(
            "settings-status-bar",
            strings.show_status_bar(),
            window.status_bar,
            |chosen, shown| chosen.window.status_bar = shown,
        ))
        .unlabeled(div().text_color(secondary).child(strings.status_bar_note()))
        .unlabeled(self.flag(
            "settings-reopen-tabs",
            strings.reopen_tabs(),
            window.reopen_tabs,
            |chosen, reopen| chosen.window.reopen_tabs = reopen,
        ))
    }
}

impl Render for SettingsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = Theme::of(cx).surface(Surface::Content).border;
        let names = tr(cx).settings_sections();
        let rail = Section::ALL.iter().zip(names).enumerate().fold(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(size::TIGHT_GAP)
                .w(size::settings_rail(cx))
                .pr(size::GAP)
                .border_r_1()
                .border_color(border),
            |rail, (index, (section, name))| {
                let section = *section;
                rail.child(
                    Button::new(("settings-section", index))
                        .ghost()
                        .leading()
                        .label(name)
                        .selected(self.section == section)
                        .on_click(cx.listener(move |form, _, _, cx| {
                            form.section = section;
                            cx.notify();
                        })),
                )
            },
        );
        let form = Form::new().label_width(size::settings_label(cx));
        let form = match self.section {
            Section::Appearance => self.appearance(form, cx),
            Section::Tree => self.tree(form, cx),
            Section::Editor => self.editor(form, cx),
            Section::Grid => self.grid(form, cx),
            Section::Window => self.window(form, cx),
        };
        div()
            .flex()
            .gap(size::PANEL_PADDING)
            .min_h(size::settings_height(cx))
            .child(rail)
            .child(div().flex_1().min_w_0().child(form))
    }
}

impl Workbench {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_dialog(cx) {
            return;
        }
        let shell = cx.weak_entity();
        let form = cx.new(|cx| SettingsForm::new(shell, window, cx));
        window.open_dialog(cx, move |dialog: Dialog, _, cx| {
            let strings = tr(cx);
            let everything = form.clone();
            let section = form.clone();
            dialog
                .title(strings.settings_title())
                .width(size::settings_width(cx))
                .on_confirm(|_, _| true)
                .child(form.clone())
                .footer_start(
                    Button::new("settings-restore-all")
                        .label(strings.restore_all())
                        .on_click(move |_, window, cx| {
                            everything.update(cx, |form, cx| form.restore(None, window, cx))
                        }),
                )
                .footer(
                    Button::new("settings-restore")
                        .label(strings.restore_section())
                        .on_click(move |_, window, cx| {
                            section
                                .update(cx, |form, cx| form.restore(Some(form.section), window, cx))
                        }),
                )
                .footer(
                    Button::new("settings-close")
                        .primary()
                        .label(strings.close())
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
        });
    }
}
