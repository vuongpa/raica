mod support;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use mongodb::{
    Client, IndexModel,
    bson::{Bson, Document, doc},
    options::IndexOptions,
};
use raica_domain::{
    Cell, Column, ConnectionProfile, Engine, Error, Feature, Outcome, PageRequest, ReadLimits,
    Refusal, RowSink, Sort, SslMode, TableKind, Transport,
};
use raica_drivers::registry;
use support::*;

fn profile(ssl: SslMode, host: &str, database: &str) -> ConnectionProfile {
    ConnectionProfile {
        engine: Engine::Mongo,
        host: host.into(),
        port: Some(1),
        user: "root".into(),
        database: database.into(),
        ssl,
        ..Default::default()
    }
}

fn limits() -> ReadLimits {
    ReadLimits {
        rows: 100,
        bytes: 64 * 1024,
        cell_bytes: 1024,
        time: Duration::from_secs(5),
    }
}

#[test]
fn the_registry_has_a_mongo_driver() {
    let driver = registry().driver(Engine::Mongo).expect("mongo driver");
    assert_eq!(driver.engine(), Engine::Mongo);
}

#[tokio::test]
async fn tools_cannot_run_queries_on_mongo() {
    let driver = registry().driver(Engine::Mongo).unwrap();
    let profile = profile(SslMode::Disable, "127.0.0.1", "app");
    let outcome = driver
        .read_only_query(&profile, None, r#"{"collection":"c"}"#, limits())
        .await;
    assert!(matches!(
        outcome,
        Err(Error::Refused(Refusal::Unsupported(
            Engine::Mongo,
            Feature::AiTools
        )))
    ));
}

#[tokio::test]
async fn tls_modes_that_were_not_checked_are_refused() {
    let driver = registry().driver(Engine::Mongo).unwrap();
    for ssl in [SslMode::Require, SslMode::VerifyCa, SslMode::VerifyFull] {
        let profile = profile(ssl, "127.0.0.1", "app");
        let outcome = driver.connect(&profile, Some("pw")).await;
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{ssl:?}: {:?}",
            outcome.err()
        );
    }
}

#[tokio::test]
async fn bad_hosts_and_database_names_are_refused() {
    let driver = registry().driver(Engine::Mongo).unwrap();
    for host in ["/tmp/mongo.sock", "bad host", "a@b", "a?b", "a#b", "a/b"] {
        let profile = profile(SslMode::Disable, host, "app");
        let outcome = driver.connect(&profile, Some("pw")).await;
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{host}: {:?}",
            outcome.err()
        );
    }
    for database in ["bad db", "bad/db", "bad.db"] {
        let profile = profile(SslMode::Disable, "127.0.0.1", database);
        let outcome = driver.connect(&profile, Some("pw")).await;
        assert!(
            matches!(outcome, Err(Error::Refused(Refusal::Driver(_)))),
            "{database}: {:?}",
            outcome.err()
        );
    }
}

#[derive(Default)]
struct Shared {
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
    finished: bool,
}

struct Sink(Arc<Mutex<Shared>>);

impl RowSink for Sink {
    fn row(&mut self, _columns: &[Column], cells: Vec<Cell>) -> raica_domain::Result<()> {
        self.0.lock().unwrap().rows.push(cells);
        Ok(())
    }

    fn finish(&mut self, columns: &[Column]) -> raica_domain::Result<()> {
        let mut shared = self.0.lock().unwrap();
        shared.columns = columns.iter().map(|column| column.name.clone()).collect();
        shared.finished = true;
        Ok(())
    }
}

#[tokio::test]
#[ignore = "needs MongoDB on 127.0.0.1:27017"]
async fn mongo_reads_and_refuses_writes() {
    let client = Client::with_uri_str("mongodb://127.0.0.1:27017")
        .await
        .unwrap();
    let seed = client.database("raica_test");
    seed.drop().await.unwrap();
    let orders_collection = seed.collection::<Document>("orders");
    orders_collection
        .insert_many(vec![
            doc! {"_id": 1i32, "customer": "alice", "amount": 10i32, "tags": ["a"]},
            doc! {"_id": 2i32, "customer": "alice", "amount": 30i32, "tags": ["b"], "note": Bson::Null},
            doc! {"_id": 3i32, "customer": "bob", "amount": 20i32},
            doc! {"_id": 4i32, "customer": "carol", "amount": 20i32, "tags": [], "note": "ok"},
        ])
        .await
        .unwrap();
    orders_collection
        .create_index(
            IndexModel::builder()
                .keys(doc! {"customer": 1i32, "amount": -1i32})
                .options(
                    IndexOptions::builder()
                        .name("customer_amount".to_string())
                        .unique(true)
                        .build(),
                )
                .build(),
        )
        .await
        .unwrap();
    seed.run_command(doc! {
        "create": "order_view",
        "viewOn": "orders",
        "pipeline": [{"$match": {"amount": {"$gte": 20i32}}}],
    })
    .await
    .unwrap();

    let result = run_against_mongo().await;
    seed.drop().await.ok();
    result
}

