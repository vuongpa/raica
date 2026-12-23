# Raica 0.3: tin được, vào được, làm việc nhanh

Bổ sung cho `spec.md` và `spec-ui-0.2.md`. Chỗ lệch nhau thì theo tài liệu này.

## Mục tiêu

Raica là database client native, mã mở, cho PostgreSQL, MySQL/MariaDB và SQLite, chạy trên Linux và macOS. Lời hứa: **khó làm hỏng dữ liệu production**, và kiểm chứng được lời hứa đó.

Thứ tự ưu tiên khi phải chọn: không mất hoặc sai dữ liệu, rồi vào được database của mình trong vài phút, rồi việc hằng ngày nhanh hơn, rồi mới đến tính năng mới.

Ngoài phạm vi 0.3: sơ đồ ER, so sánh schema, quản lý user, NoSQL, thêm engine, chat AI, đồng bộ cloud, tài khoản, telemetry, trình thiết kế bảng.

## Đợt 1: tin được

### 1.1 Xác thực máy chủ (TLS)

- `SslMode` thêm `VerifyCa` và `VerifyFull`, trường mới `ssl_root_cert` (đường dẫn PEM).
- `VerifyCa` kiểm chuỗi chứng chỉ, không kiểm tên máy, và **bắt buộc** có `ssl_root_cert` (kho chứng chỉ hệ điều hành thì chứng chỉ công khai của tên miền nào cũng qua).
- `VerifyFull` kiểm cả chuỗi và tên máy; để trống `ssl_root_cert` thì dùng kho của hệ điều hành. Tên được kiểm là host người dùng nhập, kể cả khi đi qua SSH tunnel.
- Giao diện phân biệt ba trạng thái: không mã hoá, mã hoá nhưng chưa xác thực, đã xác thực. `Prefer` có thể rơi về không mã hoá, phải hiện đúng điều đã xảy ra.
- Kết nối mới tới máy không phải localhost mặc định `Require`.
- Mọi kết nối phụ (huỷ câu, nối lại) dùng cùng cấu hình TLS.
- Chấp nhận: test với PostgreSQL và MySQL bật TLS bằng CA tự tạo: đúng CA thì nối được; sai CA thì lỗi nói rõ lý do; `VerifyFull` với tên máy sai thì lỗi, `VerifyCa` thì được.

### 1.2 Mật khẩu vào keyring

- Mật khẩu lưu ở keyring hệ điều hành: Secret Service (chỉ collection bền, không dùng collection chỉ sống trong phiên) trên Linux, Keychain trên macOS.
- macOS: gom mọi mật khẩu vào một mục Keychain, vì bản chưa ký có thể bị hỏi lại sau mỗi lần cập nhật.
- Chuyển từ `secrets.json`: ghi vào keyring, đọc lại đúng, đổi file thành `secrets.json.bak` (0600). Chỉ xoá `.bak` khi một lần mở app sau đó đọc được từ keyring.
- Máy không có keyring: vẫn dùng file 0600 và hộp kết nối nói rõ.
- Keyring **tạm** không truy cập được (đang khoá, dịch vụ chưa chạy) khác với không có keyring: hỏi mật khẩu, không ghi ra file, không lưu giá trị rỗng đè lên.
- Thêm lựa chọn "Ask every time": không lưu, hỏi khi nối.
- Xoá kết nối thì xoá mật khẩu của nó.
- Hạ về 0.2 sẽ phải nhập lại mật khẩu; ghi trong release note.
- Chấp nhận: test chuyển đổi không mất mật khẩu khi keyring lỗi giữa chừng. Test không đụng keyring thật.

### 1.3 Chọn môi trường là bắt buộc

- Kết nối mới không có môi trường mặc định; nút Finish tắt cho đến khi chọn.
- Host không phải localhost, 127.0.0.0/8, ::1, socket hoặc file SQLite mà chọn Local thì hỏi lại. Kết nối đi qua SSH tunnel không bao giờ tính là local.
- Lần mở 0.3 đầu tiên, nếu có kết nối cũ tới máy xa đang đặt Local thì hiện danh sách để xem lại.

### 1.4 Chạy thử trước khi commit (Safe run)

Trên kết nối Prod, **mọi câu được phân loại là ghi** đi qua Safe run, và đây là chế độ mặc định của Prod. Chế độ manual commit vẫn còn cho ai chủ động chọn.

Luồng: Raica mở transaction, đặt giới hạn phía server, chạy câu, hiện hộp gồm tên kết nối, câu SQL, số dòng bị đụng **theo từng bảng**, đồng hồ đếm, hai nút Rollback (focus mặc định) và Commit. Esc là Rollback. Sau 30 giây tự Rollback và báo. Huỷ được ngay từ lúc câu đang chạy. Script nhiều câu ghi chạy trong một transaction.

Số dòng theo bảng:

