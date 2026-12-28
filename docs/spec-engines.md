# Raica: thêm engine

Bổ sung cho `spec.md`. Engine ngoài đợt 2, gồm MongoDB, Redis, Oracle và toàn cảnh DB khác: xem `spec-engines-more.md`. Lời hứa giữ nguyên: khó làm hỏng dữ liệu production. Engine nào chưa giữ được một phần lời hứa thì Raica tắt phần đó: giao diện ẩn, driver từ chối.

Số phiên bản và giấy phép tra ngày 25/12/2026. Điều gì ghi "chưa kiểm" thì phase tương ứng phải kiểm trên server thật trước khi bật tính năng.

## Phạm vi và thứ tự

Đợt 1, dùng lại driver đang có: MariaDB, CockroachDB, TiDB. Đợt 2, mỗi engine một driver mới: ClickHouse, DuckDB, SQL Server.

DuckDB đứng trước SQL Server: DuckDB có rollback và chỉ đọc do engine tự giữ. SQL Server không có chế độ chỉ đọc phía server và không bắt buộc dấu `;` giữa các câu lệnh, nên rủi ro cao nhất.

Đợt 1 không thêm server nào khác. Ngoài phạm vi: MongoDB, Redis, Oracle.

## 0. Lỗ hổng đang có với server tương thích

Người dùng đã nối được các server này qua lựa chọn MySQL hoặc PostgreSQL. Sửa trước mọi việc khác. Phase 0 đã chạy các điểm này trên server thật (MariaDB 11.8.10, CockroachDB 26.4.3, TiDB 8.5.8, MySQL 8.4) và đã sửa.

| Server | Chuyện gì | Vì sao |
|---|---|---|
| MariaDB | `SET STATEMENT max_statement_time=1 FOR DELETE ...` được coi là câu đọc, chạy thẳng trên Prod, không qua Safe run | `risk.rs` nhánh `SET` chỉ xét `GLOBAL`, `PERSIST`, `PASSWORD`, `READ WRITE` |
| CockroachDB | `SET CLUSTER SETTING ...` được coi là câu đọc | cùng nhánh `SET` |
| TiDB | `SET CONFIG ...` (đổi cấu hình cluster) được coi là câu đọc | cùng nhánh `SET` |
| CockroachDB | DDL trong transaction tự commit các câu ghi trước đó | `autocommit_before_ddl` mặc định `on`, Raica cho DDL vào Safe run của PostgreSQL |
| CockroachDB | `COMMIT` trả `40003` (không rõ kết quả) bị báo là thất bại | `lease.rs` chỉ báo không rõ khi mất kết nối |
| TiDB | Server bật `tidb_enable_noop_functions` nhận `READ ONLY` rồi bỏ qua | tài liệu TiDB ghi transaction vẫn ghi được; lớp kiểm câu lệnh của Raica vẫn còn |

Cả sáu điểm trong bảng đều có thật, riêng `SET CONFIG` chỉ kiểm được ở mức phân loại: TiDB chạy `unistore` chỉ trả cảnh báo. Chạy server thật còn ra thêm:

| Server | Chuyện gì |
|---|---|
| MySQL, MariaDB | `SET DEFAULT ROLE` vừa ghi vừa commit các câu đang chờ, kể cả trong Safe run, mà được coi là câu đọc |
| CockroachDB | `SELECT * FROM [DELETE ... RETURNING ...]` và `[UPDATE ...]` là câu ghi mà được coi là câu đọc |
| CockroachDB | `EXPLAIN ANALYZE` của `UPSERT`, `TRUNCATE`, `ALTER`, `SET CLUSTER SETTING` chạy thật; `RESET CLUSTER SETTING` được coi là câu đọc |
| CockroachDB | `now() <> statement_timestamp()` trả đúng cả khi không có transaction, nên mọi `SELECT` lỗi và sau một lỗi thì câu đã commit hiện là đang chờ |
| TiDB | `DESC ANALYZE <DML>` chạy thật; `SET BINDING` và `SET` thường của biến instance đổi server |
| MariaDB | khối `begin not atomic ... end` nằm trong `/*M! */` chạy thật mà được coi là câu đọc |

## 1. Chỗ hành vi khác nhau theo engine hôm nay

