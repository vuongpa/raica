use std::collections::HashSet;

use raica_domain::{
    Dialect, Result, Session,
    sql::{quote_identifier, text_literal},
};

use super::{
    Altered, Column, OWN, Part, PartKind, Phase, Reason, Schema, Shape as ColumnShape, Step, Table,
    View, mark, mentions, unquote,
};
use crate::analyze::read::{Grid, grid, value};

const LIST_SEPARATOR: char = '\u{1f}';

pub struct Shape {
    pub type_name: String,
    pub base: String,
    pub collation: Option<String>,
    pub not_null: bool,
    pub default: Option<String>,
    pub identity: String,
    pub generated: bool,
    pub serial: bool,
}

impl Shape {
    fn typed(&self) -> String {
        match &self.collation {
            Some(collation) => format!("{} COLLATE {collation}", self.type_name),
            None => self.type_name.clone(),
        }
    }

    fn identity_clause(&self) -> Option<&'static str> {
        match self.identity.as_str() {
            "a" => Some("ALWAYS"),
            "d" => Some("BY DEFAULT"),
            _ => None,
        }
    }

    fn serial_type(&self) -> &'static str {
        match self.type_name.as_str() {
            "bigint" => "bigserial",
            "smallint" => "smallserial",
            _ => "serial",
        }
    }

    fn definition(&self, name: &str) -> String {
        let name = quote_identifier(Dialect::Postgres, name);
        if self.serial {
            return format!("{name} {}", self.serial_type());
        }
        let mut definition = format!("{name} {}", self.typed());
        if let Some(kind) = self.identity_clause() {
            definition.push_str(&format!(" GENERATED {kind} AS IDENTITY"));
        } else if let Some(expression) = &self.default {
            if self.generated {
                definition.push_str(&format!(" GENERATED ALWAYS AS ({expression}) STORED"));
            } else {
                definition.push_str(&format!(" DEFAULT {expression}"));
            }
        }
        if self.not_null {
            definition.push_str(" NOT NULL");
        }
        definition
    }
}

pub fn alter(
    table: &str,
    column: &str,
    new: &Shape,
    old: &Shape,
    casts: &HashSet<(String, String)>,
) -> std::result::Result<Altered, Reason> {
    if new.generated != old.generated || (new.generated && new.default != old.default) {
        return Err(Reason::Generated);
    }
    if new.serial && !old.serial {
        return Err(Reason::Sequence);
    }
    let head = format!(
        "ALTER TABLE {table} ALTER COLUMN {}",
        quote_identifier(Dialect::Postgres, column)
    );
    let mut statements = Vec::new();
    let retyped = new.typed() != old.typed();
    let defaulted = |shape: &Shape| {
        shape
            .default
            .clone()
            .filter(|_| !shape.serial && !shape.generated)
    };
    let mut current_default = old.default.clone().filter(|_| !old.generated);
    if retyped {
        let convertible = new.base == old.base
            || casts.contains(&(old.base.clone(), new.base.clone()))
            || casts.contains(&(String::new(), new.base.clone()));
        if !convertible {
            return Err(Reason::NeedsConversion);
        }
        if current_default.is_some() && !new.serial {
            statements.push(format!("{head} DROP DEFAULT"));
            current_default = None;
        }
        statements.push(format!("{head} TYPE {}", new.typed()));
    }
    if old.identity_clause().is_some() && new.identity_clause().is_none() {
        statements.push(format!("{head} DROP IDENTITY"));
    }
    if new.not_null != old.not_null {
        let verb = if new.not_null { "SET" } else { "DROP" };
        statements.push(format!("{head} {verb} NOT NULL"));
    }
    if !new.serial && !new.generated {
        match defaulted(new) {
            Some(expression) if current_default.as_ref() != Some(&expression) => {
                statements.push(format!("{head} SET DEFAULT {expression}"));
            }
            None if current_default.is_some() && new.identity_clause().is_none() => {
                statements.push(format!("{head} DROP DEFAULT"));
            }
            _ => {}
        }
    }
    if let Some(kind) = new.identity_clause() {
        match old.identity_clause() {
            None => {
                if current_default.is_some() {
                    statements.push(format!("{head} DROP DEFAULT"));
                }
                statements.push(format!("{head} ADD GENERATED {kind} AS IDENTITY"));
            }
            Some(before) if before != kind => {
                statements.push(format!("{head} SET GENERATED {kind}"));
            }
            Some(_) => {}
        }
    }
    Ok(Altered {
        steps: statements
            .into_iter()
            .map(|sql| Step::new(Phase::AlterColumn, sql))
            .collect(),
        destructive: retyped,
        retyped,
    })
}

