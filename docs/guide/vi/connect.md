# Kết nối database

Lần mở đầu tiên, cửa sổ có ba nút: **Kết nối mới**, **Dán URL** và **Nhập kết nối**. Về sau dùng nút tạo kết nối và nút nhập ở đầu thanh công cụ, hoặc bấm `Ctrl+Shift+N`. Hộp thoại kết nối mới có sẵn ô **Dán URL**.

## Dán URL kết nối

Chọn **Dán URL** rồi dán vào, Raica tự điền biểu mẫu. Bạn cũng có thể dán thẳng URL vào ô **Host**.

| Đầu URL | Database |
|---|---|
| `postgres://`, `postgresql://` | PostgreSQL |
| `mysql://` | MySQL |
| `mariadb://` | MariaDB |
| `cockroachdb://`, `cockroach://` | CockroachDB |
| `tidb://` | TiDB |
| `sqlite:` kèm đường dẫn file | SQLite |
| `mongodb://` | MongoDB, từ bản kế tiếp |
| `redis://`, `valkey://` | Redis, từ bản kế tiếp |
| `oracle://` | Oracle, từ bản kế tiếp |

Raica đọc user, mật khẩu, host, port, database và các tham số `sslmode`, `ssl`, `sslrootcert`, `ssl-ca`. Tham số nào không dùng tới thì nó liệt kê ra. Raica không bao giờ hạ mức TLS mà URL yêu cầu, và từ chối giá trị nó không đáp ứng được, ví dụ `sslmode=allow`.

Mật khẩu có ký tự `#`, `?` hoặc `/` thì phải mã hoá kiểu percent, ví dụ `#` viết là `%23`. URL chứa nhiều host thì chưa hỗ trợ.

## Điền biểu mẫu

1. Chọn **Loại database**: PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB hoặc SQLite. Bản kế tiếp thêm MongoDB, Redis và Oracle.
2. Với database chạy trên server, điền **Host**, **Port**, **Database**, **Username** và mật khẩu. Để trống host nghĩa là `localhost`, để trống port nghĩa là port mặc định. Với SQLite, chọn **File database**.
3. Điền **Tên kết nối**, hoặc để trống để lấy host và tên database.
4. Chọn **Loại kết nối**. Chưa chọn thì không lưu được.
5. Bấm **Kiểm tra kết nối**, rồi **Hoàn tất**. Raica lưu và kết nối luôn.

## MariaDB khác gì

Chọn **MariaDB** thì xem cây, chạy câu lệnh, Safe run và hoàn tác, sửa dòng, nhập CSV, xem phiên, so sánh cấu trúc và dữ liệu, mở cho công cụ AI. Kế hoạch thực thi (explain) và query chậm có từ bản kế tiếp.

Kết nối đã lưu là **MySQL** mà trỏ vào server MariaDB vẫn chạy bình thường, thanh trạng thái ghi MariaDB.

- Khi còn thay đổi đang chờ, `BACKUP` và `EXECUTE` bị từ chối vì chúng có thể commit các thay đổi đó. `SET STATEMENT … FOR` và `ANALYZE` được xét theo câu lệnh mà chúng chạy.
- Raica luôn tắt `sql_mode=ORACLE` và từ chối câu `SET` bật nó lên, vì không đọc được câu lệnh viết theo chế độ đó.
- `CREATE OR REPLACE` bảng, database, schema hay sequence phải xác nhận, giống `DROP`.
- Sequence được liệt kê riêng, không lẫn với bảng.
- Bảng có system versioning thì không hoàn tác được.
- Bảng có cột `uuid` hoặc `inet6` thì không hoàn tác được. Cột `JSON` hiện như văn bản, đúng cách MariaDB lưu nó.
- **Phiên** cho biết ai đang chờ khoá dòng. Khi `performance_schema` tắt thì không biết ai đang chờ đổi cấu trúc bảng, và tab nói rõ điều đó.