| Mối quan tâm | Nơi | Khác gì |
|---|---|---|
| Khai báo và form kết nối | `profile.rs`, `url.rs`, `import.rs`, `connections/{dialog,draft,identity,import}.rs` | tên, cổng, file hay server, user mặc định, ô "hiện mọi database" (PostgreSQL), scheme URL, driver DBeaver, câu hỏi Local ở xa |
| Đường truyền | `tunnel.rs`, `tls.rs`, `*/mod.rs` | thăm cổng tunnel (PostgreSQL gửi SSL request), ý nghĩa `SslMode` |
| Tách câu, tô màu, format, gợi ý | `sql/{lex,split,parameters,highlight,format}.rs`, `sql/assist.rs` | escape, comment, `/*!`, `/*M!`, dollar quote, `[..]`, thân trigger và procedure, dòng trống |
| Phân loại câu lệnh | `sql/{effect,risk,route,calls,assistant,hazard,kept,reversal}.rs` | commit ngầm, câu không rollback được, hàm ghi, hàm vượt khỏi transaction, comment thực thi, `INTO OUTFILE`, `PRAGMA` |
| Sinh SQL | `sql/{dialect,filter,template}.rs`, `export.rs`, `explain.rs` | quote tên, literal, `DEFAULT VALUES`, `INSERT OR ABORT`, ép kiểu, hoa thường, tiền tố và cách đọc plan |
| Transaction và Safe run | `session.rs`, `lease.rs`, `ledger.rs`, `safe_run.rs`, `link.rs`, `changes.rs`, `import.rs`, ba driver | đổi schema, commit ngầm, giới hạn thời gian, đếm dòng, bảng không transaction, phiên đang bị chặn, dòng bị bỏ qua |
| Undo | `undo.rs`, `*/undo.rs` | khoá dòng, so tên cột, `rowid`, trigger và cascade, kiểu ghi lại chính xác |
| Cây và điều hướng | `*/catalog.rs`, `navigator/{model,panel}.rs`, `workbench/{toolbar,status,pickers,work_tab}.rs`, `hub.rs`, `table/tab.rs`, `pro/view/side.rs` | database chứa schema, database là schema, file; phiên riêng mỗi database (PostgreSQL) |
| Phiên và khoá | `*/activity.rs`, `link.rs`, `i18n` | chỉ PostgreSQL và MySQL; câu gợi ý quyền |
| Pro | `pro/{slow,schema,data,text}` | nguồn thống kê, đọc schema, ép kiểu và collation khi so dữ liệu, script đồng bộ |
| Chỉ đọc và AI | `set_read_only`, `read_only_query`, `connect_to_look`, `mcp/tools.rs` | cách server hoặc file được mở chỉ đọc |
| Lưới | `grid/access.rs`, `sql/tab.rs` | `bit` của MySQL, tên cột trùng |

Hai điểm trong code cho phép engine mới lọt qua mà không ai quyết:

- `Link` có thân mặc định trả `Ok` cho các kiểm an toàn (`check_transaction`, `refuse_inexact_keys`, `non_transactional`, `unwritable_columns`, `refuse_other_charset`). `server_sessions` mặc định báo lỗi ghi cứng SQLite.
- Nhiều chỗ viết `engine != Engine::Sqlite` hoặc `_ =>`, nên engine mới rơi vào nhánh của engine khác.

## 2. Hình dạng dữ liệu

`Engine` là thứ người dùng chọn. `Dialect` là luật đọc và viết SQL. Driver là giao thức. Khả năng là một bản ghi đầy đủ cho từng engine.

```rust
pub enum Engine { Postgres, Mysql, Sqlite }

pub enum Dialect { Postgres, Mysql, Sqlite }

pub enum Address { Server { port: u16, user: &'static str }, File }

pub enum Layout { DatabasesOfSchemas, Databases, Files }

pub enum ReadOnly { ByServer { ai_tools: bool } }

pub enum Rollback { AllButListed, RowWritesOnly }

pub struct Writes { pub rollback: Rollback, pub editing: bool, pub undo: bool, pub import: bool }

pub struct Capabilities {
    pub name: &'static str,
    pub dialect: Dialect,
    pub address: Address,
    pub layout: Layout,
    pub read_only: ReadOnly,
    pub writes: Option<Writes>,
    pub sessions: bool,
    pub explain: bool,
    pub schema_compare: bool,
    pub data_compare: bool,
    pub slow_queries: bool,
}

impl Engine {
    pub const fn capabilities(self) -> &'static Capabilities;
}
```

Luật:

- `capabilities` là một `match` không có `_`. Mỗi engine viết đủ mọi trường, không dùng `..`, không có `Default`. Thêm engine hay thêm trường thì compiler bắt quyết.
- `Engine::ALL` sinh cùng enum bằng một `macro_rules` nhỏ để không quên được.
- `Engine`, `Dialect` và `ReadOnly` chỉ có biến thể đang có engine dùng và có code giữ lời. Phase thêm engine thêm biến thể của nó (`Duckdb`, `Clickhouse`, `Tsql`, `ByTextCheck`) cùng lúc với phần thực thi, và compiler chỉ ra mọi chỗ phải quyết. Khai một biến thể chưa ai thực thi sẽ khiến người làm sau tưởng câu ghi đã bị chặn.
- Hàm trong `sql/` nhận `Dialect` thay cho `Engine`. Luật đọc SQL dạng có hoặc không (comment `/*!`, dollar quote, `[..]`, commit ngầm...) nằm trong một bảng `Rules` mà mỗi dialect điền đủ mọi trường; chỗ còn lại `match` hết các dialect, không so sánh `==`.
- Code ngoài driver đọc `capabilities()`. Test `only_profiles_and_drivers_name_an_engine` đọc mã nguồn và fail khi thấy tên một engine (`Engine::Postgres`...) ngoài `profile.rs`, `url.rs`, `import.rs` của domain và ba thư mục driver. Cấm cả việc nhắc tên chứ không riêng so sánh, vì đơn giản và không lách được bằng `matches!`.
- `writes: None` nghĩa là Raica từ chối mọi câu ghi: không Safe run, manual commit, sửa lưới, undo, import. Phiên mở ở chế độ chỉ đọc, cả ở ledger lẫn bằng `set_read_only(true)` trên server, và không tắt được. Engine mới lên bản đầu với `None` rồi mở dần.
- `ai_tools` nằm trong `ByServer`, nên không khai được AI tools cho engine mà server không chặn ghi.
- `ByTextCheck` (phase 5 thêm) chỉ nhận câu qua danh sách cho phép (một câu, mở đầu bằng từ đọc, không gọi hàm vượt ra ngoài). Form kết nối ghi: server không ép được chỉ đọc, hãy dùng tài khoản không có quyền ghi.
- `AllButListed` là cách hiện tại của PostgreSQL và SQLite. `RowWritesOnly` là cách của MySQL: chỉ `INSERT`, `UPDATE`, `DELETE`, `REPLACE` (CockroachDB thêm `UPSERT`) và câu đọc được vào Safe run. `safety_of` nhận `rollback`: với dialect PostgreSQL hoặc SQLite, `RowWritesOnly` đẩy mọi câu khác, kể cả `SELECT ... INTO` và khối `DO`, sang không rollback được; dialect MySQL vốn đã theo danh sách của nó. Engine mới luôn bắt đầu bằng `RowWritesOnly`.

Từ chối ở driver: `session.rs` kiểm khả năng ở đầu mỗi lối vào và trả `Refusal::Unsupported(engine, feature)`; `read_only_query` của mỗi driver kiểm `AiTools`. `Link` không còn thân mặc định, nên driver mới phải viết ra từng phương thức. Một trait `Link` là đủ. Không tách trait đọc và ghi vì chỗ kiểm chung đã chặn trước khi tới driver.

Dùng chung driver:

| Engine | Driver | Dialect |
|---|---|---|
| `postgres`, `cockroach` | postgres | `Postgres` |
| `mysql`, `mariadb`, `tidb` | mysql | `Mysql` |
| `sqlite` | sqlite | `Sqlite` |
| `duckdb` | duckdb | `Duckdb` |
| `clickhouse` | clickhouse | `Clickhouse` |
| `sqlserver` | sqlserver | `Tsql` |

`PostgresDriver` và `MysqlDriver` mang trường `engine` và được đăng ký nhiều lần. Bên trong, driver đổi `engine` thành enum riêng (`Postgres | Cockroach`, `Mysql | Mariadb | Tidb`) và `match` hết ở chỗ lập phiên, đếm dòng, đọc lỗi.

Luật phân loại riêng của một server áp cho cả dialect khi nó chỉ làm Raica chặt hơn (`SET STATEMENT`, `SET CONFIG`, `SET CLUSTER`, `BATCH`). Server khác không hiểu cú pháp đó.