pub(super) async fn read(session: &dyn Session, schema: &str) -> Result<Schema> {
    session
        .execute(None, "SET search_path TO pg_catalog", 0)
        .await?;
    let reader = Reader {
        session,
        schema,
        literal: text_literal(Dialect::Postgres, schema),
    };
    let mut found = Schema {
        objects: reader.objects().await?,
        casts: reader.casts().await?,
        view_columns: reader.view_columns().await?,
        views: reader.views().await?,
        tables: reader.tables().await?,
    };
    reader.columns(&mut found.tables).await?;
    reader.constraints(&mut found.tables).await?;
    reader.indexes(&mut found.tables).await?;
    for table in &mut found.tables {
        let mut lines: Vec<String> = table
            .columns
            .iter()
            .map(|column| column.definition.clone())
            .collect();
        lines.extend(
            table
                .parts
                .iter()
                .filter(|part| !matches!(part.kind, PartKind::Index | PartKind::ForeignKey))
                .map(|part| {
                    let name = quote_identifier(Dialect::Postgres, &part.name);
                    format!("CONSTRAINT {name} {}", part.definition)
                }),
        );
        let persistence = match table.options.as_str() {
            "u" => "UNLOGGED ",
            _ => "",
        };
        table.create = format!(
            "CREATE {persistence}TABLE {} (\n    {}\n)",
            table.qualified,
            lines.join(",\n    ")
        );
        table.options.clear();
    }
    Ok(found)
}

struct Reader<'a> {
    session: &'a dyn Session,
    schema: &'a str,
    literal: String,
}

