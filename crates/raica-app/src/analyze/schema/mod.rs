mod mysql;
mod postgres;
mod sqlite;

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use raica_domain::{
    Dialect, Error, Refusal, Result, Session,
    sql::{Kind, quote_identifier, tokens},
};

pub const OWN: char = '\u{1}';
pub const OWN_IN_STRING: char = '\u{2}';

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    DropView,
    DropForeignKey,
    DropKey,
    CreateTable,
    AddColumn,
    AlterColumn,
    DropColumn,
    AddKey,
    AddIndex,
    AddForeignKey,
    DropTable,
    CreateView,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub phase: Phase,
    pub rank: i32,
    pub sql: String,
}

impl Step {
    pub fn new(phase: Phase, sql: impl Into<String>) -> Self {
        Step {
            phase,
            rank: 0,
            sql: sql.into(),
        }
    }

    fn ranked(phase: Phase, rank: i32, sql: &str) -> Self {
        Step {
            phase,
            rank,
            sql: sql.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    UnsupportedTable,
    Rebuild,
    ColumnInUse,
    CannotAdd,
    Referenced,
    NeedsConversion,
    UsedByView(String),
    Generated,
    Sequence,
    AutoIncrement,
    Missing(String),
}

#[derive(Default)]
pub struct Schema {
    pub tables: Vec<Table>,
    pub views: Vec<View>,
    pub objects: HashSet<String>,
    pub casts: HashSet<(String, String)>,
    pub view_columns: Vec<(String, String, String)>,
}

impl Schema {
    fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|table| table.name == name)
    }

    fn view(&self, name: &str) -> Option<&View> {
        self.views.iter().find(|view| view.name == name)
    }
}

#[derive(Default)]
pub struct Table {
    pub name: String,
    pub qualified: String,
    pub create: String,
    pub options: String,
    pub columns: Vec<Column>,
    pub parts: Vec<Part>,
    pub points_at: Vec<String>,
    pub unsupported: bool,
}

pub struct Column {
    pub name: String,
    pub key: String,
    pub definition: String,
    pub compare: String,
    pub add: std::result::Result<String, Reason>,
    pub drop: std::result::Result<String, Reason>,
    pub shape: Shape,
}

pub enum Shape {
    Postgres(postgres::Shape),
    Mysql(mysql::Shape),
    Sqlite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    PrimaryKey,
    Unique,
    Check,
    Exclusion,
    Index,
    ForeignKey,
}

impl PartKind {
    fn phases(self) -> (Phase, Phase) {
        match self {
            PartKind::ForeignKey => (Phase::DropForeignKey, Phase::AddForeignKey),
            PartKind::Index => (Phase::DropKey, Phase::AddIndex),
            PartKind::PrimaryKey | PartKind::Unique | PartKind::Check | PartKind::Exclusion => {
                (Phase::DropKey, Phase::AddKey)
            }
        }
    }
}

pub struct Part {
    pub kind: PartKind,
    pub name: String,
    pub definition: String,
    pub compare: String,
    pub add: std::result::Result<String, Reason>,
    pub drop: std::result::Result<String, Reason>,
    pub columns: Vec<String>,
    pub references: Option<(String, Vec<String>)>,
    pub referable: bool,
}

impl Part {
    fn same_place(&self, other: &Part) -> bool {
        (self.kind == PartKind::Index) == (other.kind == PartKind::Index)
            && (self.kind == PartKind::ForeignKey) == (other.kind == PartKind::ForeignKey)
            && self.name == other.name
    }
}

pub struct View {
    pub name: String,
    pub definition: String,
    pub compare: String,
    pub create: String,
    pub drop: String,
    pub materialized: bool,
    pub mentions: HashSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Object {
    Table,
    Column,
    Part(PartKind),
    View,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Missing,
    Extra,
    Changed,
}

#[derive(Clone, Debug)]
pub struct Difference {
    pub object: Object,
    pub change: Change,
    pub table: String,
    pub name: String,
    pub source: Option<String>,
    pub target: Option<String>,
    pub steps: Vec<Step>,
    pub reason: Option<Reason>,
    pub destructive: bool,
}

impl Difference {
    fn new(object: Object, change: Change, table: &str, name: &str) -> Self {
        Difference {
            object,
            change,
            table: table.to_string(),
            name: name.to_string(),
            source: None,
            target: None,
            steps: Vec::new(),
            reason: None,
            destructive: false,
        }
    }

