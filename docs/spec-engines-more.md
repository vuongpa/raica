# Raica: engine ngoài đợt 2

Bổ sung cho `spec-engines.md`. Số phiên bản crate tra crates.io ngày 28/12/2026; chỗ ghi "chưa kiểm" phải kiểm trên server thật trước khi bật.

## Hiện trạng

`Engine` có 9 biến thể: `Postgres`, `Cockroach`, `Mysql`, `Mariadb`, `Tidb`, `Sqlite`, `Oracle`, `Mongo`, `Redis`. Oracle, Mongo và Redis mới ở phase A chỉ đọc (`writes: None`). ClickHouse, DuckDB, SQL Server mới nằm trong spec, chưa có code. Mọi engine mới dưới đây theo đúng khung đó: bắt đầu `writes: None`, chỉ đọc, mở ghi từng phần sau khi có test trên server thật.

## 1. Toàn bộ DB có thể thêm

### 1.1 Dùng lại driver + dialect đang có

Nói giao thức PostgreSQL hoặc MySQL sẵn có. Đắt nhất là test giao thức đầy đủ và luật phân loại câu lệnh.

| Server | Wire | Khác đủ lớn để cần engine riêng | Test / RAM | Công sức – giá trị |
|---|---|---|---|---|
| **YugabyteDB** | PG :5433, `version()` có `-YB-` | Nhiều GUC bỏ qua, view thống kê thiếu cột, `LISTEN/NOTIFY` không có | image 0,5–1 GB, RAM ≥2 GB | Vừa – Cao |
| **PlanetScale / Vitess** | MySQL | Cross-shard `MULTI` chỉ best-effort (partial commit); `TWOPC` mới ACID; không stored procedure | nhiều container, RAM ~2 GB | Vừa (khoá ghi) – Cao |
| **CrateDB** | PG :5432 | Không transaction đa câu/rollback; DDL riêng | ~250 MB, RAM ~1 GB | Vừa – Trung bình |
| **SingleStore** | MySQL | Dialect rowstore/columnstore, shard; license hạn chế | ~3 GB, RAM ≥4 GB | Cao – Trung bình/Cao |
| **QuestDB** | PG :8812 | Không `DELETE`, thiếu nhiều lệnh; read-only theo user `pg.readonly.user` | ~200 MB, RAM ~500 MB–1 GB | Vừa – Trung bình |
| **StarRocks / Doris** | MySQL :9030 | OLAP không rollback, DML hạn chế | 1–2 container, RAM 2–4 GB | Vừa/Cao – Trung bình |
| **Materialize / RisingWave** | PG | Streaming, không rollback đầy đủ | ~300 MB, RAM 1–2 GB | Vừa – Thấp/Trung bình |
| **Greenplum** | PG | Fork PG 12, `DISTRIBUTED BY` | ~1 GB, RAM ≥2 GB | Vừa – Thấp/Trung bình |
| **OceanBase** | MySQL/PG | Multi-tenant, `SET`/hint riêng | 1–2 GB, RAM ≥4 GB | Cao – Thấp/Trung bình |
| **Redshift** | PG | Lệch PG rất nhiều, `COPY`/`UNLOAD` ghi ra S3; không test local | AWS | Khó – Trung bình |

Không cần engine mới, chỉ nhận diện tên server hoặc luật nhỏ: Aurora/RDS/Neon/Supabase/AlloyDB, MySQL HeatWave/Cloud SQL/Azure (là PostgreSQL/MySQL thật); TimescaleDB, Citus (extension); Babelfish (sau khi có T-SQL); PgBouncer/ProxySQL (proxy).

### 1.2 Engine SQL mới cần driver mới

Ngoài ClickHouse, DuckDB, SQL Server:

| Engine | Crate | Ghi chú | Công sức – giá trị |
|---|---|---|---|
| **Trino/Presto** | `trino-rust-client` 0.13 MIT, HTTP | 1 container, read-only trước | Vừa – Cao |
| **Firebird** | `rsfbclient` 0.31 MIT (native) / `firebird-wire` 0.1 (pure Rust, chưa chín) | container ~100 MB | Vừa – Trung bình/Cao |
| **Turso/libSQL** | `libsql` 0.10 MIT / `turso` 0.9 pre-release | dùng lại `Dialect::Sqlite` | Thấp–Vừa – Trung bình/Cao |
| **Snowflake** | `snowflake-api` 0.14 Apache | Chỉ key-pair, DDL auto-commit, không container | Cao – Cao |
| **BigQuery** | `google-cloud-bigquery` 0.21 Apache | Crate chính thức, không container | Cao – Cao |
| **Spanner** | `google-cloud-spanner` 0.36 Apache | gRPC, có emulator | Cao – Trung bình/Thấp |
| **Databricks SQL** | Không có crate, tự viết REST | | Cao – Trung bình/Cao |
| **DB2** | `ibm_db` (native CLI) | image 2–3 GB | Cao – Trung bình |
| **Cassandra/ScyllaDB** | `scylla` 1.10 MIT/Apache | CQL, không phải SQL, cần UI riêng | Cao – Trung bình |

Không nên làm: Informix, SAP ASE, Teradata, H2/HSQLDB/Derby (chỉ JDBC/JVM), Redshift hiện tại.

### 1.3 Không phải SQL

Cần chế độ UI riêng, không nhét vào `Dialect`/`Link`/Safe run/ledger hiện tại. Thứ tự giá trị: MongoDB → Redis/Valkey → Elasticsearch/OpenSearch → Neo4j → InfluxDB → DynamoDB. Memcached (không duyệt key đầy đủ), Kafka (không phải DB) không nên làm.

### 1.4 Embedded

DuckDB (đã planned), Turso/libSQL, MotherDuck (chỉ là chế độ sau DuckDB, không mở `ATTACH` khi chưa kiểm).

### 1.5 Thứ tự đề xuất sau SQL Server

1. YugabyteDB
2. Trino
3. Firebird
4. PlanetScale/Vitess (khoá ghi trước)
5. CrateDB
6. SingleStore
7. Snowflake hoặc BigQuery
8. Turso/libSQL
9. Databricks SQL
10. Spanner, QuestDB, Materialize, Greenplum, StarRocks, RisingWave khi có nhu cầu
11. MongoDB, Redis, Elasticsearch, Neo4j, InfluxDB, DynamoDB: chỉ khi sản phẩm mở rộng ngoài SQL và đã có chế độ UI riêng
12. DB2, Cassandra: khi có khách hàng thật

Không làm: Informix, SAP ASE, Teradata, H2, HSQLDB, Derby, Memcached, Kafka, DataFusion, Redshift (chưa test được), MotherDuck riêng.

## 2. Giả định SQL trong lõi

Toàn bộ lõi giả định SQL/relational:

- `Session` nhận `statement: &str`; `ManagedSession` tách câu bằng `parts(statement, dialect)`, phân loại `risk_of`/`Effect`/`safety_of`, `save` sinh `UPDATE/DELETE/INSERT` (`crates/raica-drivers/src/session.rs:78-270`).
- `Link` là trait SQL text (`link.rs:35-119`). `Lease` gửi `BEGIN`/`ROLLBACK`/`COMMIT`/`SAVEPOINT raica_apply` (`lease.rs:325-633`). `Ledger` là máy trạng thái transaction SQL (`ledger.rs:12-150`). `safe_run::Plan` chỉ có Script/Changes/Undo/Import. Undo dựa `rowid`, `FOR UPDATE`, PK.
- Domain: `TableRef{schema,name}`, `TableStructure`, `ResultSet{columns,rows}` + `Cell::{Null,Text,Binary}`, `PageRequest{table,filter: Option<String>,sort,...}`, `Refusal` ngập lỗi SQL.
- `Capabilities` bắt buộc `dialect: Dialect` (`profile.rs:86-99`). `Dialect` chỉ Postgres/MySQL/SQLite + `Rules` SQL.
- UI: navigator database→schema→table→column; sql editor + `sql/{lex,split,format,highlight,assist,risk,effect}`; grid edit khoá theo PK; `pro/*` toàn SQL.
- Test `engine_boundaries.rs:53-89` chỉ cho phép nhắc `Engine::<Variant>` trong `profile.rs`, `url.rs`, `import.rs` của domain và ba thư mục driver SQL.

