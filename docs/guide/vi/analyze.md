# So sánh và phân tích (Pro)

Ba tính năng là **Pro**: so sánh schema, so sánh dữ liệu và thống kê query chậm từ server. So sánh dùng được với PostgreSQL, MySQL, MariaDB và SQLite, còn query chậm với PostgreSQL và MySQL. Chúng miễn phí trong giai đoạn beta. Các bản sau sẽ cần tài khoản trả phí để dùng. Giá và thời điểm chưa chốt, và sẽ được ghi trong ghi chú phát hành trước khi có thay đổi. Phần còn lại vẫn miễn phí, gồm cả Safe run, hoàn tác, kết nối chỉ đọc và hộp xác nhận trước câu lệnh phá huỷ.

Mở chúng từ nút **Phân tích** trên thanh công cụ. Mỗi tính năng mở ở một tab riêng, dùng kết nối chỉ đọc riêng, nên kết nối không lưu mật khẩu sẽ hỏi lại. Các tab này không được mở lại sau khi khởi động lại.

Không tính năng nào tự thay đổi database. So sánh xong thì mở script trong SQL editor của kết nối đích. Bạn đọc rồi tự chạy. Trên kết nối Prod, script đi qua [Safe run](safe-run.md) như mọi script khác.

## So sánh schema

1. Chọn **Nguồn** và **Đích**: một kết nối và một schema. Hai bên phải cùng loại database.
2. Bấm **So sánh**. Danh sách cho thấy khác biệt ở bảng, cột, khoá chính, ràng buộc unique và check, index, khoá ngoại và view.
3. Chọn một dòng để xem hai bên và câu lệnh của nó.
4. Tích những gì bạn muốn rồi bấm **Mở script trong SQL editor**.

Script làm đích giống nguồn. Thay đổi làm mất dữ liệu, như xoá bảng, xoá cột hay đổi kiểu, được ghi **Mất dữ liệu** và không tích sẵn. Khác biệt mà Raica không viết được cho đúng thì không có ô tích và ghi rõ lý do.

- Nếu một câu lệnh phụ thuộc vào thay đổi bạn không tích, server sẽ từ chối. Hãy tích cả thay đổi đó.
- View đang đọc một cột bị đổi kiểu sẽ bị xoá rồi tạo lại. Quyền đã cấp trên view đó bị mất.
- Không so sánh hàm, trigger, sequence đứng riêng, quyền, chủ sở hữu và comment. Cũng không so sánh tuỳ chọn bảng của MySQL như engine hay bộ ký tự mặc định.
- Bảng phân vùng, kế thừa, foreign và virtual được liệt kê nhưng không sinh script.
- SQLite không đổi được phần lớn cấu trúc bảng nếu không dựng lại bảng. Những khác biệt đó được liệt kê mà không có câu lệnh.

## So sánh dữ liệu

1. Chọn một bảng ở mỗi bên. Hai bảng phải có cùng khoá chính.
2. Bấm **So sánh**. Raica đọc hai bảng theo thứ tự khoá, không giữ cả bảng trong bộ nhớ. Bấm **Dừng** thì ngừng và không hiện kết quả.
3. Chọn một dòng để xem hai bên.
4. Chọn **Insert**, **Update**, **Delete** rồi mở script. **Delete** không tích sẵn.

- Một cột bị bỏ ra, kèm lý do, khi một bên không có, khi kiểu khác nhau, khi là cột generated, hoặc khi không ghi lại chính xác được. Dòng do script insert không có các cột đó, nên server dùng giá trị mặc định hoặc từ chối dòng đó.
- Khi có hơn 10.000 khác biệt, Raica chỉ hiện số lượng và không sinh script.
- Script dựa trên dữ liệu lúc đọc. Nếu đích đổi trong lúc đó, hãy so sánh lại.
- Script dữ liệu có thể đặt múi giờ, `sql_mode` hoặc bộ mã của phiên trong lúc chạy, và trả lại ở cuối. Nếu chạy cả script mà nó dừng giữa chừng, Raica trả lại thay bạn. Nếu bạn chạy từng câu rồi dừng sớm, hãy tự chạy các dòng trả lại ở cuối.
- Với PostgreSQL, insert khoá có sẵn không làm sequence chạy tiếp.

## Query chậm

Chọn một kết nối. Danh sách cho thấy số lần gọi, tổng thời gian, thời gian trung bình và số dòng của từng câu lệnh mà server ghi nhận cho database đó, tối đa 200 câu. Bấm tiêu đề cột để sắp xếp. Bấm đúp vào một dòng để mở câu lệnh trong SQL editor. Server thay giá trị bằng ký hiệu giữ chỗ, nên có câu phải điền lại giá trị mới chạy được.

| Server | Lấy từ | Cần gì |
|---|---|---|
| PostgreSQL | `pg_stat_statements` | `shared_preload_libraries` và `CREATE EXTENSION` trong database. Muốn thấy câu lệnh của user khác thì cần `pg_read_all_stats`. |
| MySQL | `performance_schema` | `performance_schema = ON` và quyền `SELECT` trên `performance_schema`. |
| SQLite | không có | SQLite không lưu thống kê. |

Khi thiếu gì, tab nói rõ thiếu gì và hiện lệnh. Raica không tự chạy lệnh đó và không có nút xoá thống kê.

## Giấy phép

Mã nguồn của ba tính năng này nằm trong `crates/raica-app/src/pro`, theo [Elastic License 2.0](../../../crates/raica-app/src/pro/LICENSE). Bạn xem được mã nguồn, nhưng đây không phải giấy phép mã nguồn mở. Phần còn lại của Raica là mã nguồn mở theo [Apache 2.0](../../../LICENSE).
