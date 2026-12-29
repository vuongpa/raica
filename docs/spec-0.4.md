# Raica 0.4: nhiều hơn cho bản miễn phí, ba tính năng Pro

Cập nhật 29/12/2026: bỏ gói Pro. Mọi tính năng miễn phí và toàn bộ mã theo Apache 2.0. Phần Free/Pro dưới đây chỉ còn là lịch sử.

Bổ sung cho `spec.md`, `spec-ui-0.2.md`, `spec-0.3.md`. Chỗ lệch nhau thì theo tài liệu này.

## Mục tiêu

Làm những việc hằng ngày còn thiếu, và chia rõ phần miễn phí với phần Pro trước khi có người dùng.

Thứ tự ưu tiên vẫn như 0.3: không mất hoặc sai dữ liệu, rồi vào được database của mình, rồi việc hằng ngày nhanh hơn, rồi mới đến tính năng mới.

## Miễn phí và Pro

| Miễn phí | Pro |
|---|---|
| Mọi thứ 0.3 đã có, và tám mục dưới đây | So sánh schema, so sánh dữ liệu, thống kê query chậm từ server |

- Safe run, undo, chỉ đọc và hỏi trước lệnh phá huỷ không bao giờ là Pro.
- Thứ đang miễn phí không chuyển sang Pro.
- Trong beta: không tài khoản, không thanh toán, không kiểm bản quyền, không gọi mạng. Pro dùng được đầy đủ.
- Tính năng Pro mang chữ `Pro` ở mục menu. Đầu màn Pro có một dòng luôn hiện, không phải popup: "Pro feature. Free during the beta. Later versions will need a paid account." / "Tính năng Pro. Miễn phí trong giai đoạn beta. Các bản sau sẽ cần tài khoản trả phí."
- Help có mục "Free and Pro" nói đủ: đang beta, mọi thứ miễn phí; ba tính năng nào sẽ cần tài khoản; phần còn lại vẫn miễn phí; giá và thời điểm chưa chốt, sẽ ghi trong ghi chú phát hành trước khi thay đổi.
- Không nhắc ở màn khởi động, hộp Safe run, thanh trạng thái, hộp kết nối.

## Giấy phép

- Toàn bộ code Pro (logic và giao diện) nằm trong `crates/raica-app/src/pro/`, có file `LICENSE` là Elastic License 2.0. Phần còn lại vẫn Apache 2.0.
- README, trang web, gói phát hành nói đúng: phần miễn phí là mã nguồn mở; phần Pro cho xem mã nguồn (source-available), không phải mã nguồn mở.

## Miễn phí

### F1. Hoàn tác cho sửa trên lưới

- Sau khi lưu lưới (UPDATE, DELETE, thêm dòng) trên kết nối Prod qua Safe run, History có nút Undo trong 7 ngày, như câu gõ tay.
- Undo UPDATE trả giá trị cũ, undo DELETE chèn lại dòng, undo thêm dòng thì xoá đúng dòng đã thêm (theo khoá chính server trả về).
- Giữ nguyên mọi điều kiện từ chối và quy tắc "chỉ ghi nếu dòng còn đúng như mình để lại" của undo hiện tại. Không làm được thì hộp Safe run nói lý do trước khi commit.
- Chấp nhận: test với PostgreSQL, MySQL, SQLite thật cho cả ba loại thay đổi và cho trường hợp người khác sửa xen vào.

### F2. Nhập CSV vào bảng

- Từ cây hoặc tab bảng: chọn file, dấu phân cách, có dòng tiêu đề, chuỗi nào là NULL; ghép cột (mặc định theo tên, có thể bỏ qua cột); xem trước 20 dòng và tên kết nối, bảng đích.
- Một transaction. Một dòng lỗi thì rollback hết và báo số dòng trong file cùng thông báo của server. Prod đi qua Safe run. Kết nối chỉ đọc thì không nhập được.
- Đọc file theo lô, có tiến độ, huỷ được. Không có tuỳ chọn truncate hay tạo lại bảng.