Hệ quả: engine SQL mới đi thẳng vào khung hiện có. MongoDB/Redis phải nới domain (`Layout`, `ReadOnly`, `Language`/`dialect: Option<Dialect>`, `SavedTab`, `Session` hoặc đường riêng) và UI riêng; không nên nhét vào `Dialect` giả.

## 3. MongoDB

**Mức khó: 4,5/5. Đề xuất: chưa làm ngay; nếu làm chỉ phase A đọc.**

- Crate: `mongodb` 3.11.0, Apache-2.0, MSRV 1.94.1. TLS `rustls-tls` kéo `aws-lc-rs`/`aws-lc-sys`, không có lựa chọn `ring` (cùng lý do spec loại `tiberius`). Không có custom connector/verifier. `retry_writes` mặc định `true`, phải tắt.
- TLS/tunnel: `verify-ca` không làm được; `verify-full` một host qua `ca_file_path`, không có CA file thì dùng webpki-roots; tunnel thay host thành `127.0.0.1` nên chỉ `disable`/`require`; `tunnel::reach` thêm nhánh gửi `hello` (server không có banner).
- Auth: SCRAM-SHA-256/1 đủ; profile thiếu `authSource`/`replicaSet`, phải thêm trường hoặc tăng `CONNECTIONS_VERSION`. Từ chối `mongodb+srv`, nhiều host.
- Map: `Layout::Databases` (database = schema, collection = table, document = row). Structure suy từ mẫu + `listIndexes` + `_id`. Lưới gom field cấp 1; document lồng/array thành JSON text; missing = `Cell::Null`. Query là JSON filter/pipeline, không nhận cú pháp mongosh JS; parse JSON → BSON một lần.
- An toàn: MongoDB không có chế độ read-only phía server (`authorization` mặc định tắt, audit chỉ Enterprise) → `ReadOnly::ByTextCheck`, `ai_tools: false`, allowlist lệnh đọc, nhắc dùng role `read`. `security.javascriptEnabled` mặc định bật (8.0 deprecate, vẫn bật) → reject `$where`/`$function`/`$accumulator`/`mapReduce`/`eval`/BSON `Code` ở mọi độ sâu. `$out`/`$merge` ghi thật (kể cả trong `$facet`/`$lookup`/`$unionWith`) → reject. Chặn `applyOps`, `setParameter`, mọi write/admin/DDL. Multi-doc transaction chỉ trên replica set; standalone không có rollback. `retry_writes(false)`, commit đứt mạng báo `CommitUnknown`.
- Phase A: `Engine::Mongo`, scheme `mongodb://`; `Address::Server { port: 27017, user: "" }`, `Layout::Databases`, `ReadOnly::ByTextCheck`, `writes: None`, các cờ sessions/explain/compare/slow = false. Đọc: database → collection/view, structure, lưới động, tab filter JSON/pipeline, sort `_id` cuối, phân trang `skip/limit` (cảnh báo skip lớn), export CSV/JSON/Markdown, huỷ `maxTimeMS` + best effort. UI ẩn sửa lưới/import/undo/Safe run/sessions/explain/so sánh/AI tools.
- Phase B (không khuyến nghị sớm): chỉ trên replica set, `RowWritesOnly`, `editing: true`, `undo: false`, `import: false`; sửa theo `_id` BSON typed, đúng 1 document cho mỗi thay đổi, trong transaction `readConcern: snapshot` + `writeConcern: majority`; standalone từ chối ghi.
- Test: `mongo:8 --wiredTigerCacheSizeGB 0.25` port 53313; replica set một node port 53314 cho transaction. Server SSPL-1.0; chạy container test nội bộ không kích hoạt §13, không nhúng image/binary vào sản phẩm. RAM ước ~350–500 MB RSS.

## 4. Redis (và Valkey)