impl Reader<'_> {
    async fn grid(&self, statement: &str) -> Result<Grid> {
        grid(self.session, &statement.replace("$schema", &self.literal)).await
    }

    fn marked(&self, text: &str) -> String {
        mark(text, Dialect::Postgres, self.schema)
    }

    fn qualified(&self, name: &str) -> String {
        format!("{OWN}.{}", quote_identifier(Dialect::Postgres, name))
    }

    async fn objects(&self) -> Result<HashSet<String>> {
        let rows = self
            .grid(
                "SELECT c.relname FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = $schema \
                 UNION SELECT t.typname FROM pg_type t JOIN pg_namespace n \
                 ON n.oid = t.typnamespace WHERE n.nspname = $schema \
                 UNION SELECT p.proname FROM pg_proc p JOIN pg_namespace n \
                 ON n.oid = p.pronamespace WHERE n.nspname = $schema",
            )
            .await?;
        Ok(rows.iter().map(|row| value(row, 0)).collect())
    }

    async fn casts(&self) -> Result<HashSet<(String, String)>> {
        let rows = self
            .grid(
                "SELECT format_type(castsource, NULL), format_type(casttarget, NULL) \
                 FROM pg_cast WHERE castcontext IN ('i', 'a') \
                 UNION ALL SELECT '', format_type(oid, NULL) FROM pg_type WHERE typcategory = 'S'",
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| (value(row, 0), value(row, 1)))
            .collect())
    }

    async fn view_columns(&self) -> Result<Vec<(String, String, String)>> {
        let rows = self
            .grid(
                "SELECT DISTINCT t.relname, a.attname, \
                 CASE WHEN v.relnamespace = t.relnamespace THEN v.relname::text \
                 ELSE vn.nspname || '.' || v.relname END FROM pg_depend d \
                 JOIN pg_rewrite r ON r.oid = d.objid \
                 JOIN pg_class v ON v.oid = r.ev_class \
                 JOIN pg_namespace vn ON vn.oid = v.relnamespace \
                 JOIN pg_class t ON t.oid = d.refobjid \
                 JOIN pg_namespace n ON n.oid = t.relnamespace \
                 JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = d.refobjsubid \
                 WHERE d.classid = 'pg_rewrite'::regclass AND d.refclassid = 'pg_class'::regclass \
                 AND v.oid <> t.oid AND n.nspname = $schema ORDER BY 1, 2, 3",
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| (value(row, 0), value(row, 1), value(row, 2)))
            .collect())
    }

    async fn views(&self) -> Result<Vec<View>> {
        let rows = self
            .grid(
                "SELECT c.relname, c.relkind::text, pg_get_viewdef(c.oid), \
                 array_to_string(c.reloptions, ', ') \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = $schema AND c.relkind IN ('v', 'm') AND NOT EXISTS \
                 (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass \
                 AND d.objid = c.oid AND d.deptype = 'e') ORDER BY 1",
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let name = value(row, 0);
                let materialized = value(row, 1) == "m";
                let text = value(row, 2);
                let body = self.marked(text.trim().trim_end_matches(';'));
                let options = value(row, 3);
                let with = if options.is_empty() {
                    String::new()
                } else {
                    format!(" WITH ({options})")
                };
                let kind = if materialized {
                    "MATERIALIZED VIEW"
                } else {
                    "VIEW"
                };
                let qualified = self.qualified(&name);
                View {
                    create: format!("CREATE {kind} {qualified}{with} AS\n{body}"),
                    drop: format!("DROP {kind} {qualified}"),
                    compare: format!("{kind}{with}\n{body}"),
                    mentions: mentions(&text, Dialect::Postgres),
                    definition: body,
                    materialized,
                    name,
                }
            })
            .collect())
    }

    async fn tables(&self) -> Result<Vec<Table>> {
        let rows = self
            .grid(
                "SELECT c.relname, c.relkind::text, c.relpersistence::text, EXISTS \
                 (SELECT 1 FROM pg_inherits i WHERE i.inhrelid = c.oid \
                 OR i.inhparent = c.oid)::text \
                 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = $schema AND c.relkind IN ('r', 'p', 'f') \
                 AND NOT c.relispartition AND NOT EXISTS \
                 (SELECT 1 FROM pg_depend d WHERE d.classid = 'pg_class'::regclass \
                 AND d.objid = c.oid AND d.deptype = 'e') ORDER BY 1",
            )
            .await?;
        Ok(rows
            .iter()
            .map(|row| {
                let name = value(row, 0);
                Table {
                    qualified: self.qualified(&name),
                    options: value(row, 2),
                    unsupported: value(row, 1) != "r" || value(row, 3) == "true",
                    name,
                    ..Table::default()
                }
            })
            .collect())
    }

    async fn columns(&self, tables: &mut [Table]) -> Result<()> {
        let rows = self
            .grid(
                "SELECT c.relname, a.attname, format_type(a.atttypid, a.atttypmod), \
                 format_type(a.atttypid, NULL), a.attnotnull::text, \
                 pg_get_expr(d.adbin, d.adrelid), a.attidentity::text, a.attgenerated::text, \
                 CASE WHEN a.attcollation <> t.typcollation \
                 THEN quote_ident(cn.nspname) || '.' || quote_ident(co.collname) END, \
                 EXISTS (SELECT 1 FROM pg_depend s JOIN pg_class q ON q.oid = s.objid \
                 AND q.relkind = 'S' WHERE s.classid = 'pg_class'::regclass \
                 AND s.refobjid = c.oid AND s.refobjsubid = a.attnum AND s.deptype = 'a')::text \
                 FROM pg_attribute a \
                 JOIN pg_class c ON c.oid = a.attrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 JOIN pg_type t ON t.oid = a.atttypid \
                 LEFT JOIN pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum \
                 LEFT JOIN pg_collation co ON co.oid = a.attcollation \
                 LEFT JOIN pg_namespace cn ON cn.oid = co.collnamespace \
                 WHERE n.nspname = $schema AND c.relkind IN ('r', 'p', 'f') AND a.attnum > 0 \
                 AND NOT a.attisdropped ORDER BY c.relname, a.attnum",
            )
            .await?;
        for row in &rows {
            let owner = value(row, 0);
            let Some(table) = tables.iter_mut().find(|table| table.name == owner) else {
                continue;
            };
            let name = value(row, 1);
            let default = row.get(5).cloned().flatten().map(|text| self.marked(&text));
            let shape = Shape {
                type_name: self.marked(&value(row, 2)),
                base: self.marked(&value(row, 3)),
                not_null: value(row, 4) == "true",
                serial: value(row, 9) == "true"
                    && default
                        .as_deref()
                        .is_some_and(|text| text.starts_with("nextval(")),
                default,
                identity: value(row, 6).trim().to_string(),
                generated: value(row, 7) == "s",
                collation: row.get(8).cloned().flatten(),
            };
            let definition = shape.definition(&name);
            let head = format!("ALTER TABLE {}", table.qualified);
            table.columns.push(Column {
                key: name.clone(),
                compare: definition.clone(),
                add: Ok(format!("{head} ADD COLUMN {definition}")),
                drop: Ok(format!(
                    "{head} DROP COLUMN {}",
                    quote_identifier(Dialect::Postgres, &name)
                )),
                definition,
                name,
                shape: ColumnShape::Postgres(shape),
            });
        }
        Ok(())
    }

    async fn constraints(&self, tables: &mut [Table]) -> Result<()> {
        let columns = |list: &str, table: &str| {
            format!(
                "(SELECT string_agg(a.attname, chr(31) ORDER BY u.i) \
                 FROM unnest({list}) WITH ORDINALITY u(num, i) JOIN pg_attribute a \
                 ON a.attrelid = {table} AND a.attnum = u.num)"
            )
        };
        let rows = self
            .grid(&format!(
                "SELECT c.relname, k.conname, k.contype::text, pg_get_constraintdef(k.oid), {}, \
                 fn.nspname, f.relname, {} \
                 FROM pg_constraint k \
                 JOIN pg_class c ON c.oid = k.conrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 LEFT JOIN pg_class f ON f.oid = k.confrelid \
                 LEFT JOIN pg_namespace fn ON fn.oid = f.relnamespace \
                 WHERE n.nspname = $schema AND k.contype IN ('p', 'u', 'c', 'f', 'x') \
                 AND k.conparentid = 0 ORDER BY c.relname, k.conname",
                columns("k.conkey", "k.conrelid"),
                columns("k.confkey", "k.confrelid"),
            ))
            .await?;
        for row in &rows {
            let owner = value(row, 0);
            let Some(table) = tables.iter_mut().find(|table| table.name == owner) else {
                continue;
            };
            let name = value(row, 1);
            let kind = match value(row, 2).as_str() {
                "p" => PartKind::PrimaryKey,
                "u" => PartKind::Unique,
                "c" => PartKind::Check,
                "f" => PartKind::ForeignKey,
                _ => PartKind::Exclusion,
            };
            let definition = self.marked(&value(row, 3));
            let head = format!("ALTER TABLE {}", table.qualified);
            let quoted = quote_identifier(Dialect::Postgres, &name);
            let references = (kind == PartKind::ForeignKey).then(|| {
                let referenced = if value(row, 5) == self.schema {
                    value(row, 6)
                } else {
                    format!("{}.{}", value(row, 5), value(row, 6))
                };
                (referenced, list(&value(row, 7)))
            });
            if let Some((referenced, _)) = &references {
                table.points_at.push(referenced.clone());
            }
            table.parts.push(Part {
                kind,
                compare: definition.clone(),
                add: Ok(format!("{head} ADD CONSTRAINT {quoted} {definition}")),
                drop: Ok(format!("{head} DROP CONSTRAINT {quoted}")),
                columns: list(&value(row, 4)),
                references,
                referable: matches!(kind, PartKind::PrimaryKey | PartKind::Unique),
                definition,
                name,
            });
        }
        Ok(())
    }

    async fn indexes(&self, tables: &mut [Table]) -> Result<()> {
        let rows = self
            .grid(
                "SELECT c.relname, i.relname, pg_get_indexdef(x.indexrelid), x.indisunique::text, \
                 (SELECT string_agg(a.attname, chr(31)) FROM pg_attribute a \
                 WHERE a.attrelid = x.indrelid AND a.attnum = ANY(x.indkey::int2[])) \
                 FROM pg_index x \
                 JOIN pg_class i ON i.oid = x.indexrelid \
                 JOIN pg_class c ON c.oid = x.indrelid \
                 JOIN pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = $schema AND c.relkind IN ('r', 'p', 'f') AND NOT EXISTS \
                 (SELECT 1 FROM pg_constraint k WHERE k.conindid = x.indexrelid \
                 AND k.contype IN ('p', 'u', 'x')) ORDER BY c.relname, i.relname",
            )
            .await?;
        for row in &rows {
            let owner = value(row, 0);
            let Some(table) = tables.iter_mut().find(|table| table.name == owner) else {
                continue;
            };
            let name = value(row, 1);
            let definition = self.marked(&value(row, 2));
            let unquoted = unquote(&name);
            table.parts.push(Part {
                kind: PartKind::Index,
                compare: definition.clone(),
                add: Ok(definition.clone()),
                drop: Ok(format!("DROP INDEX {}", self.qualified(&unquoted))),
                columns: list(&value(row, 4)),
                references: None,
                referable: value(row, 3) == "true",
                definition,
                name,
            });
        }
        Ok(())
    }
}

fn list(joined: &str) -> Vec<String> {
    joined
        .split(LIST_SEPARATOR)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}