### F3. Thông báo từ server

- PostgreSQL `NOTICE`/`WARNING`, MySQL `SHOW WARNINGS` hiện cạnh kết quả, cả khi câu lỗi.
- Thông báo của câu nào đi với câu đó, không lẫn giữa các kết nối hay tab.

### F4. Tham số `:name`

- Chạy câu có `:name` thì hỏi giá trị: chữ, NULL, hoặc nguyên văn (raw). Nhớ giá trị lần trước trong phiên.
- Không nhận `:name` nằm trong chuỗi, comment (`--`, `/* */`, `#` của MySQL), tên trích dẫn, `$$`, `::cast`, `:=`, và lát mảng.
- Giá trị được đưa vào thành literal trích dẫn đúng theo từng engine. Câu cuối cùng được hiện trước khi chạy và là câu mà bộ phân loại rủi ro, Safe run và History nhìn thấy.
- Chấp nhận: giá trị chứa `'`, `\`, `$$`, ký tự NUL, emoji không thoát ra khỏi literal trên cả ba engine (test với server thật).

### F5. Định dạng SQL

- `Ctrl+Shift+F` (macOS `Cmd+Shift+F`) định dạng phần chọn, không chọn thì cả script.
- Chỉ đổi khoảng trắng, xuống dòng và hoa thường của từ khoá. Chuỗi token trước và sau (bỏ khoảng trắng) phải giống hệt, khác thì không áp. Một lần undo trả lại.

### F6. Phiên và khoá

- Tab cho PostgreSQL và MySQL: các phiên, người dùng, database, trạng thái, thời gian chạy, câu đang chạy, ai đang chặn ai. Nút làm mới, không tự làm mới.
- Huỷ câu và kết thúc phiên: hỏi trước, nêu phiên và kết nối; tắt ở kết nối chỉ đọc.

### F7. Xoá, truncate, đổi tên từ cây

- Menu bảng trong cây có Rename, Truncate, Drop. Chọn thì **mở câu lệnh trong SQL editor**, không chạy. Người dùng bấm chạy và đi qua lớp hỏi, Safe run như câu gõ tay.
- Không `CASCADE`. Không gán phím `Delete`. Ẩn ở kết nối chỉ đọc.

### F8. MCP server chỉ đọc

- `raica mcp` nói MCP qua stdio để Claude, Cursor hỏi database.
- Mỗi kết nối có ô "Cho công cụ AI đọc", mặc định tắt. Bật ở Prod thì hỏi thêm một lần, nói rõ dữ liệu truy vấn sẽ được gửi tới công cụ AI.
- Công cụ: liệt kê kết nối được phép, liệt kê bảng, mô tả bảng, chạy một câu đọc.
- Chốt chặn, mọi lớp đều phải có: đúng một câu; bộ phân loại của Raica nói là câu đọc; chạy trong transaction `READ ONLY` rồi rollback; kết nối riêng, không dùng chung với app; giới hạn số dòng, kích thước trả về và thời gian chạy; không bao giờ trả mật khẩu; kết nối cần hỏi mật khẩu mỗi lần thì từ chối.
- Mỗi câu AI chạy ghi vào History, đánh dấu là của AI.
- Tài liệu khuyên dùng tài khoản database chỉ có quyền đọc và không gọi tính năng này là "an toàn tuyệt đối".

### F9. Settings

- Mở bằng `Ctrl+,` (macOS `Cmd+,`) và nút bánh răng trên thanh tiêu đề. Một hộp có các mục bên trái, đổi là thấy ngay, có "Khôi phục mặc định" cho từng mục và cho tất cả. Lưu cùng workspace; file cũ không có mục này vẫn đọc được.

Cỡ chữ mặc định mới: chữ giao diện (menu, thanh công cụ, tab, cây, hộp thoại, nút) **13**; lưới dữ liệu và trình soạn SQL **12**, dòng sát như hiện nay. Chỉ chỗ nhiều dữ liệu mới dùng chữ nhỏ. Chiều cao dòng, nút, ô nhập và icon đi theo cỡ chữ của vùng đó.

- Giao diện: chủ đề (Theo hệ thống, Sáng, Tối), ngôn ngữ, màu nhấn (vài màu có sẵn), phông chữ, cỡ chữ (11 đến 18), mật độ (Gọn, Thoáng), bo góc (0, 2, 4).
- Cây đối tượng: cỡ chữ riêng (11 đến 18), bên trái hay bên phải, hiện số dòng ước lượng.
- Trình soạn SQL: phông chữ code, cỡ (10 đến 22), giãn dòng (Sát, Vừa, Thoáng), độ rộng tab, tự xuống dòng, hiện số dòng, gợi ý khi gõ, kiểu chữ từ khoá khi định dạng (HOA, thường, giữ nguyên).
- Lưới dữ liệu: phông chữ (giao diện hoặc code), cỡ (10 đến 18), mật độ dòng, kẻ sọc dòng, đường kẻ (cả hai, chỉ ngang, không), chữ hiện cho NULL, số dòng mỗi lần nạp (100, 200, 500, 1.000).
- Cửa sổ: hiện thanh trạng thái, mở lại tab lần trước.
- Không cho chỉnh: màu của Production, thời gian chờ của Safe run, việc hỏi trước lệnh phá huỷ. Đó là lời hứa an toàn, không phải sở thích.
- Miễn phí toàn bộ.
- Chấp nhận: ở cỡ chữ lớn nhất và mật độ Thoáng, không chữ nào bị cắt ở lưới, cây, tab, menu, hộp thoại, với cả tiếng Việt, ở cửa sổ 960x600. Mỗi thiết lập đổi đúng thứ nó nói và còn nguyên sau khi mở lại app.

## Pro

Cả ba chỉ đọc database. Không màn nào tự chạy câu thay đổi dữ liệu hay schema: chúng **mở script trong SQL editor** của kết nối đích để người dùng đọc và chạy.

### P1. So sánh schema

- Chọn nguồn và đích (kết nối, schema), cùng engine. PostgreSQL, MySQL/MariaDB, SQLite.
- Khác biệt về bảng, cột (kiểu, NULL, mặc định), khoá chính, index, khoá ngoại; view theo định nghĩa.
- Sinh script làm đích giống nguồn. Câu làm mất dữ liệu (drop bảng, drop cột, đổi kiểu) mặc định không tick, có đánh dấu. Chỗ Raica không sinh được câu đúng thì ghi ra là khác biệt kèm lý do, không đoán.
- Chấp nhận: với mỗi engine, chạy script (đã tick hết) lên đích rồi so lại thì không còn khác biệt trong phạm vi nói trên.

### P2. So sánh dữ liệu

- Chọn một bảng ở nguồn và đích, cùng khoá chính. Không có khoá chính thì từ chối.
- Đọc theo thứ tự khoá, không giữ cả bảng trong bộ nhớ, huỷ được. Hiện số dòng thiếu, thừa, khác; xem từng dòng.
- Sinh script INSERT/UPDATE/DELETE làm đích giống nguồn, literal trích dẫn đúng. DELETE mặc định không tick. Quá 10.000 thay đổi thì nói rõ và không sinh script.
- Kiểu không so hoặc không ghi lại chính xác được thì bỏ cột đó và nói ra.

### P3. Query chậm

- PostgreSQL đọc `pg_stat_statements`, MySQL đọc `performance_schema`. Hiện số lần gọi, tổng thời gian, trung bình, số dòng; sắp theo cột; bấm để mở câu trong editor.
- Chưa bật extension hoặc thiếu quyền thì nói chính xác thiếu gì và cách bật. Không tự bật. Không có nút reset thống kê.

## Ngoài phạm vi 0.4

Biểu đồ, sơ đồ ER, trình thiết kế bảng, thêm engine, chat AI trong app, tài khoản, thanh toán, đồng bộ cloud, telemetry, Windows.