**Mức khó trung bình–cao. Đề xuất: làm bản A chỉ đọc; chưa ghi/cluster/sentinel.**

- Crate: `redis` 1.8.6 BSD-3-Clause, MSRV 1.88, `default-features = false`, features `tokio-comp` + `tokio-rustls-comp`. Tránh 2.0.0-rc.7 (MSRV 1.96). Không chọn `fred` (cũ hơn). Kiểm `cargo tree -i aws-lc-sys`.
- TLS: crate không biểu diễn `verify-ca` → từ chối như SQL Server, giữ `disable/prefer/require/verify-full`.
- Không dùng `Dialect` SQL: thêm `Language::Redis` (hoặc `dialect: Option<Dialect>`), `Layout::Keys`, `SavedTab` mới cho key browser + console chỉ đọc. `ManagedSession`/`Link`/Safe run không dùng cho Redis.
- Dữ liệu: DB index 0–15; key list Key/Type/TTL qua `SCAN`; value: string (`STRLEN` + `GETRANGE` cắt), hash `HSCAN`, list `LRANGE` theo trang, set `SSCAN`, zset `ZSCAN`/`ZRANGE`, stream `XRANGE`/`XINFO`, JSON module chặn hoặc allowlist sau. Binary không UTF-8 → `Cell::Binary(len)`.
- An toàn: không có read-only theo kết nối (replica-only/cluster `READONLY` không phải chế độ chung). Dùng default-deny: chỉ lệnh có flag `readonly` từ `COMMAND INFO`, cache theo server, tra subcommand cho container; cấm `write/admin/module/pubsub/blocking/noscript/script_runner`. Đã kiểm: `EVAL`/`EVALSHA`/`FCALL` **không có cả `write` lẫn `readonly`** → kiểm `write` đơn thuần sẽ lọt. `CONFIG`/`OBJECT`/`CLIENT`/`ACL`/`MODULE`/`XINFO` top-level không flags → tra subcommand. `KEYS` có `readonly` + `dangerous`. Gợi ý ACL: `ACL SETUSER raica on >pass ~* +@read -@dangerous +info +command +ping +select`; tắt `CLIENT SETINFO` bằng `set_skip_set_lib_name()`. Rủi ro O(N) treo server single-thread (`KEYS`, `SORT`, `LRANGE 0 -1`, `GET` value lớn), blocking/pubsub (`BLPOP`, `SUBSCRIBE`, `MONITOR`), `CONFIG SET`/`DEBUG`/`SHUTDOWN`/`ACL`/`MODULE`/`EVAL`/Lua, `RESTORE`/`MIGRATE`, cluster redirect, race `SELECT` trên connection dùng chung.
- Capabilities: `Address::Server { port: 6379, user: "default" }`, `Layout::Keys`, `ReadOnly::ByTextCheck`, `writes: None`, các cờ false.
- Phase: R0 domain/`Language`/`Layout::Keys`/`Session`/`SavedTab`, R1 nối/TLS/SSH/từ chối cluster, R2 phân loại lệnh + test ghi bị chặn, R3 key browser + console. Ghi key/TTL: chưa nên làm (không rollback, undo khó vì race, rủi ro treo queue/session).
- Valkey: dùng chung driver/engine, nhận scheme `valkey://`/`valkeys://`, nhận diện qua `INFO server`; chưa cần `Engine::Valkey`.
- Test: `redis:8` (~55–59 MB, RAM ~20–50 MB, license RSALv2/SSPLv1/AGPLv3) hoặc `valkey/valkey:8` (~44 MB, BSD-3). Không cần cluster/sentinel; thêm test ACL chỉ đọc.

## 5. Oracle

**Mức khó 5/5. Đề xuất: chưa làm ngay; chỉ phase A nếu có nhu cầu rõ và người dùng tự cài Instant Client.**

