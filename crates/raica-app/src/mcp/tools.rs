use std::{
    path::Path,
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use chrono::Utc;
use futures::executor::block_on;
use raica_domain::{
    Cell, ConnectionProfile, DriverRegistry, Feature, HistoryEntry, HistoryStore, Layout,
    ProfileStore, ReadLimits, ResultSet, Session, TableKind, sql::assistant_gate,
};
use serde_json::{Value, json};

const DEFAULT_ROWS: u64 = 100;
const MOST_ROWS: u64 = 1000;
const MOST_BYTES: usize = 128 * 1024;
const MOST_CELL_BYTES: usize = 4 * 1024;
const TIME_LIMIT: Duration = Duration::from_secs(15);
const LONGEST_STATEMENT: usize = 100_000;
const MOST_TABLES: usize = 1000;

pub struct Assistant {
    pub drivers: DriverRegistry,
    pub profiles: Arc<dyn ProfileStore>,
    pub history: Arc<dyn HistoryStore>,
}

pub(super) fn definitions() -> Value {
    let connection = json!({
        "type": "string",
        "description": "The name or id of a connection from list_connections",
    });
    let schema = json!({
        "type": "string",
        "description": "Schema (PostgreSQL), database (MySQL) or attached name (SQLite)",
    });
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            },
            "annotations": {"readOnlyHint": true},
        })
    };
    json!([
        tool(
            "list_connections",
            "List the database connections the user opened to AI tools",
            json!({}),
            &[],
        ),
        tool(
            "list_tables",
            "List the schemas of a connection and the tables and views in one of them",
            json!({"connection": connection, "schema": schema}),
            &["connection"],
        ),
        tool(
            "describe_table",
            "Columns, keys and indexes of one table or view",
            json!({"connection": connection, "schema": schema, "table": {"type": "string"}}),
            &["connection", "table"],
        ),
        tool(
            "run_query",
            "Run exactly one reading statement in a read-only transaction that is rolled back",
            json!({
                "connection": connection,
                "sql": {"type": "string"},
                "max_rows": {"type": "integer", "minimum": 1, "maximum": MOST_ROWS},
            }),
            &["connection", "sql"],
        ),
    ])
}

fn argument<'a>(arguments: &'a Value, name: &str) -> Result<&'a str, String> {
    arguments[name]
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("The argument {name} is required"))
}

fn hidden(secret: Option<&str>, message: String) -> String {
    match secret.filter(|secret| !secret.is_empty()) {
        Some(secret) => message.replace(secret, "***"),
        None => message,
    }
}

fn within<T>(session: &Arc<dyn Session>, work: impl Future<Output = T>) -> T {
    thread::scope(|scope| {
        let (done, finished) = mpsc::channel::<()>();
        scope.spawn(move || {
            if finished.recv_timeout(TIME_LIMIT) == Err(RecvTimeoutError::Timeout) {
                let _ = block_on(session.cancel());
            }
        });
        let outcome = block_on(work);
        drop(done);
        outcome
    })
}

fn database_shown(profile: &ConnectionProfile) -> String {
    match profile.engine.capabilities().layout {
        Layout::Files => Path::new(&profile.database)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        Layout::DatabasesOfSchemas | Layout::Databases => profile.database.clone(),
    }
}

fn shown(cell: &Cell) -> Value {
    match cell {
        Cell::Null => Value::Null,
        Cell::Text(text) => Value::from(text.as_ref()),
        Cell::Binary(length) => Value::from(format!("<binary, {length} bytes>")),
    }
}

fn table_of(result: &ResultSet) -> Value {
    let columns: Vec<Value> = result
        .columns
        .iter()
        .map(|column| json!({"name": column.name, "type": column.type_name}))
        .collect();
    let rows: Vec<Vec<Value>> = result
        .rows
        .iter()
        .map(|row| row.iter().map(shown).collect())
        .collect();
    json!({
        "columns": columns,
        "row_count": rows.len(),
        "rows": rows,
        "truncated": result.truncated,
    })
}

impl Assistant {
    pub(super) fn call(&self, name: &str, arguments: &Value) -> Option<Result<Value, String>> {
        Some(match name {
            "list_connections" => self.list_connections(),
            "list_tables" => self.list_tables(arguments),
            "describe_table" => self.describe_table(arguments),
            "run_query" => self.run_query(arguments),
            _ => return None,
        })
    }