## CockroachDB khác gì

Chọn **CockroachDB** thì xem cây, chạy câu lệnh, Safe run, sửa dòng, nhập CSV, dừng câu lệnh, mở cho công cụ AI. Port mặc định là 26257, user mặc định `root`, database mặc định `defaultdb`. Hoàn tác, xem phiên, kế hoạch thực thi (explain), so sánh cấu trúc và dữ liệu, query chậm chưa có cho CockroachDB.

Kết nối đã lưu là **PostgreSQL** mà trỏ vào CockroachDB nay bị từ chối. Sửa kết nối và chọn **CockroachDB**.

- Raica luôn tắt `autocommit_before_ddl` và `force_savepoint_restart`, nên đổi cấu trúc hay release savepoint không commit các thay đổi đang chờ. `SHOW COMMIT TIMESTAMP` và `RELEASE SAVEPOINT cockroach_restart` thì có commit, và khi đó Raica cho biết không còn gì để rollback.
- Safe run chỉ cho Rollback với `INSERT`, `UPSERT`, `UPDATE`, `DELETE` và câu đọc. Câu lệnh khác chỉ chạy sau khi bạn xác nhận.
- Số dòng lấy từ kết quả trả về của từng câu lệnh. Câu có `RETURNING` hoặc có câu ghi nằm trong truy vấn được ghi là không đếm được. Cascade và trigger được liệt kê chứ không đếm. Phần ghi do hàm bạn gọi thực hiện thì không hiện ra.
- Bảng không tự khai primary key chỉ có cột ẩn `rowid`, nên không sửa được dòng trên bảng. Bảng có primary key chứa cột `NOT VISIBLE` cũng vậy.
- Hàm `crdb_internal` được coi là câu ghi.
- **Dừng** ngắt được `SELECT` vì Raica đọc thẳng kết quả chứ không dùng cursor. Kết quả rất lớn thì phải chờ server gửi hết.

## TiDB khác gì

Chọn **TiDB** thì xem cây, chạy câu lệnh, Safe run, sửa dòng, nhập CSV, dừng câu lệnh. Port mặc định là 4000, user mặc định `root`. Hoàn tác, xem phiên, kế hoạch thực thi (explain), so sánh cấu trúc và dữ liệu, query chậm và công cụ AI chưa có cho TiDB.

Kết nối đã lưu là **MySQL** hoặc **MariaDB** mà trỏ vào TiDB nay bị từ chối. Sửa kết nối và chọn **TiDB**.

- **TiDB không tự chặn ghi được.** Trên kết nối chỉ đọc, Raica chỉ nhận từng câu một mà nó đọc ra là câu truy vấn thường, không khoá dòng, không gọi hàm tác động ra ngoài transaction. `USE` cũng được nhận. `SET`, kể cả đặt biến người dùng, bị từ chối. Khi không được phép ghi gì, hãy dùng tài khoản không có quyền ghi.
- Safe run cho Rollback với `INSERT`, `UPDATE`, `DELETE`, `REPLACE` và câu đọc. `BATCH … DELETE`, `UPDATE`, `INSERT` chạy thành nhiều transaction riêng, nên phải xác nhận và không rollback được.
- Raica dùng transaction bi quan (pessimistic).
- Cascade được liệt kê chứ không đếm.
- Khi còn thay đổi đang chờ, các câu như `FLASHBACK` và `EXECUTE` bị từ chối vì chúng có thể commit các thay đổi đó.
- Câu `SET` thường không đổi được thiết lập của cả server. SQL nằm trong `/*T! … */` vẫn được tính vì TiDB chạy nó.

## MongoDB, Redis và Oracle

Ba loại này mới có từ bản kế tiếp. Bản 0.5.0 chưa có.

Cả ba chỉ đọc: xem, chạy câu đọc và xuất file. Không sửa dữ liệu, không nhập file, không Safe run, không hoàn tác, không xem phiên, không explain, không so sánh, không query chậm và không có công cụ AI.