    fn shown(mut self, source: Option<&str>, target: Option<&str>) -> Self {
        self.source = source.map(str::to_string);
        self.target = target.map(str::to_string);
        self
    }

    fn step(mut self, phase: Phase, sql: &std::result::Result<String, Reason>) -> Self {
        match sql {
            Ok(sql) => self.steps.push(Step::new(phase, sql.clone())),
            Err(reason) => self.reason = Some(reason.clone()),
        }
        self
    }

    fn blocked(&mut self, reason: Reason) {
        self.steps.clear();
        self.reason = Some(reason);
    }

    fn settle(mut self) -> Self {
        if self.reason.is_some() {
            self.steps.clear();
        }
        self
    }

    pub fn ticked_by_default(&self) -> bool {
        !self.destructive && !self.steps.is_empty()
    }
}

pub struct Altered {
    pub steps: Vec<Step>,
    pub destructive: bool,
    pub retyped: bool,
}

pub async fn read(session: Arc<dyn Session>, schema: String) -> Result<Schema> {
    match session.engine().dialect() {
        Dialect::Postgres => postgres::read(session.as_ref(), &schema).await,
        Dialect::Mysql => mysql::read(session.as_ref(), &schema).await,
        Dialect::Sqlite => sqlite::read(session.as_ref()).await,
        Dialect::Oracle | Dialect::Mongo | Dialect::Redis => {
            Err(Error::Refused(Refusal::UnsupportedEngine(session.engine())))
        }
    }
}

pub fn diff(
    dialect: Dialect,
    source: &Schema,
    target: &Schema,
    target_schema: &str,
) -> Vec<Difference> {
    let comparison = Comparison {
        dialect,
        source,
        target,
        source_depths: depths(&source.views),
        target_depths: depths(&target.views),
    };
    let mut found = comparison.tables();
    found.extend(comparison.views());
    for difference in &mut found {
        comparison.check_references(difference);
        for step in &mut difference.steps {
            step.sql = without_blank_lines(&render(&step.sql, dialect, target_schema), dialect);
        }
        difference.source = difference.source.as_deref().map(unqualified);
        difference.target = difference.target.as_deref().map(unqualified);
    }
    found
}

pub fn script(differences: &[Difference], ticked: &[bool]) -> String {
    let mut steps: Vec<&Step> = differences
        .iter()
        .zip(ticked)
        .filter(|(_, ticked)| **ticked)
        .flat_map(|(difference, _)| &difference.steps)
        .collect();
    steps.sort_by_key(|step| (step.phase, step.rank));
    let mut written = HashSet::new();
    steps.retain(|step| written.insert(&step.sql));
    steps
        .into_iter()
        .map(|step| format!("{};", step.sql))
        .collect::<Vec<_>>()
        .join("\n\n")
}

struct Comparison<'a> {
    dialect: Dialect,
    source: &'a Schema,
    target: &'a Schema,
    source_depths: HashMap<&'a str, i32>,
    target_depths: HashMap<&'a str, i32>,
}

