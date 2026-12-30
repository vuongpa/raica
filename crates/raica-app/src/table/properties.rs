use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _,
};
use raica_domain::{ConstraintKind, TableKind, TableRef, TableStructure};
use raica_ui::{
    Button, Column, DataTable, Form, IconName, TableSource, TextArea, TextareaState,
    theme::{Theme, size},
};

use crate::i18n::{Strings, tr};

pub struct Rows {
    titles: Vec<SharedString>,
    rows: Vec<Vec<SharedString>>,
}

impl TableSource for Rows {
    fn column_count(&self) -> usize {
        self.titles.len()
    }

    fn column(&self, column: usize) -> Column {
        Column::new(self.titles[column].clone())
    }

    fn row_count(&self) -> usize {
        self.rows.len()
    }

    fn cell(&self, row: usize, column: usize) -> raica_ui::Cell {
        raica_ui::Cell::text(self.rows[row][column].clone())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Columns,
    Keys,
    ForeignKeys,
    References,
    Indexes,
    Ddl,
}

const SECTIONS: [Section; 6] = [
    Section::Columns,
    Section::Keys,
    Section::ForeignKeys,
    Section::References,
    Section::Indexes,
    Section::Ddl,
];

impl Section {
    fn label(self, strings: &dyn Strings) -> &'static str {
        match self {
            Section::Columns => strings.columns_folder(),
            Section::Keys => strings.keys_folder(),
            Section::ForeignKeys => strings.foreign_keys_folder(),
            Section::References => strings.references(),
            Section::Indexes => strings.indexes_folder(),
            Section::Ddl => "DDL",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Section::Columns => IconName::Columns,
            Section::Keys => IconName::Key,
            Section::ForeignKeys | Section::References => IconName::Link,
            Section::Indexes => IconName::Hash,
            Section::Ddl => IconName::Braces,
        }
    }
}

fn text(value: impl Into<SharedString>) -> SharedString {
    value.into()
}

fn qualified(table: &TableRef) -> String {
    if table.schema.is_empty() {
        table.name.clone()
    } else {
        format!("{}.{}", table.schema, table.name)
    }
}

fn section_rows(section: Section, structure: &TableStructure, strings: &dyn Strings) -> Rows {
    let yes = |flag: bool| text(if flag { strings.yes() } else { "" });
    match section {
        Section::Columns => Rows {
            titles: [
                strings.column(),
                strings.column_type(),
                strings.nullable(),
                strings.column_default(),
                strings.primary_key(),
            ]
            .map(text)
            .into(),
            rows: structure
                .columns
                .iter()
                .map(|column| {
                    vec![
                        text(column.name.clone()),
                        text(column.type_name.clone()),
                        yes(column.nullable),
                        text(column.default.clone().unwrap_or_default()),
                        yes(column.primary_key),
                    ]
                })
                .collect(),
        },
        Section::Keys => Rows {
            titles: [
                strings.name(),
                strings.column_type(),
                strings.column(),
                strings.definition(),
            ]
            .map(text)
            .into(),
            rows: structure
                .constraints
                .iter()
                .map(|constraint| {
                    let kind = match constraint.kind {
                        ConstraintKind::PrimaryKey => "PRIMARY KEY",
                        ConstraintKind::Unique => "UNIQUE",
                        ConstraintKind::Check => "CHECK",
                        ConstraintKind::Exclusion => "EXCLUDE",
                    };
                    vec![
                        text(constraint.name.clone()),
                        text(kind),
                        text(constraint.columns.join(", ")),
                        text(constraint.definition.clone().unwrap_or_default()),
                    ]
                })
                .collect(),
        },
        Section::ForeignKeys => Rows {
            titles: [
                strings.name(),
                strings.column(),
                strings.references(),
                strings.referenced_columns(),
            ]
            .map(text)
            .into(),
            rows: structure
                .foreign_keys
                .iter()
                .map(|key| {
                    vec![
                        text(key.name.clone()),
                        text(key.columns.join(", ")),
                        text(qualified(&key.referenced)),
                        text(key.referenced_columns.join(", ")),
                    ]
                })
                .collect(),
        },
        Section::References => Rows {
            titles: [
                strings.name(),
                strings.table(),
                strings.column(),
                strings.referenced_columns(),
            ]
            .map(text)
            .into(),
            rows: structure
                .references
                .iter()
                .map(|reference| {
                    vec![
                        text(reference.key.name.clone()),
                        text(qualified(&reference.table)),
                        text(reference.key.columns.join(", ")),
                        text(reference.key.referenced_columns.join(", ")),
                    ]
                })
                .collect(),
        },
        Section::Indexes => Rows {
            titles: [
                strings.name(),
                strings.column(),
                strings.unique(),
                strings.primary_key(),
            ]
            .map(text)
            .into(),
            rows: structure
                .indexes
                .iter()
                .map(|index| {
                    vec![
                        text(index.name.clone()),
                        text(index.columns.join(", ")),
                        yes(index.unique),
                        yes(index.primary),
                    ]
                })
                .collect(),
        },
        Section::Ddl => Rows {
            titles: Vec::new(),
            rows: Vec::new(),
        },
    }
}