- Crate: `oracle` 0.6.3 (kubo/rust-oracle), UPL-1.0 OR Apache-2.0, bọc ODPI-C (biên dịch C), runtime bắt buộc Oracle Client 11.2+ (`libclntsh`), API blocking, có `break_execution`. `oracle-rs` 0.1.7 thuần Rust nhưng 0.1.x, dừng 3/2026, còn lỗi giao thức nghiêm trọng (mất đồng bộ khi cancel, hang bind dài, rò cursor, che ORA error) → không dùng. Không có crate pure Rust chín.
- Đóng gói: Instant Client độc quyền, OTN license có điều kiện (không thu phí, cấm benchmark, audit...). Không bundle vào `.deb`/app macOS; để người dùng tự cài, Raica dò thư mục. Linux x64 ZIP ~137 MB, macOS arm64 DMG ~136 MB.
- Tunnel/TLS: TNS 1521 qua SSH `-L` được; probe cần nhánh Oracle (listener không nói trước). RAC/SCAN redirect không qua được tunnel một cổng. TCPS/wallet do Instant Client làm, không dùng rustls Raica; chưa kiểm thì từ chối.
- Dialect/rủi ro: PL/SQL block/`CALL`/`EXECUTE IMMEDIATE`/`COMMIT` trong procedure/`PRAGMA AUTONOMOUS_TRANSACTION` (kể cả function gọi từ SELECT) phá rollback; DDL implicit commit trước và sau, kể cả DDL lỗi; `SET TRANSACTION READ ONLY` quá yếu (SYS bỏ qua, còn `ALTER SESSION`/`ALTER SYSTEM`/`LOCK TABLE`); `SELECT FOR UPDATE`; `EXPLAIN PLAN FOR` ghi `PLAN_TABLE`; `DBMS_*`/`UTL_*`/dblink `@`; `WITH FUNCTION`; `NEXTVAL` không rollback; empty string = NULL; `OFFSET/FETCH`, `DUAL`, `q'[...]'`, dấu `/` và `;`; tên không quote lưu chữ hoa; NUMBER/NLS/TIMESTAMP phải giữ chính xác.
- Phase A: `writes: None`, `ReadOnly::ByTextCheck`, `Layout::Schemas` (mới), các cờ false, không AI tools; chỉ SELECT/WITH một câu, chặn package/FOR UPDATE/block/NEXTVAL/dblink; có thể bọc thêm `SET TRANSACTION READ ONLY` rồi rollback.
- Phase B: `RowWritesOnly`, Safe run chỉ một câu INSERT/UPDATE/DELETE/MERGE trên bảng local không trigger; sửa lưới chỉ theo PK; `undo: false`, `import: false`; driver sync chạy thread riêng; savepoint để phát hiện commit ngầm; xử lý virtual/identity/GTT/external/trigger.
- Test: `gvenzl/oracle-free:23.26.4-slim` 853 MB nén, faststart 1,68 GB; RAM ≥2 GB; khởi động lần đầu 2–5 phút; `ORACLE_PASSWORD`, service `FREEPDB1`; Docker Hub không cần tài khoản Oracle, official registry trả 401.

## 6. Việc phải nới nếu mở ngoài SQL

- `Capabilities`: bỏ ràng buộc `dialect: Dialect` hoặc thêm `language: Language` (Sql/Json/Command); thêm `Layout::Keys`, `Layout::Schemas` nếu cần; thêm `ReadOnly` tên đúng nghĩa (`ByCommandCheck`?) nếu đổi tên thì sửa cả TiDB/ClickHouse.
- `Session`/timeline: MongoDB/Redis không đi qua `ManagedSession`/`Lease`/`Ledger`/`safe_run`; cần đường session riêng hoặc `Writes::None` chặn ở đầu mọi lối vào.
- UI: navigator theo collection/keyspace; tab truy vấn JSON (Mongo) hoặc console lệnh (Redis); ẩn SQL editor, pro/*, sửa lưới, import, undo, Safe run.
- Test `engine_boundaries.rs`: mở whitelist cho thư mục driver mới; `CONNECTIONS_VERSION` tăng.
- Ước lượng: MongoDB/Redis ~8–12 file domain, ~10–15 file driver, ~20–30 file app; Oracle ~8–12 file domain, ~6–8 file app, ~8–10 file driver mới.