impl Comparison<'_> {
    fn tables(&self) -> Vec<Difference> {
        let mut found = Vec::new();
        for table in &self.source.tables {
            match self.target.table(&table.name) {
                None => found.push(self.missing_table(table)),
                Some(other) => found.extend(self.table(table, other)),
            }
        }
        for table in &self.target.tables {
            if self.source.table(&table.name).is_none() {
                found.push(self.extra_table(table));
            }
        }
        found
    }

    fn missing_table(&self, table: &Table) -> Difference {
        let mut difference =
            Difference::new(Object::Table, Change::Missing, &table.name, &table.name)
                .shown(Some(&table.create), None);
        difference
            .steps
            .push(Step::new(Phase::CreateTable, table.create.clone()));
        for part in &table.parts {
            let phase = match (part.kind, self.dialect) {
                (
                    PartKind::Index,
                    Dialect::Postgres
                    | Dialect::Sqlite
                    | Dialect::Oracle
                    | Dialect::Mongo
                    | Dialect::Redis,
                ) => Phase::AddIndex,
                (
                    PartKind::ForeignKey,
                    Dialect::Postgres
                    | Dialect::Mysql
                    | Dialect::Oracle
                    | Dialect::Mongo
                    | Dialect::Redis,
                ) => Phase::AddForeignKey,
                (PartKind::Index, Dialect::Mysql) | (PartKind::ForeignKey, Dialect::Sqlite) => {
                    continue;
                }
                (
                    PartKind::PrimaryKey | PartKind::Unique | PartKind::Check | PartKind::Exclusion,
                    _,
                ) => continue,
            };
            difference = difference.step(phase, &part.add);
        }
        if table.unsupported {
            difference.blocked(Reason::UnsupportedTable);
        }
        difference.settle()
    }

    fn extra_table(&self, table: &Table) -> Difference {
        let mut difference =
            Difference::new(Object::Table, Change::Extra, &table.name, &table.name)
                .shown(None, Some(&table.create));
        difference.destructive = true;
        let drops_foreign_keys_first = match self.dialect {
            Dialect::Postgres
            | Dialect::Mysql
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => true,
            Dialect::Sqlite => false,
        };
        for part in &table.parts {
            if part.kind == PartKind::ForeignKey && drops_foreign_keys_first {
                difference = difference.step(Phase::DropForeignKey, &part.drop);
            }
        }
        let rank = -self.depth(self.target, &table.name, &mut HashSet::new());
        difference.steps.push(Step::ranked(
            Phase::DropTable,
            rank,
            &format!("DROP TABLE {}", table.qualified),
        ));
        let kept_reference = !drops_foreign_keys_first
            && self.target.tables.iter().any(|other| {
                other.name != table.name
                    && self.source.table(&other.name).is_some()
                    && other
                        .points_at
                        .iter()
                        .any(|to| to.eq_ignore_ascii_case(&table.name))
            });
        if table.unsupported {
            difference.blocked(Reason::UnsupportedTable);
        } else if kept_reference {
            difference.blocked(Reason::Referenced);
        }
        difference.settle()
    }

    fn depth(&self, schema: &Schema, table: &str, seen: &mut HashSet<String>) -> i32 {
        if !seen.insert(table.to_string()) {
            return 0;
        }
        let deepest = schema
            .table(table)
            .into_iter()
            .flat_map(|table| &table.points_at)
            .filter(|to| *to != table && schema.table(to).is_some())
            .map(|to| self.depth(schema, to, seen) + 1)
            .max()
            .unwrap_or(0);
        seen.remove(table);
        deepest
    }

    fn table(&self, source: &Table, target: &Table) -> Vec<Difference> {
        let name = source.name.as_str();
        let mut found = Vec::new();
        if source.options != target.options {
            let mut difference = Difference::new(Object::Table, Change::Changed, name, name)
                .shown(Some(&source.options), Some(&target.options));
            difference.blocked(Reason::Rebuild);
            found.push(difference);
        }
        for column in &source.columns {
            match target.columns.iter().find(|other| other.key == column.key) {
                None => found.push(
                    Difference::new(Object::Column, Change::Missing, name, &column.name)
                        .shown(Some(&column.definition), None)
                        .step(Phase::AddColumn, &column.add)
                        .settle(),
                ),
                Some(other) if other.compare != column.compare => {
                    found.push(self.column(target, column, other));
                }
                Some(_) => {}
            }
        }
        for column in &target.columns {
            if !source.columns.iter().any(|other| other.key == column.key) {
                let mut difference =
                    Difference::new(Object::Column, Change::Extra, name, &column.name)
                        .shown(None, Some(&column.definition))
                        .step(Phase::DropColumn, &column.drop);
                difference.destructive = true;
                found.push(difference.settle());
            }
        }
        for part in &source.parts {
            match target.parts.iter().find(|other| other.same_place(part)) {
                None => found.push(
                    Difference::new(Object::Part(part.kind), Change::Missing, name, &part.name)
                        .shown(Some(&part.definition), None)
                        .step(part.kind.phases().1, &part.add)
                        .settle(),
                ),
                Some(other) if other.compare != part.compare => {
                    found.push(self.changed_part(target, part, other));
                }
                Some(_) => {}
            }
        }
        for part in &target.parts {
            if !source.parts.iter().any(|other| other.same_place(part)) {
                let mut difference =
                    Difference::new(Object::Part(part.kind), Change::Extra, name, &part.name)
                        .shown(None, Some(&part.definition))
                        .step(part.kind.phases().0, &part.drop);
                if part.referable {
                    difference
                        .steps
                        .extend(self.rebuild_foreign_keys(name, &part.columns));
                }
                found.push(difference.settle());
            }
        }
        if source.unsupported || target.unsupported {
            for difference in &mut found {
                difference.blocked(Reason::UnsupportedTable);
            }
        }
        found
    }

    fn column(&self, table: &Table, source: &Column, target: &Column) -> Difference {
        let mut difference =
            Difference::new(Object::Column, Change::Changed, &table.name, &source.name)
                .shown(Some(&source.definition), Some(&target.definition));
        let altered = match (&source.shape, &target.shape) {
            (Shape::Postgres(new), Shape::Postgres(old)) => {
                postgres::alter(&table.qualified, &source.name, new, old, &self.source.casts)
            }
            (Shape::Mysql(new), Shape::Mysql(old)) => {
                mysql::alter(&table.qualified, &source.definition, new, old)
            }
            _ => Err(Reason::Rebuild),
        };
        match altered {
            Ok(altered) => {
                difference.destructive = altered.destructive;
                difference.steps = altered.steps;
                if altered.retyped {
                    let columns = [target.name.clone()];
                    difference
                        .steps
                        .extend(self.rebuild_foreign_keys(&table.name, &columns));
                    self.rebuild_views(&mut difference, &table.name, &target.name);
                }
            }
            Err(reason) => difference.blocked(reason),
        }
        difference
    }

    fn changed_part(&self, table: &Table, source: &Part, target: &Part) -> Difference {
        let (dropping, adding) = source.kind.phases();
        let mut difference = Difference::new(
            Object::Part(source.kind),
            Change::Changed,
            &table.name,
            &source.name,
        )
        .shown(Some(&source.definition), Some(&target.definition));
        let replaces_in_one_statement = match self.dialect {
            Dialect::Mysql => true,
            Dialect::Postgres
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => false,
        };
        let one_statement = replaces_in_one_statement
            && matches!(source.kind, PartKind::PrimaryKey | PartKind::Index);
        match (&target.drop, &source.add) {
            (Ok(drop), Ok(add)) if one_statement => {
                let prefix = format!("ALTER TABLE {} ", table.qualified);
                let add = add.strip_prefix(&prefix).unwrap_or(add);
                difference
                    .steps
                    .push(Step::new(adding, format!("{drop}, {add}")));
            }
            (drop, add) => {
                difference = difference.step(dropping, drop).step(adding, add);
            }
        }
        if target.referable {
            difference
                .steps
                .extend(self.rebuild_foreign_keys(&table.name, &target.columns));
        }
        difference.settle()
    }

    fn rebuild_foreign_keys(&self, table: &str, columns: &[String]) -> Vec<Step> {
        let touched = |names: &[String]| names.iter().any(|name| columns.contains(name));
        let mut steps = Vec::new();
        for owner in &self.target.tables {
            let wanted = self.source.table(&owner.name);
            for key in &owner.parts {
                let Some((referenced, referenced_columns)) = &key.references else {
                    continue;
                };
                let involved = (owner.name == table && touched(&key.columns))
                    || (referenced == table && touched(referenced_columns));
                let kept = wanted.is_none_or(|wanted| {
                    wanted
                        .parts
                        .iter()
                        .any(|other| other.same_place(key) && other.compare == key.compare)
                });
                if let (true, true, Ok(drop), Ok(add)) = (involved, kept, &key.drop, &key.add) {
                    steps.push(Step::new(Phase::DropForeignKey, drop.clone()));
                    steps.push(Step::new(Phase::AddForeignKey, add.clone()));
                }
            }
        }
        steps
    }

    fn unchanged_view(&self, view: &View) -> bool {
        self.source
            .view(&view.name)
            .is_some_and(|other| other.compare == view.compare)
    }

    fn rebuild_views(&self, difference: &mut Difference, table: &str, column: &str) {
        let users = self
            .target
            .view_columns
            .iter()
            .filter(|(owner, used, _)| owner == table && used == column);
        for (_, _, name) in users {
            let Some(view) = self.target.view(name) else {
                difference.blocked(Reason::UsedByView(name.clone()));
                return;
            };
            if self.unchanged_view(view) {
                self.recreate(difference, view);
                for dependent in self.dependents(name) {
                    self.recreate(difference, dependent);
                }
            }
        }
    }

    fn drop_step(&self, view: &View) -> Step {
        let depth = self.target_depths.get(view.name.as_str()).copied();
        Step::ranked(Phase::DropView, -depth.unwrap_or(0), &view.drop)
    }

    fn create_step(&self, view: &View) -> Step {
        let depth = self.source_depths.get(view.name.as_str()).copied();
        Step::ranked(Phase::CreateView, depth.unwrap_or(0), &view.create)
    }

    fn recreate(&self, difference: &mut Difference, view: &View) {
        let Some(wanted) = self.source.view(&view.name) else {
            return;
        };
        difference.destructive |= view.materialized;
        difference.steps.push(self.drop_step(view));
        difference.steps.push(self.create_step(wanted));
    }

    fn views(&self) -> Vec<Difference> {
        let mut found = Vec::new();
        for view in &self.source.views {
            match self.target.view(&view.name) {
                None => {
                    let mut difference =
                        Difference::new(Object::View, Change::Missing, &view.name, &view.name)
                            .shown(Some(&view.definition), None);
                    difference.steps.push(self.create_step(view));
                    found.push(difference);
                }
                Some(other) if other.compare != view.compare => {
                    let mut difference =
                        Difference::new(Object::View, Change::Changed, &view.name, &view.name)
                            .shown(Some(&view.definition), Some(&other.definition));
                    difference.destructive = other.materialized;
                    difference.steps.push(self.drop_step(other));
                    difference.steps.push(self.create_step(view));
                    for dependent in self.dependents(&other.name) {
                        self.recreate(&mut difference, dependent);
                    }
                    found.push(difference);
                }
                Some(_) => {}
            }
        }
        for view in &self.target.views {
            if self.source.view(&view.name).is_none() {
                let mut difference =
                    Difference::new(Object::View, Change::Extra, &view.name, &view.name)
                        .shown(None, Some(&view.definition));
                difference.destructive = true;
                difference.steps.push(self.drop_step(view));
                found.push(difference);
            }
        }
        found
    }

    fn dependents(&self, name: &str) -> Vec<&View> {
        let mut reached = vec![name.to_lowercase()];
        let mut found: Vec<&View> = Vec::new();
        let mut next = 0;
        while next < reached.len() {
            for view in &self.target.views {
                let lower = view.name.to_lowercase();
                if view.mentions.contains(&reached[next])
                    && !reached.contains(&lower)
                    && self.unchanged_view(view)
                {
                    reached.push(lower);
                    found.push(view);
                }
            }
            next += 1;
        }
        found
    }

    fn check_references(&self, difference: &mut Difference) {
        let created = |name: &str| {
            self.source.tables.iter().any(|table| table.name == name)
                || self.source.views.iter().any(|view| view.name == name)
        };
        let missing = difference
            .steps
            .iter()
            .flat_map(|step| own_names(&step.sql, self.dialect))
            .find(|name| !self.target.objects.contains(name) && !created(name));
        let lists_every_object = match self.dialect {
            Dialect::Postgres => true,
            Dialect::Mysql
            | Dialect::Sqlite
            | Dialect::Oracle
            | Dialect::Mongo
            | Dialect::Redis => false,
        };
        if let Some(name) = missing
            && lists_every_object
        {
            difference.blocked(Reason::Missing(name));
        }
    }
}