async fn run_against_mongo() {
    let profile = ConnectionProfile {
        engine: Engine::Mongo,
        host: "127.0.0.1".into(),
        port: Some(27017),
        user: String::new(),
        database: "raica_test".into(),
        ssl: SslMode::Disable,
        ..Default::default()
    };
    let session = registry()
        .driver(Engine::Mongo)
        .unwrap()
        .connect(&profile, None)
        .await
        .unwrap();
    assert!(session.state().read_only);
    assert_eq!(session.current_schema().as_deref(), Some("raica_test"));
    assert_eq!(session.transport(), Some(Transport::Plain));

    let databases = session.databases().await.unwrap();
    assert!(
        databases.iter().any(|name| name == "raica_test"),
        "{databases:?}"
    );
    let schemas = session.schemas().await.unwrap();
    assert!(schemas.iter().any(|name| name == "admin"), "{schemas:?}");

    let tables = session.tables("raica_test").await.unwrap();
    assert!(
        tables
            .iter()
            .any(|table| table.table.name == "orders" && table.kind == TableKind::Table),
        "{tables:?}"
    );
    assert!(
        tables
            .iter()
            .any(|table| table.table.name == "order_view" && table.kind == TableKind::View),
        "{tables:?}"
    );
    assert!(
        !tables
            .iter()
            .any(|table| table.table.name.starts_with("system.")),
        "{tables:?}"
    );

    let orders = table("raica_test", "orders");
    let structure = session.structure(&orders).await.unwrap();
    let names: Vec<&str> = structure
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names[0], "_id");
    assert_eq!(names.len(), 5, "{names:?}");
    for name in ["customer", "amount", "tags", "note"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let column = |name: &str| {
        structure
            .columns
            .iter()
            .find(|column| column.name == name)
            .unwrap()
    };
    assert!(column("_id").primary_key);
    assert_eq!(column("_id").type_name, "int");
    assert_eq!(column("customer").type_name, "string");
    assert!(!column("customer").nullable);
    assert_eq!(column("amount").type_name, "int");
    assert_eq!(column("tags").type_name, "array");
    assert!(column("tags").nullable);
    assert_eq!(column("note").type_name, "string");
    assert!(column("note").nullable);
    let id_index = structure
        .indexes
        .iter()
        .find(|index| index.name == "_id_")
        .expect("_id index");
    assert!(id_index.primary);
    assert_eq!(id_index.columns, vec!["_id".to_string()]);
    let custom = structure
        .indexes
        .iter()
        .find(|index| index.name == "customer_amount")
        .expect("custom index");
    assert!(!custom.primary);
    assert!(custom.unique);
    assert_eq!(
        custom.columns,
        vec!["customer".to_string(), "amount".to_string()]
    );
    assert!(structure.constraints.is_empty());
    assert!(structure.foreign_keys.is_empty());
    assert!(structure.references.is_empty());
    assert!(structure.ddl.is_none());
    assert!(session.objects("raica_test").await.unwrap().is_empty());

    let request = PageRequest {
        table: orders.clone(),
        filter: Some(r#"{"customer":"alice"}"#.into()),
        sort: vec![Sort {
            column: "amount".into(),
            descending: true,
        }],
        offset: 0,
        limit: 1,
    };
    let page = session.fetch_page(&request).await.unwrap();
    assert_eq!(page.rows.len(), 1);
    assert!(page.truncated);
    assert_eq!(page.columns[0].name, "_id");
    assert_eq!(page.rows[0][0].as_text(), Some("2"));
    assert_eq!(page.rows[0][1].as_text(), Some("alice"));
    assert_eq!(page.rows[0][2].as_text(), Some("30"));

    let mut next = request.clone();
    next.offset = 1;
    let page = session.fetch_page(&next).await.unwrap();
    assert_eq!(page.rows.len(), 1);
    assert!(!page.truncated);
    assert_eq!(page.rows[0][0].as_text(), Some("1"));
    assert_eq!(page.rows[0][2].as_text(), Some("10"));

    let paged = PageRequest {
        table: orders.clone(),
        filter: None,
        sort: vec![Sort {
            column: "_id".into(),
            descending: false,
        }],
        offset: 0,
        limit: 2,
    };
    let page = session.fetch_page(&paged).await.unwrap();
    assert!(page.truncated);
    let ids: Vec<&str> = page
        .rows
        .iter()
        .map(|row| row[0].as_text().unwrap())
        .collect();
    assert_eq!(ids, ["1", "2"]);
    let mut second = paged.clone();
    second.offset = 2;
    let page = session.fetch_page(&second).await.unwrap();
    assert!(!page.truncated);
    let ids: Vec<&str> = page
        .rows
        .iter()
        .map(|row| row[0].as_text().unwrap())
        .collect();
    assert_eq!(ids, ["3", "4"]);

    let bad_filter = PageRequest {
        table: orders.clone(),
        filter: Some(r#"{"$where":"this.a == 1"}"#.into()),
        sort: Vec::new(),
        offset: 0,
        limit: 10,
    };
    assert_eq!(
        session.fetch_page(&bad_filter).await.unwrap_err(),
        Error::Refused(Refusal::UnsafeFilter)
    );
    assert_eq!(
        session.count_rows(&bad_filter).await.unwrap_err(),
        Error::Refused(Refusal::UnsafeFilter)
    );

    let count_request = PageRequest {
        table: orders.clone(),
        filter: None,
        sort: Vec::new(),
        offset: 0,
        limit: 10,
    };
    assert_eq!(session.count_rows(&count_request).await.unwrap(), 4);
    let count_request = PageRequest {
        table: orders.clone(),
        filter: Some(r#"{"customer":"alice"}"#.into()),
        sort: Vec::new(),
        offset: 0,
        limit: 10,
    };
    assert_eq!(session.count_rows(&count_request).await.unwrap(), 2);

    let outcome = session.execute(
        None,
        r#"{"collection":"orders","filter":{"customer":"bob"},"projection":{"_id":0,"customer":1,"amount":1},"sort":{"amount":1},"limit":10}"#,
        10,
    ).await
    .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    let names: Vec<&str> = result
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names, ["customer", "amount"]);
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0][0].as_text(), Some("bob"));
    assert_eq!(result.rows[0][1].as_text(), Some("20"));
    assert!(!result.truncated);

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","filter":{"customer":"bob"},"maxTimeMS":5000}"#,
            10,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 1);
    assert!(!result.truncated);

    let outcome = session.execute(
        None,
        r#"{"collection":"orders","pipeline":[{"$group":{"_id":"$customer","total":{"$sum":"$amount"}}},{"$sort":{"_id":1}}]}"#,
        10,
    ).await
    .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    let names: Vec<&str> = result
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(names, ["_id", "total"]);
    let collected: Vec<(String, String)> = result
        .rows
        .iter()
        .map(|row| {
            (
                row[0].as_text().unwrap().to_string(),
                row[1].as_text().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        collected,
        vec![
            ("alice".to_string(), "40".to_string()),
            ("bob".to_string(), "20".to_string()),
            ("carol".to_string(), "20".to_string()),
        ]
    );

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","pipeline":[{"$match":{"customer":"bob"}}],"maxTimeMS":5000}"#,
            10,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 1);

    let outcome = session
        .execute(None, r#"{"collection":"orders","sort":{"_id":1}}"#, 2)
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 2);
    assert!(result.truncated);

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","sort":{"_id":1},"limit":2}"#,
            10,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 2);
    assert!(!result.truncated);

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","sort":{"_id":1},"limit":10}"#,
            2,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 2);
    assert!(result.truncated);

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","sort":{"_id":1},"limit":0}"#,
            10,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 4);
    assert!(!result.truncated);

    let outcome = session
        .execute(
            None,
            r#"{"collection":"orders","pipeline":[{"$sort":{"_id":1}}]}"#,
            2,
        )
        .await
        .unwrap();
    let Outcome::Rows(result) = outcome.outcome else {
        panic!("expected rows");
    };
    assert_eq!(result.rows.len(), 2);
    assert!(result.truncated);

    for statement in [
        r#"{"collection":"orders","filter":{"$where":"this.a == 1"}}"#,
        r#"{"collection":"orders","filter":{"$expr":{"$function":{"body":"function(){return true}"}}}}"#,
        r#"{"collection":"orders","pipeline":[{"$out":"stolen"}]}"#,
        r#"{"collection":"orders","pipeline":[{"$match":{}},{"$merge":{"into":"stolen"}}]}"#,
        r#"{"update":"orders","updates":[{"q":{},"u":{"$set":{"a":1}}}]}"#,
        r#"{"collection":"orders","update":{"$set":{"a":1}}}"#,
        r#"{"delete":"orders","deletes":[{"q":{},"limit":0}]}"#,
        r#"[{"collection":"orders"}]"#,
    ] {
        assert_eq!(
            session.execute(None, statement, 10).await.unwrap_err(),
            Error::Refused(Refusal::UnsafeFilter),
            "{statement}"
        );
    }

    assert_eq!(
        session.set_read_only(false).await.unwrap_err(),
        Error::Refused(Refusal::Unsupported(Engine::Mongo, Feature::Writes))
    );

    let shared = Arc::new(Mutex::new(Shared::default()));
    session
        .stream(
            None,
            r#"{"collection":"orders","filter":{"customer":"alice"},"sort":{"amount":1}}"#,
            Box::new(Sink(shared.clone())),
        )
        .await
        .unwrap();
    {
        let collected = shared.lock().unwrap();
        assert!(collected.finished);
        assert_eq!(collected.columns[0], "_id");
        assert_eq!(collected.rows.len(), 2);
        assert_eq!(collected.rows[0][2].as_text(), Some("10"));
        assert_eq!(collected.rows[1][2].as_text(), Some("30"));
    }

    session.use_schema("admin").await.unwrap();
    assert_eq!(session.current_schema().as_deref(), Some("admin"));
    session.use_schema("raica_test").await.unwrap();
    assert_eq!(session.current_schema().as_deref(), Some("raica_test"));
}
