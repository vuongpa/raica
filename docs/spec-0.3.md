# Raica 0.3: tin được, vào được, làm việc nhanh

Bổ sung cho `spec.md` và `spec-ui-0.2.md`. Chỗ lệch nhau thì theo tài liệu này.

## Mục tiêu

Raica là database client native, mã mở, cho PostgreSQL, MySQL/MariaDB và SQLite, chạy trên Linux và macOS. Lời hứa: **khó làm hỏng dữ liệu production**, và kiểm chứng được lời hứa đó.

Thứ tự ưu tiên khi phải chọn: không mất hoặc sai dữ liệu, rồi vào được database của mình trong vài phút, rồi việc hằng ngày nhanh hơn, rồi mới đến tính năng mới.

Ngoài phạm vi 0.3: sơ đồ ER, so sánh schema, quản lý user, NoSQL, thêm engine, chat AI, đồng bộ cloud, tài khoản, telemetry, trình thiết kế bảng.

## Đợt 1: tin được

### 1.1 Xác thực máy chủ (TLS)

- `SslMode` thêm `VerifyCa` và `VerifyFull`. Trường mới `ssl_root_cert` (đường dẫn PEM, để trống thì dùng kho chứng chỉ của hệ điều hành). Trường `ssl_client_cert`, `ssl_client_key` cho xác thực hai chiều.
- `VerifyCa` kiểm chuỗi chứng chỉ, không kiểm tên máy. `VerifyFull` kiểm cả hai.
- `Require` và `Prefer` giữ hành vi cũ (mã hoá, không xác thực). Với kết nối Staging/Prod dùng hai chế độ này, hộp kết nối và thanh trạng thái ghi rõ "Server identity not verified".
- Chấp nhận: test với PostgreSQL và MySQL bật TLS bằng CA tự tạo: đúng CA thì nối được; sai CA thì lỗi nói rõ lý do; `VerifyFull` với tên máy sai thì lỗi, `VerifyCa` thì được.

### 1.2 Mật khẩu vào keyring

- Mật khẩu lưu ở keyring hệ điều hành (Secret Service trên Linux, Keychain trên macOS).
- Chuyển mật khẩu cũ từ `secrets.json`: ghi vào keyring, đọc lại đúng, rồi mới xoá khỏi file. Lỗi ở bất kỳ bước nào thì giữ nguyên file.
- Không có keyring (máy không có Secret Service): vẫn dùng file 0600 và hộp kết nối nói rõ mật khẩu đang lưu ở file.
- Thêm lựa chọn "Ask every time": không lưu, hỏi khi nối.
- Chấp nhận: test chuyển đổi không mất mật khẩu khi keyring lỗi giữa chừng.

### 1.3 Chọn môi trường là bắt buộc

- Kết nối mới không có môi trường mặc định; nút Finish tắt cho đến khi chọn.
- Host không phải localhost, 127.0.0.0/8, ::1, socket hoặc file SQLite mà chọn Local thì hỏi lại.

### 1.4 Chạy thử trước khi commit (Safe run)

- Trên kết nối Prod (bật được cho Staging), chạy một câu `UPDATE`, `DELETE` hoặc `INSERT` ở chế độ auto-commit: Raica chạy trong transaction, hiện hộp "N rows affected" với câu SQL và tên kết nối, hai nút Commit và Rollback. Đóng hộp bằng Esc là Rollback.
- Ở chế độ manual commit giữ nguyên hành vi hiện tại, thanh trạng thái hiện số dòng đang chờ.
- Không áp dụng cho câu tự commit ngầm (DDL của MySQL): vẫn hỏi như cũ và nói rõ không rollback được.
- Trong lúc hộp đang mở transaction đang giữ khoá: hộp đếm thời gian đã giữ, sau 60 giây tự Rollback và báo.
- Chấp nhận: test trên ba engine rằng Rollback không để lại thay đổi nào, Commit áp đúng.

### 1.5 Trang an toàn

`docs/safety.md`: từng cam kết an toàn, kèm tên test chứng minh, và những gì Raica không chặn được (khuyên dùng role chỉ đọc ở server). `SECURITY.md`: không telemetry, không tự gọi mạng ngoài database của bạn, mật khẩu ở đâu, cách báo lỗ hổng.

### 1.6 File cấu hình có phiên bản

`connections.json` và `workspace.json` có số phiên bản; trước khi nâng cấu trúc thì sao lưu file cũ cạnh nó. Bản mới đọc được mọi file bản cũ.

## Đợt 2: vào được

### 2.1 SSH tunnel