Raica không bắt được các server này từ chối lệnh ghi, nên nó kiểm từng câu dưới dạng chữ trước khi gửi. Hãy dùng tài khoản không có quyền ghi.

Ba loại này chưa hỗ trợ TLS, đường truyền không được mã hoá. Kết nối mới tới máy khác mặc định là `require`, mà chúng từ chối mức này. Ở trang **Thuộc tính driver**, đặt chế độ SSL thành `prefer` hoặc `disable`. Đi qua mạng không tin cậy thì dùng SSH tunnel.

### MongoDB

Port mặc định là 27017, database mặc định `admin`. **Auth source** và **Replica set** là hai ô không bắt buộc của kết nối. URL `mongodb+srv` và URL chứa nhiều host chưa hỗ trợ.

Một truy vấn là một đối tượng JSON. Lệnh find gồm `collection`, và tuỳ chọn `filter`, `projection`, `sort`, `limit`, `skip`, `maxTimeMS`:

```json
{"collection": "orders", "filter": {"status": "paid"}, "sort": {"total": -1}, "limit": 50}
```

Lệnh aggregate gồm `collection`, `pipeline`, và tuỳ chọn `maxTimeMS`:

```json
{"collection": "orders", "pipeline": [{"$match": {"status": "paid"}}, {"$group": {"_id": "$city", "orders": {"$sum": 1}}}]}
```

Raica từ chối stage có ghi như `$out` và `$merge`, stage nó không biết, và JavaScript chạy trên server như `$where` và `$function`.

### Redis

Port mặc định là 6379, user mặc định `default`. Ô **Database** là một số, để trống nghĩa là 0. Cây liệt kê các database có key, mỗi database tối đa 10.000 key.

Một truy vấn là một lệnh, ví dụ `HGETALL cart:42` hoặc `SCAN 0 MATCH user:*`. Raica chỉ gửi lệnh nằm trong danh sách lệnh đọc của nó mà server cũng đánh dấu là chỉ đọc. `SELECT` bị từ chối. Muốn dùng database khác thì chọn trên thanh công cụ. URL `rediss://` đòi TLS nên chưa kết nối được. Raica chưa được thử với Valkey.

### Oracle

Port mặc định là 1521, user mặc định `system`. Điền tên service, ví dụ `FREEPDB1`, vào ô **Database**.

Cài Oracle Instant Client trước, Raica không kèm theo. Hệ điều hành phải tìm thấy thư viện của nó, hoặc thư viện nằm trong `$ORACLE_HOME/lib`.

Một truy vấn là một câu `SELECT` hoặc `WITH`. PL/SQL, `FOR UPDATE`, database link và sequence bị từ chối.

Phần Oracle chưa được thử với server thật.

## Chọn loại kết nối

Loại kết nối quyết định Raica giữ tay bạn chặt tới đâu. Đây là câu trả lời của bạn, nên chọn đúng với dữ liệu thật.

| Loại | Khác nhau ở đâu |
|---|---|
| Máy cục bộ, Phát triển | Câu lệnh ghi chạy ngay. Câu lệnh phá huỷ dữ liệu thì hỏi trước |
| Staging | Hỏi thêm khi lưu dữ liệu sửa trực tiếp trên bảng |
| Production | Mọi câu lệnh ghi đi qua [Safe run](safe-run.md) |

Nếu bạn đánh dấu **Máy cục bộ** cho một server ở máy khác, hoặc đi qua SSH tunnel, Raica hỏi lại cho chắc.

Tích **Chỉ đọc** để chặn mọi câu lệnh ghi ở mức phiên, bất kể loại nào. TiDB là ngoại lệ, nói ở trên. MongoDB, Redis và Oracle luôn chỉ đọc, và thứ giữ điều đó là bước kiểm câu lệnh.