fn depths(views: &[View]) -> HashMap<&str, i32> {
    let mut depths: HashMap<&str, i32> = views.iter().map(|view| (view.name.as_str(), 0)).collect();
    for _ in 0..views.len() {
        for view in views {
            let below = views
                .iter()
                .filter(|other| other.name != view.name)
                .filter(|other| view.mentions.contains(&other.name.to_lowercase()))
                .map(|other| depths[other.name.as_str()] + 1)
                .max()
                .unwrap_or(0);
            depths.insert(view.name.as_str(), below);
        }
    }
    depths
}

pub fn unquote(word: &str) -> String {
    let mut chars = word.chars();
    let close = match (chars.next(), chars.next_back()) {
        (Some('"'), Some('"')) => "\"",
        (Some('`'), Some('`')) => "`",
        (Some('\''), Some('\'')) => "'",
        (Some('['), Some(']')) => return chars.as_str().to_string(),
        _ => return word.to_string(),
    };
    chars.as_str().replace(&close.repeat(2), close)
}

pub fn mentions(text: &str, dialect: Dialect) -> HashSet<String> {
    tokens(text, dialect)
        .into_iter()
        .filter(|token| matches!(token.kind, Kind::Word | Kind::Quoted))
        .map(|token| unquote(&text[token.range]).to_lowercase())
        .collect()
}

