mod components;
mod connection;
mod data;

use std::rc::Rc;

use gpui::{
    App, AppContext as _, Bounds, Context, Entity, InteractiveElement, IntoElement, KeyBinding,
    ParentElement, Render, SharedString, Styled, Subscription, Window, actions, div, px,
    size as window_size,
};
use raica_ui::{
    Assets, Badge, Breadcrumb, Button, CellPosition, CodeEditor, Copy, DataTable, DataTableEvent,
    IconName, InputEvent, InputState, Menu, MenuItem, Pane, Panel, Rail, Segmented, Select,
    Separator, SidePanel, Split, StatusBar, Tab, TabStrip, TextArea, TextField, TextareaState,
    TitleBar, Toolbar, TreeEvent, TreeView, WindowExt as _, theme,
    theme::{Appearance, Surface, Theme, Tone, size},
};

use data::{Schema, Totals, Users};

actions!(gallery, [TogglePanel]);

struct Page {
    label: &'static str,
    icon: IconName,
    pinned: bool,
    dirty: bool,
    tone: Option<Tone>,
    kind: PageKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PageKind {
    Data,
    Script,
    Components,
}

struct Gallery {
    tree: Entity<TreeView>,
    tree_filter: Entity<InputState>,
    condition: Entity<InputState>,
    fetch: Entity<InputState>,
    table: Entity<DataTable<Users>>,
    totals: Entity<DataTable<Totals>>,
    editor: Entity<CodeEditor>,
    value: Entity<TextareaState>,
    pages: Vec<Page>,
    page: usize,
    results: Vec<(&'static str, bool)>,
    result: usize,
    view: usize,
    panel: bool,
    panel_tab: usize,
    message: SharedString,
    _subscriptions: Vec<Subscription>,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let tree = cx.new(TreeView::new);
        let gallery = cx.entity().downgrade();
        tree.update(cx, |tree, cx| {
            tree.set_nodes(data::navigator(""), cx);
            tree.set_selected(Some("users".into()), cx);
            tree.set_menu(move |id, menu, _, _| {
                let gallery = gallery.clone();
                let name = id.clone();
                menu.item(
                    MenuItem::new("View Data")
                        .icon(IconName::Table)
                        .shortcut("Enter")
                        .on_select(move |_, cx| {
                            let _ = gallery.update(cx, |gallery, cx| {
                                gallery.message = format!("Open {name}").into();
                                cx.notify();
                            });
                        }),
                )
                .submenu(
                    "Generate SQL",
                    Menu::new()
                        .entry("SELECT", |_, _| {})
                        .entry("INSERT", |_, _| {})
                        .submenu("DDL", Menu::new().entry("CREATE", |_, _| {})),
                )
                .separator()
                .item(
                    MenuItem::new("Refresh")
                        .icon(IconName::Refresh)
                        .shortcut("F5"),
                )
                .item(MenuItem::new("Delete").icon(IconName::Trash).danger())
                .item(MenuItem::new("Rename").disabled(true))
                .note("Read-only connection")
            });
        });
        let tree_filter = cx.new(|cx| InputState::new(window, cx).placeholder("Filter objects"));
        let condition = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("SQL condition, Ctrl+Space")
                .default_value("created_at > '2026-12-01'")
        });
        let fetch = cx.new(|cx| InputState::new(window, cx).default_value("200"));
        let table = cx.new(|cx| DataTable::new(Users::default(), cx));
        let totals = cx.new(|cx| DataTable::new(Totals, cx));
        let editor = cx.new(|cx| CodeEditor::new(data::highlight, window, cx));
        editor.update(cx, |editor, cx| {
            editor.set_completion_source(Rc::new(Schema));
            editor.state().update(cx, |state, cx| {
                state.set_value(data::SCRIPT, window, cx);
            });
            editor.set_current_lines(Some(0..7), cx);
        });
        let value = cx.new(|cx| TextareaState::new(window, cx));
        let owner = cx.entity().downgrade();
        table.update(cx, |table, _| {
            table.set_header_menu(|column, menu, _, _| {
                menu.entry(format!("Sort by column {}", column + 1), |_, _| {})
            });
            table.set_cell_menu(move |cell, menu, _, cx| cell_menu(&owner, cell, menu, cx));
        });
        table.update(cx, |table, cx| {
            table.select(CellPosition { row: 3, column: 4 }, cx);
        });