## Nhập từ DBeaver hoặc .pgpass

1. Bấm nút nhập trên thanh công cụ.
2. Chọn **DBeaver** hoặc **.pgpass**. Raica tìm ở các chỗ quen thuộc. **Chọn file…** để lấy file khác.
3. Tích các kết nối muốn lấy. Kết nối đã có sẵn thì không được tích.
4. Chọn loại cho từng kết nối đã tích.
5. Bấm **Nhập**.

Từ DBeaver, Raica đọc kết nối kèm SSH tunnel, SSL và chế độ chỉ đọc. Loại Production của DBeaver thành Production, Test thành Staging, Development trỏ vào chính máy này thành Phát triển. Các kết nối còn lại bạn tự chọn loại.

Với `.pgpass`, Raica đọc `~/.pgpass` hoặc file trong biến `PGPASSFILE`. Dòng nào cũng cần bạn chọn loại. Tích **Nhập cả mật khẩu** nếu muốn lưu luôn mật khẩu.

Raica không đọc mật khẩu lưu trong DBeaver, bạn điền lại sau khi nhập. Nó cũng không lấy chứng chỉ client, proxy, mật khẩu SSH và jump host, nhưng sẽ báo kết nối nào có những thứ đó.

## Đi qua SSH tunnel

1. Mở trang **SSH** của kết nối, tích **Kết nối qua SSH tunnel**.
2. Điền **SSH host**. Để trống port, user và file khoá thì lấy theo `~/.ssh/config`.
3. Ở trang **Chính**, điền host và port của database theo góc nhìn của máy SSH. Database nằm ngay trên máy SSH thì điền `localhost`.
4. Bấm **Thử tunnel**.

Raica chạy lệnh `ssh` của hệ thống, nên `~/.ssh/config`, ssh-agent và jump host hoạt động y như trong terminal. Nó không bao giờ hỏi mật khẩu hay passphrase SSH, và không tự chấp nhận host key lạ. Khi `ssh` từ chối, Raica hiện thông báo lỗi, kèm lệnh cần chạy một lần trong terminal nếu có.

## Mã hoá bằng TLS

Chọn chế độ SSL ở trang **Thuộc tính driver**.

| Chế độ | Mã hoá | Raica kiểm gì |
|---|---|---|
| `disable` | Không | Không kiểm |
| `prefer` | Nếu server hỗ trợ | Không kiểm |
| `require` | Luôn luôn | Không kiểm |
| `verify-ca` | Luôn luôn | Chứng chỉ theo file CA của bạn, không kiểm tên host |
| `verify-full` | Luôn luôn | Chứng chỉ và tên host bạn đã gõ |

Kết nối mới tới máy khác mặc định là `require`, tới máy đang dùng là `prefer`. Đi qua mạng không tin cậy thì dùng `verify-full`. Không chọn file CA thì `verify-full` dùng chứng chỉ của hệ thống. `verify-ca` bắt buộc có file CA định dạng PEM. Chứng chỉ client chưa được hỗ trợ.

Thanh trạng thái cho biết kết nối đang mở thực sự ra sao: **Không mã hoá**, **Mã hoá, chưa xác thực** hoặc **Đã xác thực**.

## Mật khẩu

Raica lưu mật khẩu vào keyring của hệ điều hành: Secret Service trên Linux, Keychain trên macOS. Tích **Hỏi mỗi lần nối** thì không lưu gì. Hộp thoại ghi rõ mật khẩu sẽ nằm ở đâu.

## Sửa hoặc xoá kết nối

Bấm chuột phải vào kết nối trong cây để sửa, nhân bản hoặc xoá. Chọn kết nối rồi bấm `F4` cũng mở màn sửa.

Xoá một kết nối là xoá luôn mật khẩu đã lưu, các script của nó trong Raica và dữ liệu hoàn tác. File `.sql` bạn tự lưu ra đĩa vẫn còn.
