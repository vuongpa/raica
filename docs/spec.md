# Raica: spec bản 0.1

Raica là app desktop quản lý database viết bằng Rust và GPUI, thay DBeaver cho các việc làm hằng ngày của một lập trình viên: nối vào database, tìm bảng, xem và sửa dữ liệu, viết và chạy SQL, mang kết quả ra ngoài. Tiêu chí của bản 0.1 là làm trọn một ngày làm việc bình thường mà không phải mở DBeaver, mở lên gần như tức thì, và không để người dùng lỡ tay phá dữ liệu prod.

## 1. Người dùng và việc cần làm

Người dùng là dev làm sản phẩm sàn thương mại, hằng ngày đụng PostgreSQL (nhiều schema, nhiều môi trường), thỉnh thoảng MySQL và file SQLite. Các việc theo tần suất giảm dần: mở một bảng và lọc ra vài dòng; viết một câu SELECT có JOIN rồi đọc kết quả; chép giá trị hoặc xuất CSV gửi cho người khác; xem cột, khoá, index của một bảng; sửa tay vài ô dữ liệu test; chạy một script nhiều câu lệnh.

## 2. Phạm vi

Trong phạm vi: PostgreSQL, MySQL/MariaDB, SQLite; quản lý kết nối; cây schema; editor SQL nhiều tab có gợi ý; lưới kết quả; xem và sửa dữ liệu bảng; xem cấu trúc bảng; lịch sử câu lệnh; xuất CSV/JSON; lưu lại tab đang mở.

Ngoài phạm vi bản này: sơ đồ ER, import dữ liệu, quản lý user/quyền, SSH tunnel (dùng `ssh -L` hoặc port-forward bên ngoài), NoSQL, explain dạng hình, so sánh schema. Mật khẩu chưa vào keyring hệ điều hành.

## 3. Mô hình nghiệp vụ

Một **hồ sơ kết nối** gồm tên, loại engine, host, port, user, database (với SQLite là đường dẫn file), chế độ SSL, **môi trường** (local, dev, staging, prod) và cờ **chỉ đọc**. Một hồ sơ đang mở tạo ra một **phiên**. Phiên liệt kê được schema, bảng, view, cấu trúc bảng; chạy được câu lệnh; đọc dữ liệu bảng theo trang; áp một tập thay đổi dòng; huỷ câu đang chạy.

Mỗi **tab** thuộc về đúng một kết nối và là một trong hai loại: tab SQL (editor ở trên, kết quả ở dưới) hoặc tab bảng (Dữ liệu và Cấu trúc). **Thay đổi chờ lưu** (sửa ô, thêm dòng, xoá dòng) nằm ở tab bảng cho tới khi người dùng bấm Lưu hoặc Bỏ thay đổi. Đóng tab, đóng cửa sổ, nạp lại hay xoá kết nối khi còn thay đổi chờ đều phải hỏi trước và nói rõ sẽ mất gì (số dòng chờ lưu, số tab SQL mất nội dung).

## 4. Kiến trúc

Workspace Cargo gồm bốn crate. Phụ thuộc chỉ đi vào trong, về `raica-domain`.

| Crate | Trách nhiệm | Phụ thuộc |
|---|---|---|
| `raica-domain` | Kiểu dữ liệu, trait `Driver`, `Session`, `ProfileStore`, `HistoryStore`, `WorkspaceStore`; logic thuần: tách câu lệnh, phân loại rủi ro, quote tên, dựng SQL trang và SQL thay đổi, xuất CSV/JSON | không có I/O |
| `raica-drivers` | Một `Driver` cho mỗi engine, chạy trên runtime tokio riêng | domain, tokio-postgres, mysql_async, rusqlite |
| `raica-store` | Lưu hồ sơ, mật khẩu (file quyền 0600), lịch sử, workspace dưới `~/.config/raica` | domain |
| `raica-app` | Giao diện GPUI; chỉ `main.rs` biết tới implementation cụ thể | domain, drivers, store, gpui-kit |

Thêm engine mới là thêm một `Driver` và một nhánh `Dialect`, không sửa giao diện.

Giá trị ô được đọc ở dạng chữ do chính server định dạng (simple query protocol của PostgreSQL, text protocol của MySQL), nên mọi kiểu, kể cả enum, mảng, numeric, jsonb, đều hiển thị đúng mà không cần bảng chuyển kiểu riêng. Ô là `Null`, `Text` hoặc `Binary` (chỉ giữ độ dài).

## 5. Màn hình

Một cửa sổ, bốn vùng.

```
┌──────────────────────────────────────────────────────────────────────┐
│ Thanh trên: Kết nối mới · Tab SQL mới · Lịch sử · ngôn ngữ · sáng/tối│
├───────────────┬──────────────────────────────────────────────────────┤
│ Lọc…          │ [SQL 1 · dev] [public.users · prod ●] [+]            │
│ ▾ shop dev   ├──────────────────────────────────────────────────────┤
│   ▾ public    │ editor SQL                                           │
│     ▸ users   │                                                      │
│     ▸ orders  ├──────────────────────────────────────────────────────┤
│ ▸ shop prod  │ lưới kết quả                                         │
│ ▸ local.db    │ 500 dòng · 42 ms · Tải thêm · Xuất CSV · Xuất JSON   │
├───────────────┴──────────────────────────────────────────────────────┤
│ Thanh trạng thái: kết nối · môi trường · chỉ đọc · thông báo         │
└──────────────────────────────────────────────────────────────────────┘
```