    pub(super) fn gave_up(&self, parameters: &Value) -> String {
        let message = "The statement ran past its time limit and could not be stopped, \
            so raica mcp is closing"
            .to_string();
        let arguments = &parameters["arguments"];
        if parameters["name"] == "run_query"
            && let Ok(statement) = argument(arguments, "sql")
            && let Ok(profile) = self.connection(arguments)
        {
            let entry = HistoryEntry {
                connection: profile.id,
                statement: statement.to_string(),
                executed_at: Utc::now(),
                elapsed_ms: 0,
                error: Some(message.clone()),
                undo: None,
                from_ai: true,
            };
            if let Err(error) = self.history.append(&entry) {
                eprintln!("Raica could not write its History: {error}");
            }
        }
        message
    }

    fn open_to_ai(&self) -> Result<Vec<ConnectionProfile>, String> {
        let mut profiles = self
            .profiles
            .profiles()
            .map_err(|error| error.to_string())?;
        profiles.retain(|profile| {
            profile.ai_access && profile.engine.capabilities().allows(Feature::AiTools)
        });
        Ok(profiles)
    }

    fn connection(&self, arguments: &Value) -> Result<ConnectionProfile, String> {
        let wanted = argument(arguments, "connection")?;
        let open = self.open_to_ai()?;
        let by_id = open
            .iter()
            .find(|profile| profile.id.0.to_string() == wanted);
        let mut named = open.iter().filter(|profile| profile.name == wanted);
        let found = match (by_id, named.next(), named.next()) {
            (Some(profile), ..) => profile,
            (None, Some(profile), None) => profile,
            (None, Some(_), Some(_)) => {
                return Err(format!(
                    "Several connections are called {wanted}, pass the id instead"
                ));
            }
            (None, None, _) => {
                return Err(format!(
                    "No connection called {wanted} is open to AI tools, see list_connections"
                ));
            }
        };
        if found.ask_password {
            return Err(format!(
                "{} asks for its password every time, so AI tools cannot use it",
                found.name
            ));
        }
        Ok(ConnectionProfile {
            read_only: true,
            ..found.clone()
        })
    }

    fn password(&self, profile: &ConnectionProfile) -> Result<Option<String>, String> {
        if !profile.engine.capabilities().on_a_server() {
            return Ok(None);
        }
        self.profiles
            .password(profile.id)
            .map_err(|error| error.to_string())
    }