        let subscriptions = vec![
            cx.subscribe_in(&table, window, Self::on_table),
            cx.subscribe_in(&tree, window, |gallery, _, event: &TreeEvent, _, cx| {
                gallery.message = format!("{event:?}").into();
                cx.notify();
            }),
            cx.subscribe_in(&tree_filter, window, |gallery, filter, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = filter.read(cx).value();
                    gallery
                        .tree
                        .update(cx, |tree, cx| tree.set_nodes(data::navigator(&text), cx));
                }
            }),
        ];

        let page = |label, icon, kind| Page {
            label,
            icon,
            pinned: false,
            dirty: false,
            tone: None,
            kind,
        };
        let mut pages = vec![
            page("users", IconName::Table, PageKind::Data),
            page("<shop-dev> Script", IconName::Terminal, PageKind::Script),
            page("Components", IconName::Dashboard, PageKind::Components),
            page("orders", IconName::Table, PageKind::Data),
        ];
        pages[3].tone = Some(Tone::Danger);
        pages[3].dirty = true;

        let closing = cx.entity().downgrade();
        window.set_close_guard(cx, move |window, cx| {
            let unsaved = closing
                .upgrade()
                .is_some_and(|gallery| gallery.read(cx).pages.iter().any(|page| page.dirty));
            if unsaved && !window.has_dialog(cx) {
                window.open_dialog(cx, |dialog, _, _| {
                    dialog
                        .title("Unsaved changes")
                        .child("orders has unsaved changes.")
                        .footer(
                            Button::new("keep")
                                .label("Keep open")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .footer(
                            Button::new("discard")
                                .danger()
                                .label("Discard and close")
                                .on_click(|_, window, _| window.remove_window()),
                        )
                });
            }
            !unsaved
        });

        Self {
            tree,
            tree_filter,
            condition,
            fetch,
            table,
            totals,
            editor,
            value,
            pages,
            page: 0,
            results: vec![("orders(+)", true), ("users(+)", false), ("Output", false)],
            result: 1,
            view: 1,
            panel: false,
            panel_tab: 0,
            message: "PostgreSQL 16 · app@dev-db:5432/shop".into(),
            _subscriptions: subscriptions,
        }
    }

    fn on_table(
        &mut self,
        table: &Entity<DataTable<Users>>,
        event: &DataTableEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DataTableEvent::Activated(cell) => {
                if cell.column == 0 {
                    table.update(cx, |table, cx| {
                        table.show_refusal("The primary key cannot be edited", cx);
                    });
                } else {
                    table.update(cx, |table, cx| table.begin_edit(None, window, cx));
                }
            }
            DataTableEvent::EditCommitted { cell, value } => {
                let (cell, value) = (*cell, value.clone());
                table.update(cx, |table, cx| {
                    table.update_source(
                        |source| {
                            let number = if source.descending {
                                data::ROWS - cell.row
                            } else {
                                cell.row + 1
                            };
                            source.edits.insert((number, cell.column), value);
                        },
                        cx,
                    );
                });
            }
            DataTableEvent::HeaderClicked(0) => {
                table.update(cx, |table, cx| {
                    table.update_source(|source| source.descending = !source.descending, cx);
                });
            }
            DataTableEvent::SelectionChanged => {
                if let Some(text) = table
                    .read(cx)
                    .cursor()
                    .map(|_| table.read(cx).selected_text())
                {
                    self.value.update(cx, |value, cx| {
                        value.set_value(text, window, cx);
                    });
                }
            }
            DataTableEvent::HeaderClicked(_)
            | DataTableEvent::ColumnResized { .. }
            | DataTableEvent::EditCancelled(_)
            | DataTableEvent::LinkClicked(_)
            | DataTableEvent::ReachedEnd => {}
        }
        self.message = format!("{event:?}").into();
        cx.notify();
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let bar = |id: &'static str, icon: IconName| {
            Button::new(id).ghost().surface(Surface::Toolbar).icon(icon)
        };
        let dark = Theme::of(cx).appearance == Appearance::Dark;
        let prod = self.pages.get(self.page).and_then(|page| page.tone);
        let environment = match prod {
            Some(tone) => Badge::new("PROD").tone(tone).solid(),
            None => Badge::new("DEV").outline(),
        };
        TitleBar::new()
            .tone(prod)
            .always_show_controls(true)
            .child(
                bar("connect", IconName::Plug)
                    .tooltip("New connection  Ctrl+Shift+N")
                    .on_click(|_, window, cx| connection::open(window, cx)),
            )
            .child(bar("disconnect", IconName::Unplug).tooltip("Disconnect"))
            .child(Separator::new())
            .child(
                Select::new("connection")
                    .icon(IconName::Database)
                    .width(size::select_wide(cx))
                    .options(["shop-dev", "shop-staging", "shop-prod"])
                    .selected(Some(0)),
            )
            .child(
                Select::new("schema")
                    .icon(IconName::Folder)
                    .width(size::select_wide(cx))
                    .options(["shop · public", "shop · user"])
                    .selected(Some(0)),
            )
            .child(Separator::new())
            .child(bar("sql", IconName::Terminal).label("SQL"))
            .child(Separator::new())
            .child(
                Select::new("commit-mode")
                    .options(["Auto-commit", "Manual commit"])
                    .selected(Some(0)),
            )
            .child(
                bar("commit", IconName::Check)
                    .label("Commit")
                    .disabled(true),
            )
            .child(
                bar("rollback", IconName::Rollback)
                    .label("Rollback")
                    .disabled(true),
            )
            .child(Separator::new())
            .child(bar("read-only", IconName::Lock).tooltip("Read-only"))
            .end(environment)
            .end(
                bar(
                    "appearance",
                    if dark { IconName::Sun } else { IconName::Moon },
                )
                .tooltip("Theme")
                .on_click(|_, _, cx| {
                    let next = Theme::of(cx).appearance.toggled();
                    let settings = theme::settings(cx).clone();
                    theme::apply(next, settings, cx);
                }),
            )
    }

    fn navigator(&self) -> impl IntoElement + use<> {
        Panel::new(Surface::Navigator)
            .child(
                div().p(size::ICON_GAP).child(
                    TextField::new(&self.tree_filter)
                        .surface(Surface::Navigator)
                        .cleanable(),
                ),
            )
            .child(div().flex_1().min_h_0().child(self.tree.clone()))
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let select = cx.entity();
        let close = cx.entity();
        let pin = cx.entity();
        TabStrip::new("pages")
            .tabs(self.pages.iter().map(|page| {
                Tab::new(page.label)
                    .icon(page.icon)
                    .pinned(page.pinned)
                    .dirty(page.dirty)
                    .tone(page.tone)
                    .tooltip(format!("{} · shop-dev", page.label))
            }))
            .selected(Some(self.page))
            .on_select(move |index, _, cx| {
                select.update(cx, |this, cx| {
                    this.page = index;
                    cx.notify();
                });
            })
            .on_close(move |index, _, cx| {
                close.update(cx, |this, cx| {
                    if this.pages.len() > 1 && index < this.pages.len() {
                        this.pages.remove(index);
                        if this.page >= index {
                            this.page = this.page.saturating_sub(1);
                        }
                        cx.notify();
                    }
                });
            })
            .on_pin(move |index, _, cx| {
                pin.update(cx, |this, cx| {
                    if let Some(page) = this.pages.get_mut(index) {
                        page.pinned = !page.pinned;
                        cx.notify();
                    }
                });
            })
            .menu(|_, menu, _, _| menu.entry("Close Others", |_, _| {}))
    }

    fn filter_bar(&self) -> impl IntoElement + use<> {
        Toolbar::new(Surface::SubBar)
            .child(raica_ui::Icon::new(IconName::Filter))
            .child(div().flex_1().child(TextField::new(&self.condition).code()))
            .child(
                Button::new("remove-filter")
                    .ghost()
                    .square()
                    .surface(Surface::SubBar)
                    .icon(IconName::Close)
                    .tooltip("Remove filters"),
            )
            .child(
                Button::new("filter-history")
                    .ghost()
                    .square()
                    .surface(Surface::SubBar)
                    .icon(IconName::ChevronDown)
                    .tooltip("Filter history"),
            )
    }

    fn footer(&self, rows: &str, time: &str, cx: &App) -> impl IntoElement + use<> {
        let ghost = |id: &'static str, icon: IconName, tip: &'static str| {
            Button::new(id)
                .ghost()
                .surface(Surface::Footer)
                .icon(icon)
                .tooltip(tip)
        };
        let off = |id: &'static str, icon: IconName, label: &'static str| {
            Button::new(id)
                .ghost()
                .surface(Surface::Footer)
                .icon(icon)
                .label(label)
                .disabled(true)
        };
        let separator = || Separator::new().surface(Surface::Footer);
        Toolbar::new(Surface::Footer)
            .child(ghost("refresh", IconName::Refresh, "Refresh  F5"))
            .child(separator())
            .child(off("save", IconName::Save, "Save"))
            .child(off("revert", IconName::Rollback, "Cancel"))
            .child(off("script", IconName::File, "Script"))
            .child(separator())
            .child(ghost("add-row", IconName::Plus, "Add row  Alt+Insert"))
            .child(ghost("copy-row", IconName::Copy, "Duplicate row"))
            .child(ghost(
                "delete-row",
                IconName::Remove,
                "Delete row  Alt+Delete",
            ))
            .child(separator())
            .child(ghost("first", IconName::ChevronsLeft, "First row"))
            .child(ghost("next", IconName::ChevronRight, "Fetch next page"))
            .child(ghost("all", IconName::ChevronsRight, "Fetch all"))
            .child(separator())
            .child(
                Button::new("export")
                    .ghost()
                    .surface(Surface::Footer)
                    .icon(IconName::Upload)
                    .label("Export"),
            )
            .child(
                TextField::new(&self.fetch)
                    .width(size::gutter(cx) * 1.6)
                    .align_right(),
            )
            .child(
                Button::new("row-count")
                    .ghost()
                    .surface(Surface::Footer)
                    .label("Row count"),
            )
            .end(div().child(format!("{rows} row(s) fetched · {time}")))
    }

    fn data_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let segment = cx.entity();
        let panel_tab = cx.entity();
        let panel_close = cx.entity();
        let header = Toolbar::new(Surface::SubBar)
            .child(
                Segmented::new("view")
                    .item("Properties")
                    .item("Data")
                    .item("ER Diagram")
                    .selected(self.view)
                    .on_select(move |index, _, cx| {
                        segment.update(cx, |this, cx| {
                            this.view = index;
                            cx.notify();
                        });
                    }),
            )
            .child(div().w(size::INDENT - size::BAR_GAP * 2.))
            .child(
                Breadcrumb::new("path")
                    .item(None, "shop-dev")
                    .item(None, "shop")
                    .item(None, "public")
                    .item(None, "Tables")
                    .item(None, "users")
                    .on_select(|_, _, _| {}),
            );
        let side = SidePanel::new("value-panel")
            .segment("Value")
            .segment("Grouping")
            .segment("Calc")
            .selected(self.panel_tab)
            .on_select(move |index, _, cx| {
                panel_tab.update(cx, |this, cx| {
                    this.panel_tab = index;
                    cx.notify();
                });
            })
            .on_close(move |_, cx| {
                panel_close.update(cx, |this, cx| {
                    this.panel = false;
                    cx.notify();
                });
            })
            .child("status · text")
            .child(TextArea::new(&self.value).height(px(150.)))
            .child(
                div()
                    .flex()
                    .gap(size::GAP)
                    .child(Button::new("apply").primary().label("Apply"))
                    .child(Button::new("set-null").label("Set NULL")),
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(self.filter_bar())
            .child(
                div().flex_1().min_h_0().child(
                    Split::horizontal("data-split")
                        .pane(Pane::new().child(self.table.clone()))
                        .pane(
                            Pane::new()
                                .size(size::panel_width(cx))
                                .size_range(px(200.)..px(500.))
                                .visible(self.panel)
                                .child(side),
                        ),
                ),
            )
            .child(self.footer("200", "0.042s", cx))
    }

    fn script_page(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let select = cx.entity();
        let pin = cx.entity();
        let close = cx.entity();
        let run = |id: &'static str, icon: IconName, tip: &'static str| {
            Button::new(id)
                .ghost()
                .square()
                .surface(Surface::Frame)
                .icon(icon)
                .tooltip(tip)
        };
        let editor = div()
            .flex()
            .size_full()
            .child(
                Rail::new()
                    .child(run("run", IconName::Play, "Execute statement  Ctrl+Enter"))
                    .child(run(
                        "run-new",
                        IconName::PlayScript,
                        "Execute in new tab  Ctrl+\\",
                    ))
                    .child(run("run-all", IconName::Terminal, "Execute script  Alt+X")),
            )
            .child(div().flex_1().min_w_0().child(self.editor.clone()));
        let results = TabStrip::new("results")
            .tabs(
                self.results
                    .iter()
                    .map(|(label, pinned)| Tab::new(*label).icon(IconName::Table).pinned(*pinned)),
            )
            .selected(Some(self.result))
            .on_select(move |index, _, cx| {
                select.update(cx, |this, cx| {
                    this.result = index;
                    cx.notify();
                });
            })
            .on_pin(move |index, _, cx| {
                pin.update(cx, |this, cx| {
                    if let Some(result) = this.results.get_mut(index) {
                        result.1 = !result.1;
                        cx.notify();
                    }
                });
            })
            .on_close(move |index, _, cx| {
                close.update(cx, |this, cx| {
                    if this.results.len() > 1 && index < this.results.len() {
                        this.results.remove(index);
                        this.result = this.result.min(this.results.len() - 1);
                        cx.notify();
                    }
                });
            });
        let output = div()
            .flex()
            .flex_col()
            .size_full()
            .child(results)
            .child(self.filter_bar())
            .child(div().flex_1().min_h_0().child(self.totals.clone()))
            .child(self.footer("13", "0.118s", cx));
        Split::vertical("script-split")
            .pane(Pane::new().size(px(200.)).child(editor))
            .pane(Pane::new().child(output))
    }
}

