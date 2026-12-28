mod query;
mod session;
mod values;

use std::{path::PathBuf, sync::Arc, time::Duration};

use async_trait::async_trait;
use mongodb::{
    Client,
    bson::doc,
    error::ErrorKind,
    options::{ClientOptions, Credential, ServerAddress},
};
use raica_domain::{
    ConnectionProfile, Driver, Engine, Error, Feature, ReadLimits, Refusal, Result, ResultSet,
    Session, SslMode,
};

use crate::{
    lease::declared,
    tunnel::{self, Forward},
};
use session::MongoSession;

const DEFAULT_PORT: u16 = 27017;
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct MongoDriver {
    pub(crate) ssh: PathBuf,
}

struct Target {
    host: String,
    port: u16,
    user: String,
    password: String,
    database: String,
    auth_source: Option<String>,
    replica_set: Option<String>,
}

fn refused_driver(message: &str) -> Error {
    Error::Refused(Refusal::Driver(message.to_string()))
}

fn checked_host(host: &str) -> Result<String> {
    let host = host.trim();
    if host.starts_with('/') {
        return Err(refused_driver(
            "MongoDB does not support Unix socket paths; use a host name",
        ));
    }
    if host
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '/' | '@' | '?' | '#'))
    {
        return Err(refused_driver(
            "MongoDB host name contains characters that are not allowed",
        ));
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    Ok(if bare.is_empty() {
        "localhost".to_string()
    } else {
        bare.to_string()
    })
}

fn checked_database(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(refused_driver("MongoDB database name cannot be empty"));
    }
    if name.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '/' | '\\' | '.' | '"' | '$' | '*' | '<' | '>' | ':' | '|' | '?'
            )
    }) {
        return Err(Error::Refused(Refusal::Driver(format!(
            "MongoDB database name \"{name}\" contains characters that are not allowed"
        ))));
    }
    Ok(name.to_string())
}

fn checked_auth_source(value: Option<&str>) -> Result<Option<String>> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(name) => Ok(Some(checked_database(name)?)),
    }
}

fn checked_replica_set(value: Option<&str>) -> Result<Option<String>> {
    match value.map(str::trim) {
        None | Some("") => Ok(None),
        Some(name) => {
            if name
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '/' | '\\' | '@' | '?' | '#' | ':' | '|'))
            {
                return Err(refused_driver(
                    "MongoDB replica set name contains characters that are not allowed",
                ));
            }
            Ok(Some(name.to_string()))
        }
    }
}

fn target(profile: &ConnectionProfile, password: Option<&str>) -> Result<Target> {
    if !matches!(profile.ssl, SslMode::Disable | SslMode::Prefer) {
        return Err(Error::Refused(Refusal::Driver(format!(
            "MongoDB TLS with sslmode={} is not supported yet; use sslmode=disable or prefer",
            profile.ssl.label()
        ))));
    }
    let host = checked_host(&profile.host)?;
    let port = profile.port.unwrap_or(DEFAULT_PORT);
    let database = match profile.database.trim() {
        "" => "admin".to_string(),
        name => checked_database(name)?,
    };
    let auth_source = checked_auth_source(profile.auth_source.as_deref())?;
    let replica_set = checked_replica_set(profile.replica_set.as_deref())?;
    Ok(Target {
        host,
        port,
        user: profile.user.trim().to_string(),
        password: password.unwrap_or("").to_string(),
        database,
        auth_source,
        replica_set,
    })
}

fn map_query_error(error: mongodb::error::Error) -> Error {
    let lost = matches!(
        error.kind.as_ref(),
        ErrorKind::Io(_)
            | ErrorKind::DnsResolve { .. }
            | ErrorKind::ConnectionPoolCleared { .. }
            | ErrorKind::ServerSelection { .. }
            | ErrorKind::Authentication { .. }
            | ErrorKind::InvalidTlsConfig { .. }
            | ErrorKind::Shutdown
    );
    let message = error.to_string();
    if lost {
        Error::Connection(message)
    } else {
        Error::Query(message)
    }
}