pub fn mark(text: &str, dialect: Dialect, schema: &str) -> String {
    let found = tokens(text, dialect);
    let symbol = |index: usize, wanted: char| {
        found
            .get(index)
            .is_some_and(|token| token.kind == Kind::Symbol(wanted))
    };
    let mut replaced = Vec::new();
    for (index, token) in found.iter().enumerate() {
        let word = &text[token.range.clone()];
        let after_dot = index > 0 && symbol(index - 1, '.');
        if matches!(token.kind, Kind::Word | Kind::Quoted)
            && !word.starts_with('\'')
            && !after_dot
            && symbol(index + 1, '.')
            && unquote(word) == schema
        {
            replaced.push((token.range.clone(), OWN.to_string()));
        } else if token.kind == Kind::Quoted
            && word.starts_with('\'')
            && symbol(index + 1, ':')
            && symbol(index + 2, ':')
            && found
                .get(index + 3)
                .is_some_and(|next| text[next.range.clone()].eq_ignore_ascii_case("regclass"))
        {
            let inside = unquote(word);
            let inside = mark(&inside, dialect, schema).replace(OWN, &OWN_IN_STRING.to_string());
            replaced.push((
                token.range.clone(),
                format!("'{}'", inside.replace('\'', "''")),
            ));
        }
    }
    let mut marked = text.to_string();
    for (range, with) in replaced.into_iter().rev() {
        marked.replace_range(range, &with);
    }
    marked
}