fn cell_menu(
    gallery: &gpui::WeakEntity<Gallery>,
    cell: CellPosition,
    menu: Menu,
    cx: &mut App,
) -> Menu {
    let Some(entity) = gallery.upgrade() else {
        return menu;
    };
    let table = entity.read(cx).table.clone();
    let value = table.read(cx).selected_text();
    let edit = table.clone();
    let panels = gallery.clone();
    menu.action("Copy", Box::new(Copy))
        .item(MenuItem::new("Advanced Copy"))
        .item(MenuItem::new("Paste").shortcut("Ctrl+V"))
        .separator()
        .submenu(
            "Filter",
            Menu::new()
                .entry(format!("status = '{value}'"), |_, _| {})
                .entry(format!("status <> '{value}'"), |_, _| {})
                .entry("status IS NULL", |_, _| {})
                .entry("status IS NOT NULL", |_, _| {})
                .separator()
                .entry("Custom…", |_, _| {}),
        )
        .submenu("Order", Menu::new().entry("Ascending", |_, _| {}))
        .item(
            MenuItem::new("Edit")
                .shortcut("Enter")
                .on_select(move |window, cx| {
                    edit.update(cx, |table, cx| {
                        table.select(cell, cx);
                        table.begin_edit(None, window, cx);
                    });
                }),
        )
        .separator()
        .item(
            MenuItem::new("Panels")
                .shortcut("F7")
                .on_select(move |_, cx| {
                    let _ = panels.update(cx, |gallery, cx| {
                        gallery.panel = !gallery.panel;
                        cx.notify();
                    });
                }),
        )
        .item(MenuItem::new("Export data").icon(IconName::Upload))
        .item(MenuItem::new("Generate SQL"))
        .item(MenuItem::new("Refresh").shortcut("F5"))
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let kind = self.pages.get(self.page).map(|page| page.kind);
        let body = match kind {
            Some(PageKind::Data) => self.data_page(cx).into_any_element(),
            Some(PageKind::Script) => self.script_page(cx).into_any_element(),
            Some(PageKind::Components) | None => components::showcase(cx).into_any_element(),
        };
        let navigator = self.navigator();
        let tabs = self.tabs(cx);
        div()
            .id("gallery")
            .flex()
            .flex_col()
            .size_full()
            .on_action(cx.listener(|this, _: &TogglePanel, _, cx| {
                this.panel = !this.panel;
                cx.notify();
            }))
            .child(self.title_bar(cx))
            .child(
                div().flex_1().min_h_0().child(
                    Split::horizontal("main-split")
                        .pane(
                            Pane::new()
                                .size(px(264.))
                                .size_range(px(160.)..px(600.))
                                .child(navigator),
                        )
                        .pane(
                            Pane::new()
                                .child(tabs)
                                .child(div().flex_1().min_h_0().child(body)),
                        ),
                ),
            )
            .child(
                StatusBar::new()
                    .child(self.message.clone())
                    .end(div().child("Connected")),
            )
    }
}

fn main() {
    let appearance = if std::env::args().any(|argument| argument == "--dark") {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            if let Err(error) = raica_ui::init(appearance, cx) {
                eprintln!("could not load fonts: {error}");
            }
            cx.bind_keys([KeyBinding::new("f7", TogglePanel, None)]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, window_size(px(1440.), px(900.)), cx);
            let options = raica_ui::window_options("raica-gallery", "Raica gallery", bounds);
            raica_ui::open_window(options, cx, |window, cx| {
                cx.new(|cx| Gallery::new(window, cx))
            })
            .detach();
            cx.activate(true);
        });
}