Nhận diện server lúc nối, từ `version()`:

- Chọn PostgreSQL mà gặp CockroachDB, hoặc chọn MySQL mà gặp TiDB (và chiều ngược lại): từ chối nối, nói tên engine cần chọn.
- MySQL và MariaDB lẫn nhau: nối bình thường, thanh trạng thái ghi tên server thật. Hai bên chung dialect và khả năng, nên kết nối đã lưu không phải sửa.

Lưu trữ: giá trị mới là `cockroach`, `mariadb`, `tidb`, `duckdb`, `clickhouse`, `sqlserver`. Mỗi bản phát hành thêm engine tăng `CONNECTIONS_VERSION`, để bản cũ từ chối file thay vì đọc hỏng. URL và import DBeaver trỏ `mariadb` sang `Mariadb`; so kết nối trùng so theo dialect.

## 3. Từng engine

RAM container là ước lượng chưa đo, trừ SQL Server. Cỡ image là bản nén amd64. Chạy từng server một khi máy ít RAM; CI chạy đủ.

### MariaDB

- Driver: `mysql_async` 0.37.1, MIT OR Apache-2.0, không thêm build. Server GPL-2.0.
- Test: `mariadb:11.8`, 104 MB, RAM khoảng 300 MB.
- Bản đầu: bằng MySQL. Khác: icon, tên, scheme, test tự động.
- Chưa làm cho tới khi test đạt: `explain` (JSON của MariaDB khác MySQL), `slow_queries` (`performance_schema` mặc định tắt), danh sách ai đang chặn ai (MariaDB không có `performance_schema.data_lock_waits`, dùng `information_schema.INNODB_LOCK_WAITS`, chưa kiểm).
- Ghi sai dòng hoặc ghi khi chỉ đọc:
  - `SET STATEMENT ... FOR <câu ghi>`: phân loại theo câu bên trong.
  - `ANALYZE <DML>` chạy thật DML: cảnh báo phá huỷ theo câu bên trong.
  - `CREATE OR REPLACE TABLE` xoá bảng cũ: xếp vào phá huỷ.
  - `sql_mode=ORACLE` đổi cú pháp Raica đang đọc: gỡ lúc nối, như `NO_BACKSLASH_ESCAPES`.
  - Bảng system-versioned: từ chối undo.

### CockroachDB

- Driver: `tokio-postgres` 0.7.19, MIT OR Apache-2.0, không thêm build. Server theo CockroachDB Software License; một node cho phát triển và test không cần key.
- Test: `cockroachdb/cockroach:v26.4.3 start-single-node --insecure --cache=256MiB --max-sql-memory=256MiB`, 209 MB, RAM khoảng 1 GB.
- Bản đầu: duyệt, chạy, Safe run (`RowWritesOnly`), sửa lưới, import, huỷ câu, AI tools.
- Phase 0 thấy trên server thật, phải sửa trước khi bật lựa chọn này: `backend()` đọc `pg_backend_pid()` bằng `i32` trong khi CockroachDB trả `int8`, nên Safe run hỏng ngay (không ghi gì); `tables()` lỗi vì một cột `NULL`; `primary_key()` trả rỗng.
- Chưa làm: undo, sessions, explain, so schema, so dữ liệu, slow queries.
- Ghi sai dòng hoặc ghi khi chỉ đọc:
  - Lập phiên với `autocommit_before_ddl = off`; từ chối câu đổi lại biến này (đã làm ở phase 0).
  - `40003` là không rõ kết quả commit (đã làm ở phase 0). `40001` là đã rollback; Raica không tự chạy lại.
  - `pg_stat_xact_user_tables` có thể rỗng, khiến Safe run báo 0 dòng (chưa kiểm). Đếm theo số dòng từng câu trả về, liệt kê cascade và trigger là chưa đếm.
  - Bảng không khai khoá chính có `rowid` ẩn mà catalog có thể báo là khoá (chưa kiểm). Coi như không có khoá chính, không cho sửa lưới.
  - Lệnh ngoài `RowWritesOnly` (`BACKUP`, `RESTORE`, `IMPORT INTO`, `CANCEL`, DDL) phải xác nhận, không có nút Rollback.
  - Hàm `crdb_internal.*` bị AI tools và lớp chỉ đọc từ chối.
  - `probe` dùng `SHOW transaction_status` thay cho `now() <> statement_timestamp()` (đã làm ở phase 0).