- PostgreSQL: đọc `pg_stat_xact_user_tables` trong transaction, nên gồm cả cascade và trigger.
- MySQL: số dòng của câu, kèm danh sách bảng con `ON DELETE/UPDATE CASCADE`, `SET NULL` và trigger, ghi rõ là không đếm được.
- SQLite: số thay đổi của kết nối (gồm trigger); có test xác nhận hành động khoá ngoại được tính hay không, không tính thì liệt kê như MySQL.

Giới hạn phía server, để máy ngủ hay mạng rớt không giữ khoá mãi:

- PostgreSQL: `SET LOCAL lock_timeout = '5s'`, `statement_timeout = '60s'`, `idle_in_transaction_session_timeout = '45s'`.
- MySQL: `innodb_lock_wait_timeout = 5`, `wait_timeout = 45` trong lúc hộp mở, trả lại sau đó.
- SQLite: `busy_timeout = 5000`.

**Ai đang chờ mình.** Khi hộp mở, hỏi bằng kết nối thứ hai (`pg_blocking_pids`, MySQL `performance_schema.data_lock_waits`) và hiện "N phiên đang chờ bạn" kèm câu đang bị chặn. Không đủ quyền thì ẩn dòng này.

Trường hợp không rollback được (DDL và `TRUNCATE` của MySQL, bảng không transaction như MyISAM): không hiện nút Rollback; hộp xác nhận trước khi chạy và nói rõ không hoàn tác được.

Mất kết nối đúng lúc Commit: báo "không biết đã commit hay chưa", không tự chạy lại.

Không chặn được: hàm có tác dụng phụ gọi trong `SELECT`, sequence, trigger gọi ra ngoài, `dblink`.

Với manual commit trên Prod: thanh trạng thái hiện số dòng đang chờ và thời gian đã giữ; sau 5 phút không thao tác thì tự Rollback, cảnh báo trước 1 phút.

Chấp nhận: test trên ba engine rằng Rollback và hết giờ không để lại thay đổi, Commit áp đúng, cascade được liệt kê.

### 1.5 Trang an toàn

`docs/safety.md`: từng cam kết an toàn kèm tên test chứng minh, và những gì Raica không chặn được (khuyên dùng role chỉ đọc ở server). `SECURITY.md`: không telemetry, không tự gọi mạng ngoài database của bạn, mật khẩu ở đâu, cách báo lỗ hổng.

### 1.6 File cấu hình có phiên bản

`connections.json` và `workspace.json` có số phiên bản; trước khi nâng cấu trúc thì sao lưu file cũ cạnh nó. Bản mới đọc được mọi file bản cũ. Bản cũ hơn gặp file phiên bản mới thì từ chối ghi, không coi là file rỗng.

## Đợt 2: vào được

### 2.1 SSH tunnel

- Trang "SSH" trong hộp kết nối: bật tunnel, SSH host, port, user, đường dẫn khoá (tuỳ chọn). Host/port ở trang Main là địa chỉ nhìn từ máy SSH.
- Raica chạy `ssh` của hệ thống (`-N -L`, `ExitOnForwardFailure=yes`, `BatchMode=yes`, `ControlMaster=no`, `ControlPath=none`, `ServerAliveInterval=15`), nên dùng được `~/.ssh/config`, agent, ProxyJump. Không tắt kiểm host key.
- Từ chối host hoặc user bắt đầu bằng `-`, đặt `--` trước host.
- Sau khi cổng cục bộ mở phải chắc `ssh` còn sống rồi mới gửi mật khẩu database.
- `ssh` tắt khi ngắt kết nối hoặc đóng app; lần mở sau dọn tunnel mồ côi do app bị kill. Máy ngủ dậy thì dựng lại tunnel.
- Lỗi hiện nguyên văn stderr kèm lệnh cần chạy một lần (nhận host key, `ssh-add`).
- Nút "Test tunnel".
- Chấp nhận: test với sshd trong container: nối PostgreSQL qua tunnel; host key lạ thì từ chối; ngắt kết nối thì không còn tiến trình `ssh`.

### 2.2 Dán connection URL

Ô "Paste URL" trong hộp kết nối (và tự nhận khi dán vào ô Host): `postgres://`, `postgresql://`, `mysql://`, `mariadb://`, `sqlite:` kèm `sslmode`. Không hạ mức TLS mà URL yêu cầu; gặp giá trị không hỗ trợ thì báo. Mật khẩu trong URL không hiện lại.

### 2.3 Nhập kết nối

- Từ DBeaver (`data-sources.json` trong workspace mặc định hoặc file chọn tay), gồm cả SSH, SSL, read-only; và từ `~/.pgpass`.
- Xem trước danh sách, tick chọn. "Production" thành Prod, "Test" thành Staging, "Development" trên localhost thành Dev; "Development" trên máy xa hoặc không suy ra được thì bắt chọn.
- File DBeaver thường không có user: có ô điền user cho nhiều kết nối một lúc.
- Không đọc mật khẩu đã mã hoá của DBeaver. Mật khẩu trong `.pgpass` chỉ nhập khi người dùng tick.
- Màn trống lần đầu mở app có ba nút: New connection, Paste URL, Import.