fn own_names(sql: &str, dialect: Dialect) -> Vec<String> {
    let mut names = Vec::new();
    for (index, _) in sql.match_indices([OWN, OWN_IN_STRING]) {
        let rest = &sql[index + 1..];
        let Some(rest) = rest.strip_prefix('.') else {
            continue;
        };
        let first = tokens(rest, dialect).into_iter().next();
        let quoted = first
            .as_ref()
            .filter(|token| token.kind == Kind::Quoted && rest.starts_with(['"', '`']));
        let name = match quoted {
            Some(token) => unquote(&rest[token.range.clone()]),
            None => rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
                .collect(),
        };
        names.push(name);
    }
    names
}

fn render(sql: &str, dialect: Dialect, schema: &str) -> String {
    let quoted = quote_identifier(dialect, schema);
    sql.replace(OWN_IN_STRING, &quoted.replace('\'', "''"))
        .replace(OWN, &quoted)
}

fn unqualified(definition: &str) -> String {
    definition
        .replace(&format!("{OWN}."), "")
        .replace(&format!("{OWN_IN_STRING}."), "")
}

fn without_blank_lines(sql: &str, dialect: Dialect) -> String {
    let mut ends = vec![0];
    let mut starts = Vec::new();
    for token in tokens(sql, dialect) {
        starts.push(token.range.start);
        ends.push(token.range.end);
    }
    starts.push(sql.len());
    let mut tidy = sql.to_string();
    for (end, start) in ends.into_iter().zip(starts).rev() {
        let gap = &sql[end..start];
        if gap.matches('\n').count() > 1 {
            let lines: Vec<&str> = gap.split('\n').collect();
            let last = lines.len() - 1;
            let kept: Vec<&str> = lines
                .into_iter()
                .enumerate()
                .filter(|(index, line)| *index == 0 || *index == last || !line.trim().is_empty())
                .map(|(_, line)| line)
                .collect();
            tidy.replace_range(end..start, &kept.join("\n"));
        }
    }
    tidy
}