### TiDB

- Driver: `mysql_async` 0.37.1. Server Apache-2.0.
- Test: `pingcap/tidb:v8.5.8`, 243 MB, RAM khoảng 1 GB. Chạy một mình với kho `unistore` trong bộ nhớ; hành vi khoá có thể khác TiKV (chưa kiểm).
- Bản đầu: duyệt, chạy, Safe run (`RowWritesOnly`), sửa lưới, import, huỷ câu. `ReadOnly::ByTextCheck`, nên không có AI tools.
- Chưa làm: undo, sessions, explain, so schema, so dữ liệu, slow queries.
- Ghi sai dòng hoặc ghi khi chỉ đọc:
  - Server không chặn ghi. Lập phiên với `tidb_enable_noop_functions = OFF` và không gửi `READ ONLY`, kể cả lúc chạy lại để xuất dữ liệu.
  - `BATCH ... ON ... DELETE/UPDATE/INSERT` chia thành nhiều transaction: không rollback được, là phá huỷ.
  - Chế độ optimistic đẩy xung đột xuống lúc commit, và tự chạy lại câu nếu server tắt `tidb_disable_txn_auto_retry`: đặt `tidb_txn_mode = 'pessimistic'`.
  - `KILL QUERY` với id kết nối 64 bit bị cắt còn 32 bit có thể trúng phiên khác. So `SELECT CONNECTION_ID()` với id lúc bắt tay; lệch thì huỷ bằng cách đóng kết nối (chưa kiểm).
  - Khoá ngoại có cascade: liệt kê là chưa đếm.

### ClickHouse

- Crate: `clickhouse` 0.15.3 của hãng, MIT OR Apache-2.0, MSRV 1.89, qua HTTP. Server Apache-2.0.
- Build: thuần Rust, thêm `hyper` và `hyper-rustls` (chưa đo). Feature `rustls-tls-ring`. Đưa HTTP client dựng từ `tls::client_config` vào để `verify-ca` và `verify-full` giữ nguyên nghĩa. Nhận kết quả bằng `TabSeparatedWithNamesAndTypes` để số không mất chữ số.
- Test: `clickhouse/clickhouse-server:26.8` (LTS), 281 MB, RAM khoảng 1,5 GB.
- `SslMode`: `disable`, `prefer` dùng HTTP cổng 8123; `require` trở lên dùng HTTPS cổng 8443. Thanh trạng thái báo đúng cái đã dùng.
- Bản đầu: `writes: None`, `ByServer { ai_tools: true }`. Duyệt, chạy câu đọc, phân trang, lọc, xuất, huỷ.
- Chưa làm: mọi câu ghi, sessions, explain, so schema, so dữ liệu, slow queries. Sửa lưới không bao giờ làm khi khoá chính không bảo đảm duy nhất. `INSERT` và mutation (bất đồng bộ, không rollback) là quyết định riêng sau này.
- Ghi khi chỉ đọc:
  - Gửi mọi câu của người dùng bằng `POST` kèm `readonly=1`. `readonly=2` (mức mặc định của `GET`) vẫn cho `RESTORE` ghi.
  - `readonly` không chặn `BACKUP` ở mức nào. Lớp kiểm câu lệnh phải từ chối `BACKUP`.
  - `url()`, `s3()`, `remote()` gọi ra ngoài trong một `SELECT`: thêm vào danh sách AI tools từ chối.
  - Huỷ bằng `KILL QUERY` cần request không có `readonly`: chỉ Raica tự viết câu đó, theo `query_id` của mình.
  - Lỗi có thể đến giữa luồng sau `200 OK`: phải nhận ra, không coi kết quả cụt là đủ.
  - Chưa kiểm: `readonly=1` có nhận kèm `max_execution_time` và `max_result_rows` trên URL không.

### DuckDB