### 2.4 Nhân bản kết nối

Menu chuột phải trên kết nối: Duplicate, chép cả mật khẩu.

### 2.5 Hoàn tác sau khi đã commit

Áp cho `UPDATE` và `DELETE` đơn giản trên một bảng, khi: bảng có khoá chính, không đụng cột khoá chính, không có trigger hay cascade, tối đa 1.000 dòng.

- Trong transaction, Raica đọc dòng cũ (`SELECT ... FOR UPDATE` cùng điều kiện) trước khi chạy câu. Hộp Safe run hiện mẫu dòng trước và sau.
- Commit xong, dòng cũ lưu ở máy (0600, tự xoá sau 7 ngày) và History có nút Undo.
- Undo chỉ trả lại dòng vẫn còn đúng giá trị mà câu đó đã ghi; dòng đã bị người khác sửa thì liệt kê, không đè. Undo cũng đi qua Safe run.
- Không đủ điều kiện thì nói rõ vì sao không hoàn tác được. Không hứa nửa vời.
- Chấp nhận: test trên ba engine: undo trả đúng từng giá trị kể cả NULL, thập phân, ngày giờ, nhị phân; dòng đã đổi không bị đè.

## Đợt 3: việc hằng ngày

Theo thứ tự làm.

1. **Xuất toàn bộ kết quả.** Form export có "Fetched rows" và "All rows". All rows chạy lại câu đọc (nói rõ trước khi chạy, trên Prod thì hỏi), ghi dần ra file, huỷ được. Không bao giờ chạy lại câu không phải đọc.
2. **Sắp xếp và lọc theo giá trị trên lưới kết quả query** (bọc câu gốc thành subquery). Trùng tên cột thì tắt và nói lý do.
3. **Sắp xếp nhiều cột** (`Alt`+bấm tiêu đề, hiện số thứ tự).
4. **Editor:** `Ctrl+/` comment dòng, `Ctrl+Shift+/` comment khối, `Ctrl+F`/`Ctrl+H` tìm và thay.
5. **Vị trí lỗi:** PostgreSQL gạch đúng chỗ theo `position`; MySQL đúng dòng theo "at line N".
6. **Mở bảng từ SQL:** `Ctrl`+bấm hoặc `F4` trên tên bảng hay alias.
7. **Value panel:** Format JSON (chỉ xem, không tạo thay đổi, không mất độ chính xác số), Save to file.
8. **Tìm trong lưới** (`Ctrl+F`), ghi rõ "trong N dòng đã nạp".
9. **Gợi ý `JOIN ... ON`** từ khoá ngoại, và bung `*` thành danh sách cột.
10. **Script:** đổi tên, xoá (hỏi), mở và lưu file `.sql`.
11. **Theme theo hệ điều hành** (System, Light, Dark).

Làm tiếp nếu còn thời gian, theo thứ tự: tổng vùng chọn (count, sum, avg, min, max, cộng bằng kiểu thập phân); mở lại tab vừa đóng (`Ctrl+Shift+T`); Explain dạng cây (`Ctrl+Shift+E`, mặc định không `ANALYZE`); cây Functions, Sequences, Triggers, Types.

## Đợt 4: đưa được tới tay người dùng

- CI: build, clippy, test trên PostgreSQL và MySQL thật (Linux, bản Ubuntu cũ nhất còn được hỗ trợ để giữ glibc thấp); build trên macOS.
- Release khi đẩy tag: Linux `.tar.gz` và `.deb`, macOS `.dmg` (chưa ký, ghi rõ cách mở), kèm SHA256.
- Cài Linux một lệnh từ bản release.
- Không mở được cửa sổ (thiếu Vulkan, không có X11 hay Wayland) thì in lỗi đọc được kèm cách sửa.
- Nút "Check for update" chỉ gọi mạng khi người dùng bấm.
- Nút "Copy diagnostics" (phiên bản, hệ điều hành, GPU; không host, không mật khẩu) và mẫu issue.
- Mạng rớt hoặc máy ngủ: báo đúng và nối lại được. Đo cây schema và autocomplete với vài nghìn bảng.
- README: một câu định vị, ảnh sáng và tối, ảnh Safe run, lệnh cài, bảng tính năng, số đo thời gian mở và RAM kèm cách đo, giới hạn đã biết.

## Quy tắc khi làm

Mỗi tính năng một commit, có test cho phần logic, và được thử trên màn hình. Không hiện điều khiển chưa làm gì. Mọi thao tác ghi mới phải qua bước phân loại rủi ro hiện có.