    fn session(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>, String> {
        let driver = self
            .drivers
            .driver(profile.engine)
            .ok_or("This engine is not supported")?;
        block_on(driver.connect_to_look(profile, password)).map_err(|error| error.to_string())
    }

    fn list_connections(&self) -> Result<Value, String> {
        let connections: Vec<Value> = self
            .open_to_ai()?
            .iter()
            .filter(|profile| !profile.ask_password)
            .map(|profile| {
                json!({
                    "id": profile.id.0.to_string(),
                    "name": profile.name,
                    "engine": profile.engine.label(),
                    "environment": profile.environment.label(),
                    "database": database_shown(profile),
                })
            })
            .collect();
        Ok(json!({"connections": connections}))
    }

    fn list_tables(&self, arguments: &Value) -> Result<Value, String> {
        let profile = self.connection(arguments)?;
        let password = self.password(&profile)?;
        let secret = password.as_deref();
        let listed = || -> Result<Value, String> {
            let session = self.session(&profile, secret)?;
            let schemas = within(&session, session.schemas()).map_err(|error| error.to_string())?;
            let schema = match arguments["schema"].as_str() {
                Some(schema) => Some(schema.to_string()),
                None if !profile.engine.capabilities().has_databases() => Some("main".to_string()),
                None => session.current_schema(),
            };
            let Some(schema) = schema else {
                return Ok(json!({"schemas": schemas, "tables": []}));
            };
            if !schemas.contains(&schema) {
                return Err(format!("There is no schema called {schema}"));
            }
            let tables =
                within(&session, session.tables(&schema)).map_err(|error| error.to_string())?;
            let shown: Vec<Value> = tables
                .iter()
                .take(MOST_TABLES)
                .map(|summary| {
                    let kind = match summary.kind {
                        TableKind::Table => "table",
                        TableKind::View => "view",
                        TableKind::MaterializedView => "materialized view",
                    };
                    json!({
                        "name": summary.table.name,
                        "kind": kind,
                        "estimated_rows": summary.estimated_rows,
                    })
                })
                .collect();
            Ok(json!({
                "schemas": schemas,
                "schema": schema,
                "tables": shown,
                "truncated": tables.len() > MOST_TABLES,
            }))
        };
        listed().map_err(|message| hidden(secret, message))
    }

    fn describe_table(&self, arguments: &Value) -> Result<Value, String> {
        let wanted = argument(arguments, "table")?;
        let profile = self.connection(arguments)?;
        let password = self.password(&profile)?;
        let secret = password.as_deref();
        let described = || -> Result<Value, String> {
            let session = self.session(&profile, secret)?;
            let schema = match arguments["schema"].as_str() {
                Some(schema) => schema.to_string(),
                None if !profile.engine.capabilities().has_databases() => "main".to_string(),
                None => session
                    .current_schema()
                    .ok_or("Pass the schema of the table")?,
            };
            let schemas = within(&session, session.schemas()).map_err(|error| error.to_string())?;
            let tables = if schemas.contains(&schema) {
                within(&session, session.tables(&schema)).map_err(|error| error.to_string())?
            } else {
                Vec::new()
            };
            let table = tables
                .into_iter()
                .find(|summary| summary.table.name == wanted)
                .ok_or_else(|| format!("There is no table called {schema}.{wanted}"))?
                .table;
            let structure =
                within(&session, session.structure(&table)).map_err(|error| error.to_string())?;
            let columns: Vec<Value> = structure
                .columns
                .iter()
                .map(|column| {
                    json!({
                        "name": column.name,
                        "type": column.type_name,
                        "nullable": column.nullable,
                        "default": column.default,
                        "primary_key": column.primary_key,
                    })
                })
                .collect();
            let indexes: Vec<Value> = structure
                .indexes
                .iter()
                .map(|index| {
                    json!({
                        "name": index.name,
                        "columns": index.columns,
                        "unique": index.unique,
                    })
                })
                .collect();
            let foreign_keys: Vec<Value> = structure
                .foreign_keys
                .iter()
                .map(|key| {
                    json!({
                        "columns": key.columns,
                        "references_schema": key.referenced.schema,
                        "references_table": key.referenced.name,
                        "references_columns": key.referenced_columns,
                    })
                })
                .collect();
            Ok(json!({
                "schema": table.schema,
                "table": table.name,
                "columns": columns,
                "indexes": indexes,
                "foreign_keys": foreign_keys,
            }))
        };
        described().map_err(|message| hidden(secret, message))
    }

    fn run_query(&self, arguments: &Value) -> Result<Value, String> {
        let statement = argument(arguments, "sql")?;
        if statement.len() > LONGEST_STATEMENT {
            return Err("The statement is too long".into());
        }
        let profile = self.connection(arguments)?;
        let executed_at = Utc::now();
        let started = Instant::now();
        let answered = self.read(&profile, statement, arguments);
        let entry = HistoryEntry {
            connection: profile.id,
            statement: statement.to_string(),
            executed_at,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            error: answered.as_ref().err().cloned(),
            undo: None,
            from_ai: true,
        };
        self.history.append(&entry).map_err(|error| {
            format!("Raica could not write its History, so the result is withheld: {error}")
        })?;
        answered.map(|result| table_of(&result))
    }

    fn read(
        &self,
        profile: &ConnectionProfile,
        statement: &str,
        arguments: &Value,
    ) -> Result<ResultSet, String> {
        assistant_gate(statement, profile.engine.dialect())
            .map_err(|blocked| blocked.to_string())?;
        let rows = arguments["max_rows"]
            .as_u64()
            .unwrap_or(DEFAULT_ROWS)
            .clamp(1, MOST_ROWS);
        let limits = ReadLimits {
            rows: usize::try_from(rows).unwrap_or(usize::MAX),
            bytes: MOST_BYTES,
            cell_bytes: MOST_CELL_BYTES,
            time: TIME_LIMIT,
        };
        let password = self.password(profile)?;
        let driver = self
            .drivers
            .driver(profile.engine)
            .ok_or("This engine is not supported")?;
        block_on(driver.read_only_query(profile, password.as_deref(), statement, limits))
            .map_err(|error| hidden(password.as_deref(), error.to_string()))
    }
}