- Crate: `duckdb` 1.20001.0 (DuckDB 2.0.1), MIT, MSRV 1.88. Ghim bằng `~1.20001.0`.
- Build: không dùng feature `bundled` (biên dịch cả mã C++, tốn nhiều RAM). Link thư viện dựng sẵn và đóng gói kèm; bản nén linux amd64 là 28 MB, macOS 41 MB. Chưa kiểm: tải tự động ở bản crate này, đối chiếu checksum, rpath trong `.deb`, ký gói macOS.
- Test: không cần container, file tạm như SQLite.
- Bản đầu (A): `writes: None`. Duyệt, chạy câu đọc, lọc, xuất, huỷ bằng interrupt, AI tools.
- Bản sau (B): Safe run (`RowWritesOnly`), manual commit, sửa lưới theo khoá chính, import.
- Chưa làm: undo, explain, so schema, so dữ liệu, extension, đọc CSV và Parquet bằng SQL, `ATTACH`, chế độ client và server, tạo file mới.
- Ghi sai dòng hoặc ghi khi chỉ đọc:
  - Mở chỉ đọc bằng `access_mode = READ_ONLY`; đổi chỉ đọc thì mở lại.
  - Luôn đặt `enable_external_access=false`, `autoinstall_known_extensions=false`, `autoload_known_extensions=false`, `allow_community_extensions=false`, cuối cùng `lock_configuration=true`. Không đặt thì `COPY TO` và `ATTACH` ghi ra file khác.
  - Một file một instance trong tiến trình, các tab dùng chung. Mở ghi giữ khoá file, `raica mcp` phải báo rõ.
  - Trigger (có từ 2.0): liệt kê là chưa đếm.
  - Không dùng `rowid` làm khoá. Tên cột không phân biệt hoa thường, kể cả khi quote.
  - `FROM t` là câu đọc; thêm vào danh sách từ đọc của dialect.
  - File do 2.0 tạo không mở được bằng bản cũ hơn, nên Raica không tạo file.

### SQL Server

- Crate: `tiberius` 0.13.0, MIT OR Apache-2.0, MSRV 1.88, TDS. Server độc quyền; image Developer chỉ cho ngoài production, cần `ACCEPT_EULA=Y`.
- Không chọn: `mssql-tds` 0.5.0 của Microsoft (MIT) vì kéo theo native-tls hoặc OpenSSL; `mssql-client` 0.20.2 vì ít người dùng; `odbc-api` vì người dùng phải tự cài driver ODBC.
- Build: `default-features = false`, feature `rustls`. Theo metadata, `tokio-rustls` đi kèm bật mặc định `aws-lc-rs`, thêm một phần C phải biên dịch và một crypto provider thứ hai cạnh `ring`. Phase đầu kiểm bằng `cargo tree -i aws-lc-sys` và một lần bắt tay TLS của cả bốn driver mạng.
- Test: `mcr.microsoft.com/mssql/server:2022-latest` với `MSSQL_MEMORY_LIMIT_MB=1536`, RAM tối thiểu 2 GB.
- TLS: `verify-full` dùng `trust_cert_ca` và `hostname_in_certificate` (cho tunnel). Từ chối `verify-ca` vì chưa có cách chỉ bỏ kiểm tên máy. Chưa kiểm: `trust_cert_ca` có loại chứng chỉ gốc của hệ thống hay không.
- Bản đầu (A): `writes: None`, `ByTextCheck`. Duyệt, chạy câu đọc, lọc, xuất, huỷ bằng `cancel_query` (cần `&mut` client nên phải bỏ luồng đang đọc trước, chưa kiểm). Phân trang cần `ORDER BY ... OFFSET ... FETCH`, tên quote bằng `[..]`.
- Bản sau (B): Safe run (`RowWritesOnly`), manual commit, sửa lưới.
- Chưa làm: undo, import, explain, sessions, so schema, so dữ liệu, slow queries, AI tools, đăng nhập Windows và Entra, named instance qua SQL Browser.
- Ghi sai dòng hoặc ghi khi chỉ đọc:
  - `SELECT 1 DELETE FROM t` là hai câu. Kiểm chỉ đọc không được dựa vào từ đầu: từ chối khi có từ ghi ở bất cứ đâu ngoài chuỗi, comment và `[..]` (`INSERT`, `UPDATE`, `DELETE`, `MERGE`, `INTO`, DDL, `EXEC`, `OPENQUERY`, `OPENROWSET`, `NEXT VALUE FOR`, `RECEIVE`, `COMMIT`, `ROLLBACK`, `KILL`, `DBCC`, `BACKUP`, `SET`, `USE`...).
  - Không tách câu theo `;` hay dòng trống. Đơn vị chạy là batch giữa các dòng `GO`.
  - `BEGIN ... END` là khối lệnh, không phải transaction. `Tsql` có bộ phân loại riêng.
  - Mọi batch đọc chạy trong `BEGIN TRAN` rồi `ROLLBACK`.
  - `EXEC` và procedure có thể tự `COMMIT`: không vào Safe run. Sau mỗi câu kiểm `@@TRANCOUNT = 1`.
  - Lập phiên `XACT_ABORT ON`, `IMPLICIT_TRANSACTIONS OFF`; đặt lại `ROWCOUNT 0` trước mỗi Safe run và lần lưu lưới.
  - Lưới dùng tham số ép đúng kiểu cột. Literal thiếu `N'...'` đổi ký tự ngoài code page thành `?` và có thể trúng dòng khác.
  - Đếm bằng `@@ROWCOUNT` ngay sau câu; số dòng của giao thức gộp cả trigger. Lưu lưới phải đúng 1 dòng.
  - Khoá kiểu `float`, `datetime`, `money`: từ chối sửa cho tới khi có test ghi lại chính xác.