Cây bên trái kéo được độ rộng. Bấm đúp kết nối để nối, bấm đúp bảng để mở tab bảng. Tab bảng có ô `WHERE` và nút chuyển Dữ liệu/Cấu trúc. Bấm tiêu đề cột để sắp xếp phía server; mặc định sắp theo khoá chính và khoá chính luôn là khoá phụ, để dòng không nhảy chỗ sau khi lưu. Cửa sổ hẹp thì thanh công cụ của bảng xuống dòng.

Sửa ô ngắn ngay trên lưới, nội dung được chọn sẵn. Giá trị nhiều dòng, có tab hoặc dài quá 120 ký tự mở trong hộp **xem giá trị** (nhiều dòng, giữ nguyên mọi ký tự; `Shift+Enter` mở hộp này cho ô bất kỳ). Mở rồi đóng mà không sửa thì không tạo thay đổi.

Phím tắt theo DBeaver: `Ctrl+Enter` chạy câu tại con trỏ hoặc đoạn đang bôi đen, `Alt+X` chạy cả script, `Ctrl+T` tab SQL mới, `Ctrl+W` đóng tab, `Ctrl+S` lưu thay đổi dữ liệu, `Ctrl+C` chép ô, `F5` làm mới, `Esc` huỷ câu đang chạy hoặc đóng hộp thoại. Trên macOS `Ctrl` đổi thành `Cmd`.

## 6. Ngôn ngữ

Giao diện mặc định tiếng Anh, chọn được tiếng Việt ở thanh trên. Đổi ngôn ngữ có hiệu lực ngay, kể cả với tab đang mở, và được lưu trong workspace (file cũ không có trường này đọc là tiếng Anh). Mọi chuỗi người dùng thấy đi qua trait `Strings` trong `raica-app/src/i18n`, mỗi ngôn ngữ một file, nên thiếu chuỗi là lỗi biên dịch. Các crate dưới giao diện chỉ dùng tiếng Anh; giao diện dịch theo biến thể lỗi và lý do có kiểu. Thông báo của database server giữ nguyên văn.

## 7. Trạng thái phải xử lý

Chưa có kết nối nào thì hiện lời mời tạo kết nối. Đang nối và đang chạy có chỉ báo và nút Huỷ. Lỗi từ database hiện nguyên văn ở đúng vùng gây ra nó, không bật hộp thoại chặn. Lọc hoặc nạp bảng bị lỗi thì không giữ dòng cũ như thể còn đúng. Câu trả về 0 dòng vẫn hiện tiêu đề cột. Kết quả bị cắt ở giới hạn (mặc định 500) phải nói rõ và cho tải thêm. Ô `NULL` hiển thị khác chuỗi rỗng. Bảng không có khoá chính thì chỉ xem và thêm dòng, nêu lý do ở chỗ bấm sửa.

## 8. An toàn

Môi trường quyết định màu: local và dev trung tính, staging vàng, prod đỏ, màu này có mặt ở cây, tab và thanh trạng thái. Kết nối chỉ đọc được ép ở mức phiên (`default_transaction_read_only`, `SET SESSION TRANSACTION READ ONLY`, mở SQLite chế độ đọc), không chỉ ẩn nút. Câu lệnh phá huỷ (`DROP`, `TRUNCATE`, `UPDATE`/`DELETE` không có `WHERE`) luôn hỏi lại; trên prod mọi câu ghi đều hỏi lại. Lưu thay đổi dữ liệu chạy trong một transaction, xem trước được SQL, và mỗi câu sửa hoặc xoá phải đụng đúng một dòng, nếu không thì rollback toàn bộ.

## 9. Diện mạo

Theme riêng ở `crates/raica-app/themes/raica.json`, mặc định tối, chuyển sáng được; một màu nhấn xanh mòng két dùng tiết chế, chữ đạt tương phản tối thiểu 4.5:1 ở cả hai nền (có test). Mật độ cao kiểu công cụ: hàng lưới thấp, chữ dữ liệu dùng font mono, số canh phải. Màu chỉ mang nghĩa: môi trường, lỗi, thay đổi chờ lưu (ô sửa vàng, dòng thêm xanh, dòng xoá đỏ).

## 10. Tiêu chí xong

1. `cargo build --release`, `cargo clippy -D warnings` và `cargo test` sạch.
2. Test tích hợp chạy thật trên PostgreSQL, MySQL và SQLite cho: liệt kê schema, cấu trúc bảng, chạy câu lệnh, phân trang, áp thay đổi, rollback, chỉ đọc, huỷ.
3. Trên màn hình ảo, đi hết luồng tạo kết nối → mở cây → mở bảng → lọc → sửa ô → lưu → viết SQL → chạy → xuất CSV, có ảnh chụp từng bước.
4. Một reviewer độc lập chấm ảnh chụp theo rubric thiết kế, không còn lỗi chặn việc.