async fn open_client(target: &Target, host: String, port: u16, direct: bool) -> Result<Client> {
    let auth_source = target.auth_source.as_deref().unwrap_or("admin");
    let credential = if target.user.is_empty() {
        None
    } else {
        Some(
            Credential::builder()
                .username(target.user.clone())
                .password(target.password.clone())
                .source(auth_source.to_string())
                .build(),
        )
    };
    let options = ClientOptions::builder()
        .hosts(vec![ServerAddress::Tcp {
            host,
            port: Some(port),
        }])
        .app_name("raica".to_string())
        .direct_connection(direct)
        .retry_writes(false)
        .retry_reads(false)
        .server_selection_timeout(CLIENT_TIMEOUT)
        .connect_timeout(CLIENT_TIMEOUT)
        .credential(credential)
        .repl_set_name(target.replica_set.clone())
        .build();
    let client =
        Client::with_options(options).map_err(|error| Error::Connection(error.to_string()))?;
    client
        .database("admin")
        .run_command(doc! { "ping": 1 })
        .await
        .map_err(|error| Error::Connection(error.to_string()))?;
    Ok(client)
}

#[async_trait]
impl Driver for MongoDriver {
    fn engine(&self) -> Engine {
        Engine::Mongo
    }

    async fn connect(
        &self,
        profile: &ConnectionProfile,
        password: Option<&str>,
    ) -> Result<Arc<dyn Session>> {
        let target = target(profile, password)?;
        let forward = Forward::of(&self.ssh, profile)?;
        let (host, port, direct) = match &forward {
            Some(forward) => match forward.port().await {
                Ok(port) => ("127.0.0.1".to_string(), port, true),
                Err(error) => {
                    forward.close();
                    return Err(error);
                }
            },
            None => (target.host.clone(), target.port, false),
        };
        let opened = open_client(&target, host, port, direct).await;
        let client = match opened {
            Ok(client) => client,
            Err(error) => {
                let error = match &forward {
                    Some(forward) => forward.explain(error).await,
                    None => error,
                };
                if let Some(forward) = &forward {
                    forward.close();
                }
                return Err(error);
            }
        };
        Ok(Arc::new(MongoSession::new(
            client,
            forward,
            target.database,
        )))
    }