## 4. Các phase

Mỗi phase phát hành được một mình, một người làm được. Phase nào đổi hành vi thì thêm dòng vào `safety.md` kèm tên test, thêm container vào `develop.md` và CI. Mọi phase đều phải qua `cargo test --workspace` và `cargo clippy --workspace --all-targets -- -D warnings`.

| # | Việc | Kiểm trên server thật |
|---|---|---|
| 0 | Sửa ba nhánh `SET` ở mục 0 và `ANALYZE <DML>` | MariaDB 11.8: `mariadb_set_statement_cannot_skip_a_safe_run`; CockroachDB: `cockroach_cluster_settings_cannot_skip_a_safe_run`; `SET CONFIG` kiểm ở domain |
| 1 | `Dialect`: hàm `sql/` và chỗ sinh SQL nhận `Dialect`. Không đổi hành vi | PostgreSQL, MySQL, SQLite: bộ test hiện có không sửa kỳ vọng |
| 2 | `Capabilities`, giao diện ẩn theo khả năng, driver từ chối, `Link` hết thân mặc định, test cấm so sánh `Engine` | PostgreSQL, MySQL, SQLite: bộ test hiện có; `an_engine_refuses_what_it_does_not_declare` |
| 3 | MariaDB thành lựa chọn riêng, nhận diện server | MariaDB: các test `mysql_*` chạy lại trên MariaDB; `mariadb_names_who_blocks_whom`; `a_mariadb_server_opens_under_a_mysql_connection` |
| 4 | CockroachDB | `cockroach_tries_writes_before_committing_them`, `cockroach_ddl_never_commits_pending_writes`, `cockroach_counts_the_rows_a_safe_run_changed`, `a_cockroach_hidden_rowid_is_not_editable`, `cockroach_answers_reads_and_refuses_every_write`, `a_postgres_connection_refuses_a_cockroach_server`; `40003` kiểm bằng lỗi giả |
| 5 | TiDB | `tidb_tries_writes_before_committing_them`, `tidb_read_only_refuses_every_write`, `tidb_batch_dml_needs_confirming`, `tidb_cancel_stops_only_its_own_statement`, `a_mysql_connection_refuses_a_tidb_server` |
| 6 | ClickHouse, chỉ đọc | `clickhouse_answers_reads_and_refuses_every_write`, `clickhouse_refuses_backup_and_restore`, `clickhouse_server_refuses_a_write_without_the_text_check`, `clickhouse_reports_an_error_that_arrives_after_rows`, TLS và tunnel |
| 7 | DuckDB A, chỉ đọc | file thật: `duckdb_answers_reads_and_refuses_every_write`, `duckdb_statements_cannot_reach_other_files`, `looking_at_a_duckdb_file_does_not_rewrite_it`; cài gói `.deb` và chạy |
| 8 | DuckDB B, ghi | `duckdb_tries_writes_before_committing_them`, `duckdb_a_grid_save_changes_the_shown_row_or_nothing`, `a_file_arrives_exactly_on_every_engine` |
| 9 | SQL Server A, chỉ đọc | `sqlserver_refuses_a_write_with_no_separator`, `sqlserver_answers_reads_and_refuses_every_write`, `sqlserver_reads_leave_no_transaction_behind`, TLS và tunnel |
| 10 | SQL Server B, ghi | `sqlserver_tries_writes_before_committing_them`, `sqlserver_a_procedure_cannot_commit_a_safe_run`, `sqlserver_a_grid_save_changes_the_shown_row_or_nothing`, `sqlserver_rowcount_setting_does_not_cut_a_save` |