- Trang "SSH" trong hộp kết nối: bật tunnel, SSH host, port, user, đường dẫn khoá (tuỳ chọn). Host/port ở trang Main là địa chỉ nhìn từ máy SSH.
- Raica chạy `ssh` của hệ thống (`-N -L`, `ExitOnForwardFailure=yes`, `BatchMode=yes`), nên dùng được `~/.ssh/config`, agent, ProxyJump. Không tắt kiểm host key.
- Tiến trình `ssh` tắt khi ngắt kết nối, đóng app, hoặc app bị kill.
- Lỗi hiện nguyên văn stderr của `ssh` kèm gợi ý.
- Chấp nhận: test với container sshd: nối PostgreSQL qua tunnel; host key lạ thì từ chối; ngắt kết nối thì không còn tiến trình `ssh`.

### 2.2 Dán connection URL

Ô "Paste URL" trong hộp kết nối (và tự nhận khi dán vào ô Host): `postgres://`, `postgresql://`, `mysql://`, `mariadb://`, `sqlite:` kèm `sslmode`. Mật khẩu trong URL không hiện lại.

### 2.3 Nhập kết nối

- Từ DBeaver (`data-sources.json` trong workspace mặc định hoặc file chọn tay), từ `~/.pgpass`, từ `~/.my.cnf`.
- Xem trước danh sách, tick chọn. Loại "Production" của DBeaver thành Prod, "Test" thành Staging, "Development" thành Dev; không suy ra được thì bắt người dùng chọn.
- Không đọc mật khẩu đã mã hoá của DBeaver. Mật khẩu trong `.pgpass`/`.my.cnf` chỉ nhập khi người dùng tick.
- Màn trống lần đầu mở app có ba nút: New connection, Paste URL, Import.

### 2.4 Nhân bản kết nối

Menu chuột phải trên kết nối: Duplicate.

## Đợt 3: việc hằng ngày

Theo thứ tự làm.

1. **Xuất toàn bộ kết quả.** Form export có "Fetched rows" và "All rows". All rows chạy lại câu đọc và ghi dần ra file, huỷ được, giữ lọc và sắp xếp. Không bao giờ chạy lại câu không phải đọc.
2. **Sắp xếp và lọc theo giá trị trên lưới kết quả query** (bọc câu gốc thành subquery, như ô WHERE).
3. **Sắp xếp nhiều cột** (`Alt`+bấm tiêu đề, hiện số thứ tự).
4. **Editor:** `Ctrl+/` comment dòng, `Ctrl+Shift+/` comment khối, `Ctrl+F`/`Ctrl+H` tìm và thay.
5. **Vị trí lỗi:** PostgreSQL gạch đúng chỗ theo `position`; MySQL đúng dòng theo "at line N".
6. **Mở bảng từ SQL:** `Ctrl`+bấm hoặc `F4` trên tên bảng hay alias.
7. **Value panel:** Format JSON (chỉ xem, không tạo thay đổi, không mất độ chính xác số), Save to file.
8. **Tìm trong lưới** (`Ctrl+F`), ghi rõ "trong N dòng đã nạp".
9. **Tổng vùng chọn:** count, sum, avg, min, max ở thanh trạng thái, cộng số bằng kiểu thập phân.
10. **Gợi ý `JOIN ... ON`** từ khoá ngoại, và bung `*` thành danh sách cột.
11. **Tham số `:name`:** chạy câu có tham số thì hỏi giá trị (Text, Number, NULL, Raw), hiện câu cuối trước khi qua bước phân loại rủi ro. Bỏ qua chuỗi, comment, `::cast`, thân `$$`.
12. **Script:** đổi tên, xoá (hỏi), mở và lưu file `.sql`.
13. **Explain** (`Ctrl+Shift+E`): cây kế hoạch với cost và rows. Mặc định không `ANALYZE`.
14. **Cây:** Functions, Sequences, Triggers, Types (chỉ xem định nghĩa).
15. **Theme theo hệ điều hành** (System, Light, Dark).
16. **Mở lại tab vừa đóng** (`Ctrl+Shift+T`).

## Đợt 4: đưa được tới tay người dùng

- CI: build, clippy, test trên PostgreSQL và MySQL thật (Linux); build trên macOS.
- Release khi đẩy tag: Linux `.tar.gz` và `.deb`, macOS `.dmg` (chưa ký, ghi rõ cách mở), kèm SHA256.
- Cài Linux một lệnh từ bản release.
- README: một câu định vị, ảnh sáng và tối, ảnh Safe run, lệnh cài, bảng tính năng, số đo thời gian mở và RAM kèm cách đo, giới hạn đã biết.

## Quy tắc khi làm

Mỗi tính năng một commit, có test cho phần logic, và được thử trên màn hình. Không hiện điều khiển chưa làm gì. Mọi thao tác ghi mới phải qua bước phân loại rủi ro hiện có.