    async fn read_only_query(
        &self,
        _profile: &ConnectionProfile,
        _password: Option<&str>,
        _statement: &str,
        _limits: ReadLimits,
    ) -> Result<ResultSet> {
        declared(
            self.engine(),
            self.engine().capabilities(),
            Feature::AiTools,
        )?;
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Mongo,
            Feature::AiTools,
        )))
    }

    async fn test_tunnel(&self, profile: &ConnectionProfile) -> Result<()> {
        tunnel::probe(&self.ssh, profile).await
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use mongodb::{
        Client,
        bson::{Bson, DateTime, Decimal128, Document, doc, oid::ObjectId, spec::BinarySubtype},
        options::{ClientOptions, ServerAddress},
    };
    use raica_domain::{
        Cell, Column, ColumnKind, CommitMode, ConnectionProfile, CsvFormat, CsvImport, Engine,
        Error, Feature, PageRequest, Refusal, RowSink, ServerSession, Session, SessionAction, Sort,
        SslMode, TableRef, TransactionControl, Transport, Work,
    };

    use super::{
        query::{Query, page_filter, parse_query, sort_document},
        session::MongoSession,
        *,
    };
    use crate::mongo::values::{cell, columns_detail, columns_from_docs, document_row};

    fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
        ConnectionProfile {
            engine: Engine::Mongo,
            host: host.into(),
            port: Some(DEFAULT_PORT),
            user: "root".into(),
            database: database.into(),
            ssl,
            ..Default::default()
        }
    }

    fn test_session(database: &str) -> MongoSession {
        let options = ClientOptions::builder()
            .hosts(vec![ServerAddress::Tcp {
                host: "127.0.0.1".into(),
                port: Some(1),
            }])
            .server_selection_timeout(Duration::from_millis(10))
            .build();
        let client = Client::with_options(options).unwrap();
        MongoSession::new(client, None, database.to_string())
    }

    struct Sink;

    impl RowSink for Sink {
        fn row(&mut self, _columns: &[Column], _cells: Vec<Cell>) -> Result<()> {
            Ok(())
        }

        fn finish(&mut self, _columns: &[Column]) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn cells_cover_bson_types() {
        let oid = ObjectId::parse_str("507f1f77bcf86cd799439011").unwrap();
        assert_eq!(
            cell(Some(&Bson::ObjectId(oid))),
            Cell::text("507f1f77bcf86cd799439011")
        );
        let date = DateTime::from_millis(0);
        let text = cell(Some(&Bson::DateTime(date)))
            .as_text()
            .unwrap()
            .to_string();
        assert!(text.starts_with("1970-01-01T00:00:00"), "{text}");
        assert_eq!(
            cell(Some(&Bson::Binary(mongodb::bson::Binary {
                subtype: BinarySubtype::Generic,
                bytes: vec![1, 2, 3],
            }))),
            Cell::Binary(3)
        );
        let nested = Bson::Document(doc! {"a": 1, "b": [true, null]});
        assert_eq!(
            cell(Some(&nested)),
            Cell::text(r#"{"a":1,"b":[true,null]}"#)
        );
        let array = Bson::Array(vec![Bson::String("x".into()), Bson::Int32(2)]);
        assert_eq!(cell(Some(&array)), Cell::text(r#"["x",2]"#));
        let decimal: Decimal128 = "1.50".parse().unwrap();
        assert_eq!(cell(Some(&Bson::Decimal128(decimal))), Cell::text("1.50"));
        assert_eq!(cell(Some(&Bson::Null)), Cell::Null);
        assert_eq!(cell(None), Cell::Null);
        assert_eq!(cell(Some(&Bson::Boolean(true))), Cell::text("true"));
        assert_eq!(cell(Some(&Bson::Boolean(false))), Cell::text("false"));
        assert_eq!(cell(Some(&Bson::Int32(42))), Cell::text("42"));
        assert_eq!(cell(Some(&Bson::Int64(-7))), Cell::text("-7"));
        assert_eq!(cell(Some(&Bson::Double(1.5))), Cell::text("1.5"));
        assert_eq!(cell(Some(&Bson::String("hi".into()))), Cell::text("hi"));
        assert_eq!(
            cell(Some(&Bson::RegularExpression(mongodb::bson::Regex {
                pattern: "^a".into(),
                options: "i".into(),
            }))),
            Cell::text("^a")
        );
    }

    #[test]
    fn documents_union_columns_with_id_first() {
        let docs = vec![
            doc! {"b": 1, "_id": 1, "a": "x"},
            doc! {"_id": 2, "c": true},
        ];
        let columns = columns_from_docs(&docs);
        let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
        assert_eq!(names, ["_id", "b", "a", "c"]);
        assert_eq!(columns[0].kind, ColumnKind::Number);
        assert_eq!(columns[1].kind, ColumnKind::Number);
        assert_eq!(columns[2].kind, ColumnKind::Text);
        assert_eq!(columns[3].kind, ColumnKind::Bool);
        let first = document_row(&docs[0], &columns);
        assert_eq!(
            first,
            vec![
                Cell::text("1"),
                Cell::text("1"),
                Cell::text("x"),
                Cell::Null
            ]
        );
        let second = document_row(&docs[1], &columns);
        assert_eq!(
            second,
            vec![Cell::text("2"), Cell::Null, Cell::Null, Cell::text("true")]
        );
    }

    #[test]
    fn structure_columns_infer_types_and_nullability() {
        let docs = vec![
            doc! {"_id": 1, "name": "a"},
            doc! {"_id": 2, "name": "b", "note": Bson::Null},
            doc! {"_id": 3, "name": "c", "note": "ok", "extra": 5},
        ];
        let columns = columns_detail(&docs);
        let names: Vec<&str> = columns.iter().map(|column| column.name.as_str()).collect();
        assert_eq!(names, ["_id", "name", "note", "extra"]);
        assert!(columns[0].primary_key);
        assert!(!columns[0].nullable);
        assert_eq!(columns[0].type_name, "int");
        assert!(!columns[1].nullable);
        assert_eq!(columns[1].type_name, "string");
        assert!(columns[2].nullable);
        assert_eq!(columns[2].type_name, "string");
        assert!(columns[3].nullable);
        assert_eq!(columns[3].type_name, "int");
        let empty = columns_detail(&[]);
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0].name, "_id");
        assert_eq!(empty[0].type_name, "objectId");
        assert!(empty[0].primary_key);
        assert!(!empty[0].nullable);
        let only_null = vec![doc! {"_id": 1, "x": Bson::Null}];
        let columns = columns_detail(&only_null);
        assert_eq!(columns[1].name, "x");
        assert_eq!(columns[1].type_name, "null");
        assert!(columns[1].nullable);
    }

    #[test]
    fn parses_find_and_aggregate_queries() {
        let Query::Find(query) = parse_query(
            r#"{"collection":"users","filter":{"a":1},"projection":{"_id":0},"sort":{"a":-1},"limit":10,"skip":5,"maxTimeMS":250}"#,
        )
        .unwrap()
        else {
            panic!("expected find");
        };
        assert_eq!(query.collection, "users");
        assert_eq!(query.filter, doc! {"a": 1i64});
        assert_eq!(query.projection, Some(doc! {"_id": 0i64}));
        assert_eq!(query.sort, Some(doc! {"a": -1i64}));
        assert_eq!(query.limit, Some(10));
        assert_eq!(query.skip, Some(5));
        assert_eq!(query.max_time, Some(250));

        let Query::Find(query) = parse_query(r#"{"collection":"users"}"#).unwrap() else {
            panic!("expected find");
        };
        assert_eq!(query.max_time, None);

        let Query::Aggregate(query) = parse_query(
            r#"{"collection":"orders","pipeline":[{"$match":{"customer":"alice"}},{"$sort":{"amount":-1}}],"maxTimeMS":500}"#,
        )
        .unwrap()
        else {
            panic!("expected aggregate");
        };
        assert_eq!(query.collection, "orders");
        assert_eq!(
            query.pipeline,
            vec![
                doc! {"$match": {"customer": "alice"}},
                doc! {"$sort": {"amount": -1i64}}
            ]
        );
        assert_eq!(query.max_time, Some(500));
    }

    #[test]
    fn rejects_bad_and_mixed_queries() {
        for text in [
            "[]",
            r#"{"collection":""}"#,
            r#"{"filter":{}}"#,
            r#"{"collection":"c","filter":[]}"#,
            r#"{"collection":"c","limit":-1}"#,
            r#"{"collection":"c","limit":1.5}"#,
            r#"{"collection":"c","skip":"1"}"#,
            r#"{"collection":"c","limit":4294967296}"#,
            r#"{"collection":"c","maxTimeMS":-1}"#,
            r#"{"collection":"c","maxTimeMS":"100"}"#,
            r#"{"collection":"c","maxTimeMS":1.5}"#,
            r#"{"collection":"c","maxTimeMS":4294967296}"#,
            r#"{"collection":"c","unknown":1}"#,
            r#"{"collection":"c","pipeline":[],"filter":{}}"#,
            r#"{"collection":"c","pipeline":{}}"#,
            r#"{"collection":"c","pipeline":[1]}"#,
            r#"{"collection":"c","update":{}}"#,
            r#"{"collection":"c","filter":{"$where":"this.a==1"}}"#,
            r#"{"collection":"c","pipeline":[{"$out":"x"}]}"#,
            r#"{"collection":"c","pipeline":[{"$match":{"x":1}},{"$merge":"x"}]}"#,
        ] {
            assert!(parse_query(text).is_err(), "{text}");
        }
        assert!(matches!(
            parse_query(r#"{"collection":"c","filter":{"$where":"x"}}"#),
            Err(Error::Refused(Refusal::UnsafeFilter))
        ));
        assert!(matches!(
            parse_query(r#"{"collection":"c","pipeline":[{"$out":"x"}]}"#),
            Err(Error::Refused(Refusal::UnsafeFilter))
        ));
    }

    #[test]
    fn filter_gate_uses_domain_rules() {
        assert_eq!(page_filter(None).unwrap(), Document::new());
        assert_eq!(page_filter(Some("   ")).unwrap(), Document::new());
        assert_eq!(page_filter(Some("{}")).unwrap(), Document::new());
        assert_eq!(
            page_filter(Some(r#"{"name":"a","age":{"$gt":1}}"#)).unwrap(),
            doc! {"name": "a", "age": {"$gt": 1i64}}
        );
        for filter in [
            r#"{"$where":"true"}"#,
            r#"{"$and":[{"a":{"$function":{"body":"x"}}}]}"#,
            r#"{"$out":"x"}"#,
            "[]",
            "null",
            "not json",
        ] {
            assert_eq!(
                page_filter(Some(filter)),
                Err(Error::Refused(Refusal::UnsafeFilter)),
                "{filter}"
            );
        }
    }

    #[test]
    fn sort_document_keeps_order_and_direction() {
        let sort = sort_document(&[
            Sort {
                column: "b".into(),
                descending: false,
            },
            Sort {
                column: "a".into(),
                descending: true,
            },
        ]);
        let names: Vec<&str> = sort.keys().map(|key| key.as_str()).collect();
        assert_eq!(names, ["b", "a", "_id"]);
        assert_eq!(sort, doc! {"b": 1i32, "a": -1i32, "_id": 1i32});
    }

    #[test]
    fn sort_document_leaves_a_user_id_and_blank_sort_alone() {
        let with_id = sort_document(&[
            Sort {
                column: "_id".into(),
                descending: true,
            },
            Sort {
                column: "a".into(),
                descending: false,
            },
        ]);
        let names: Vec<&str> = with_id.keys().map(|key| key.as_str()).collect();
        assert_eq!(names, ["_id", "a"]);
        assert_eq!(with_id, doc! {"_id": -1i32, "a": 1i32});

        assert!(sort_document(&[]).is_empty());
        assert!(
            sort_document(&[Sort {
                column: "".into(),
                descending: false,
            }])
            .is_empty()
        );
    }

    #[test]
    fn validates_tls_hosts_ports_and_databases() {
        for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
            let error = target(&profile(ssl, "127.0.0.1", "app"), None)
                .err()
                .unwrap();
            assert_eq!(
                error,
                Error::Refused(Refusal::Driver(format!(
                    "MongoDB TLS with sslmode={} is not supported yet; use sslmode=disable or prefer",
                    ssl.label()
                )))
            );
        }
        for ssl in [SslMode::Disable, SslMode::Prefer] {
            assert!(target(&profile(ssl, "127.0.0.1", "app"), None).is_ok());
        }
        for host in ["/tmp/mongo.sock", "bad host", "a@b", "a?b", "a#b", "a/b"] {
            assert!(
                matches!(
                    target(&profile(SslMode::Disable, host, "app"), None),
                    Err(Error::Refused(Refusal::Driver(_)))
                ),
                "{host}"
            );
        }
        for database in ["bad db", "a/b", "a.b", "$x", "a:b"] {
            assert!(
                matches!(
                    target(&profile(SslMode::Disable, "127.0.0.1", database), None),
                    Err(Error::Refused(Refusal::Driver(_)))
                ),
                "{database}"
            );
        }
        let plain = target(&profile(SslMode::Disable, "", ""), None).unwrap();
        assert_eq!(plain.host, "localhost");
        assert_eq!(plain.port, DEFAULT_PORT);
        assert_eq!(plain.database, "admin");
        assert_eq!(plain.user, "root");
        assert_eq!(plain.password, "");

        let mut settings = profile(SslMode::Prefer, " [::1] ", "app");
        settings.port = None;
        let tunneled = target(&settings, Some("secret")).unwrap();
        assert_eq!(tunneled.host, "::1");
        assert_eq!(tunneled.port, DEFAULT_PORT);
        assert_eq!(tunneled.password, "secret");

        let mut ported = profile(SslMode::Disable, "127.0.0.1", "app");
        ported.port = Some(27018);
        ported.user = "  ".into();
        let custom = target(&ported, Some("ignored")).unwrap();
        assert_eq!(custom.port, 27018);
        assert_eq!(custom.user, "");
    }

    #[test]
    fn validates_auth_source_and_replica_set() {
        let mut configured = profile(SslMode::Disable, "127.0.0.1", "app");
        configured.auth_source = Some(" audit ".to_string());
        configured.replica_set = Some(" rs0 ".to_string());
        let resolved = target(&configured, None).unwrap();
        assert_eq!(resolved.auth_source.as_deref(), Some("audit"));
        assert_eq!(resolved.replica_set.as_deref(), Some("rs0"));

        let mut blank = profile(SslMode::Disable, "127.0.0.1", "app");
        blank.auth_source = Some("   ".to_string());
        blank.replica_set = Some("".to_string());
        let resolved = target(&blank, None).unwrap();
        assert_eq!(resolved.auth_source, None);
        assert_eq!(resolved.replica_set, None);

        let mut bad_source = profile(SslMode::Disable, "127.0.0.1", "app");
        for auth_source in ["bad source", "a/b", "a.b", "$x", "a:b"] {
            bad_source.auth_source = Some(auth_source.to_string());
            assert!(
                matches!(
                    target(&bad_source, None),
                    Err(Error::Refused(Refusal::Driver(_)))
                ),
                "{auth_source}"
            );
        }

        let mut bad_set = profile(SslMode::Disable, "127.0.0.1", "app");
        for replica_set in ["bad set", "a/b", "a@b", "a:b", "a|b", "a b"] {
            bad_set.replica_set = Some(replica_set.to_string());
            assert!(
                matches!(
                    target(&bad_set, None),
                    Err(Error::Refused(Refusal::Driver(_)))
                ),
                "{replica_set}"
            );
        }
    }

    #[tokio::test]
    async fn refuses_unsafe_queries_and_unsupported_features() {
        let session = test_session("admin");
        assert!(session.state().read_only);
        assert_eq!(session.current_schema(), Some("admin".into()));
        assert_eq!(session.engine(), Engine::Mongo);
        assert_eq!(session.server(), Engine::Mongo);
        assert_eq!(session.transport(), Some(Transport::Plain));

        for statement in [
            r#"{"collection":"c","filter":{"$where":"this.a==1"}}"#,
            r#"{"collection":"c","filter":{"$function":{"body":"x"}}}"#,
            r#"{"collection":"c","pipeline":[{"$out":"other"}]}"#,
            r#"{"collection":"c","pipeline":[{"$match":{}},{"$merge":{"into":"other"}}]}"#,
            r#"{"collection":"c","update":{"$set":{"a":1}}}"#,
            r#"{"collection":"c","delete":{}}"#,
            r#"[{"collection":"c"}]"#,
            "not json",
        ] {
            let failure = session
                .execute_reporting(None, statement, 10, false)
                .await
                .unwrap_err();
            assert_eq!(
                failure.error,
                Error::Refused(Refusal::UnsafeFilter),
                "{statement}"
            );
        }

        let request = PageRequest {
            table: TableRef {
                schema: "admin".into(),
                name: "c".into(),
            },
            filter: Some(r#"{"$where":"true"}"#.into()),
            sort: Vec::new(),
            offset: 0,
            limit: 10,
        };
        assert_eq!(
            session.fetch_page(&request).await.unwrap_err(),
            Error::Refused(Refusal::UnsafeFilter)
        );
        assert_eq!(
            session.count_rows(&request).await.unwrap_err(),
            Error::Refused(Refusal::UnsafeFilter)
        );
        assert_eq!(
            session
                .stream(
                    None,
                    r#"{"collection":"c","filter":{"$where":"true"}}"#,
                    Box::new(Sink)
                )
                .await
                .unwrap_err(),
            Error::Refused(Refusal::UnsafeFilter)
        );

        assert_eq!(
            session.set_read_only(false).await.unwrap_err(),
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Writes))
        );
        assert!(session.set_read_only(true).await.is_ok());
        assert!(session.set_commit_mode(CommitMode::Manual).await.is_ok());
        assert!(session.commit().await.is_ok());
        assert!(session.rollback().await.is_ok());
        assert_eq!(
            session.expire_idle(Duration::from_secs(1)).await.unwrap(),
            None
        );

        let failure = session
            .apply_reporting(&request.table, &[], false)
            .await
            .unwrap_err();
        assert_eq!(
            failure.error,
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Editing))
        );
        let import = CsvImport {
            path: PathBuf::new(),
            format: CsvFormat::default(),
            table: request.table.clone(),
            columns: Vec::new(),
            first: Vec::new(),
            done: Default::default(),
        };
        assert_eq!(
            session.import(&import).await.unwrap_err(),
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Import))
        );
        let failure = match session
            .safe_run_reporting(None, Work::Script(Vec::new()), 10, Duration::from_secs(1))
            .await
        {
            Ok(_) => panic!("expected safe run refusal"),
            Err(failure) => failure,
        };
        assert_eq!(
            failure.error,
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Writes))
        );
        assert_eq!(
            session.server_sessions().await.unwrap_err(),
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Sessions))
        );
        let seen = ServerSession {
            id: 1,
            user: String::new(),
            database: String::new(),
            client: String::new(),
            state: String::new(),
            seconds: None,
            statement: None,
            blocked_by: Vec::new(),
            opened: None,
            statement_opened: None,
            busy: false,
            own: false,
        };
        assert_eq!(
            session
                .end_session(&seen, SessionAction::Cancel)
                .await
                .unwrap_err(),
            Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Sessions))
        );

        assert!(session.use_schema("app").await.is_ok());
        assert_eq!(session.current_schema(), Some("app".into()));
        assert!(matches!(
            session.use_schema("bad db").await,
            Err(Error::Refused(Refusal::Driver(_)))
        ));
        assert!(session.cancel().await.is_ok());
    }
}