pub struct Properties {
    structure: Option<TableStructure>,
    section: Section,
    list: Entity<DataTable<Rows>>,
    ddl: Entity<TextareaState>,
    stale: bool,
}

impl Properties {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let list = cx.new(|cx| {
            DataTable::new(
                Rows {
                    titles: Vec::new(),
                    rows: Vec::new(),
                },
                cx,
            )
        });
        let ddl = cx.new(|cx| TextareaState::new(window, cx));
        Self {
            structure: None,
            section: Section::Columns,
            list,
            ddl,
            stale: false,
        }
    }

    pub fn show(&mut self, structure: Option<TableStructure>, cx: &mut Context<Self>) {
        self.structure = structure;
        self.stale = true;
        cx.notify();
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let strings = tr(cx);
        let empty = TableStructure::default();
        let structure = self.structure.as_ref().unwrap_or(&empty);
        let rows = section_rows(self.section, structure, strings);
        let ddl = structure
            .ddl
            .clone()
            .unwrap_or_else(|| strings.no_ddl().to_string());
        self.list.update(cx, |list, cx| list.set_source(rows, cx));
        self.ddl
            .update(cx, |input, cx| input.set_value(ddl, window, cx));
    }
}

impl Render for Properties {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let strings = tr(cx);
        let border = Theme::of(cx).palette.strong_border;
        let entity = cx.entity();
        let tabs = SECTIONS.iter().enumerate().map(|(index, section)| {
            let section = *section;
            let entity = entity.clone();
            Button::new(("section", index))
                .dense()
                .ghost()
                .leading()
                .icon(section.icon())
                .label(section.label(strings))
                .selected(section == self.section)
                .width(size::form_label(cx) + size::PANEL_PADDING * 2.)
                .on_click(move |_, _, cx| {
                    entity.update(cx, |properties, cx| {
                        properties.section = section;
                        properties.stale = true;
                        cx.notify();
                    });
                })
        });
        div()
            .flex()
            .size_full()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(size::TIGHT_GAP)
                    .p(size::TIGHT_GAP)
                    .border_r_1()
                    .border_color(border)
                    .children(tabs),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(self.section == Section::Ddl, |this| {
                        this.child(TextArea::new(&self.ddl).code().bare().readonly(true))
                    })
                    .when(self.section != Section::Ddl, |this| {
                        this.child(self.list.clone())
                    }),
            )
    }
}

pub fn general(
    table: &TableRef,
    kind: TableKind,
    estimated_rows: Option<u64>,
    strings: &dyn Strings,
) -> Form {
    let kind = match kind {
        TableKind::Table => "TABLE",
        TableKind::View => "VIEW",
        TableKind::MaterializedView => "MATERIALIZED VIEW",
    };
    let mut form = Form::new()
        .dense()
        .row(strings.name(), div().child(table.name.clone()))
        .row("Schema", div().child(table.schema.clone()))
        .row(strings.column_type(), div().child(kind));
    if let Some(rows) = estimated_rows {
        form = form.row(strings.estimated_rows(), div().child(strings.number(rows)));
    }
    form
}
