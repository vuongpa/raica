# Safe run và hoàn tác

Kết nối loại **Production** hiện chữ **Safe run** trên thanh công cụ. Mọi câu lệnh ghi, kể cả lưu dữ liệu sửa trên bảng, đều chạy trong một transaction trước. Chưa bấm **Commit** thì chưa có gì được ghi.

![Hộp thoại Safe run: số dòng bị xoá ở ba bảng, một phiên đang chờ, hai nút Commit và Rollback](../../images/safe-run-dialog.png)

## Đọc hộp thoại

- Đích: kết nối, user, host và database.
- Câu SQL vừa chạy.
- Số dòng thay đổi ở từng bảng, và phần nào không đếm được, ví dụ dòng do trigger ghi trên MySQL.
- Thay đổi này có hoàn tác được không, kèm tối đa ba dòng trước và sau.
- Các phiên đang chờ khoá của bạn, có trên PostgreSQL, MySQL và MariaDB. Trên CockroachDB và TiDB, hộp thoại báo là không liệt kê được.
- Thời gian còn lại. Sau 30 giây Raica tự rollback.

**Rollback** là mặc định. `Enter`, `Esc` và nút đóng đều là rollback, kể cả khi bạn đã dùng `Tab` sang **Commit**. Muốn commit bằng bàn phím thì sang **Commit** rồi bấm `Space`.

![Safe run của một câu UPDATE báo là hoàn tác được, kèm dòng trước và sau](../../images/undo-preview.png)

## Giới hạn để bảo vệ server

Nếu người khác đang giữ khoá mà câu lệnh cần, Safe run bỏ cuộc sau 5 giây. Trên PostgreSQL, câu lệnh chạy quá 60 giây bị dừng. Máy bạn ngủ hoặc mất mạng khi hộp thoại đang mở thì không có gì được commit, server tự rollback. Nếu mất kết nối đúng lúc đang commit, Raica báo là không biết kết quả và không tự chạy lại. Hãy kiểm dữ liệu trước khi thử lại.

## Câu lệnh không rollback được

Có những câu lệnh có hiệu lực ngay, ví dụ `TRUNCATE` hay đổi cấu trúc bảng trên MySQL, hoặc ghi vào bảng không hỗ trợ transaction. Raica hỏi trước và báo **Câu này không rollback được**. Trường hợp này không có xem trước và không hoàn tác được.

Trong Safe run, Raica từ chối `BEGIN`, `COMMIT`, `ROLLBACK` đi cùng câu ghi và các câu điều khiển transaction. Script trộn câu rollback được với câu không rollback được cũng bị từ chối.

## Câu lệnh phá huỷ dữ liệu

Ở mọi kết nối, Raica hỏi trước khi chạy `DROP`, `TRUNCATE`, và `DELETE` hoặc `UPDATE` không có `WHERE`, kèm tên bảng. Trên Production, sau đó câu lệnh vẫn đi qua Safe run nếu rollback được.

Một dòng trống kết thúc câu lệnh. Nếu dòng trống làm câu ghi bị cắt mất phần sau, chẳng hạn mất `WHERE`, Raica cảnh báo trước khi chạy.

## Tự commit bằng tay

Chọn **Commit thủ công** trên thanh công cụ để giữ một transaction qua nhiều câu lệnh. Trên Production, Raica hỏi trước mỗi câu ghi, thanh trạng thái hiện số dòng đang chờ và thời gian bạn đã giữ. Transaction để yên 5 phút sẽ bị rollback, có cảnh báo trước một phút.

Commit chỉ thành công khi server còn giữ nguyên cả transaction của bạn. Server có thể tự bỏ nó, ví dụ sau một câu lệnh lỗi trên PostgreSQL hoặc deadlock trên MySQL. Khi đó Raica báo rõ và không báo là đã lưu. Hãy kiểm tra dữ liệu, chọn **Rollback**, rồi chạy lại thay đổi của bạn.

## Hoàn tác thay đổi đã commit

Sau khi commit qua Safe run một `UPDATE` hoặc `DELETE` đơn giản, hoặc một lần lưu dữ liệu sửa trên bảng, bạn có 7 ngày để hoàn tác.

1. Bấm `Ctrl+H` khi con trỏ ở ngoài khung SQL, hoặc bấm nút đồng hồ.
2. Bấm **Hoàn tác** ở câu lệnh cần gỡ.
3. Kiểm lại các dòng sẽ được khôi phục rồi bấm **Commit**.

Một lần lưu trên bảng là một mục trong lịch sử, hoàn tác một lần là gỡ hết: dòng đã sửa lấy lại giá trị cũ, dòng đã xoá được thêm lại, dòng đã thêm bị xoá. Trong hộp thoại, dấu `+` là dòng sẽ được thêm, dấu `-` là dòng sẽ bị xoá.

![Lịch sử câu lệnh với nút hoàn tác](../../images/history-undo.png)

![Hoàn tác cũng chạy qua Safe run và liệt kê giá trị sẽ khôi phục](../../images/undo-dialog.png)

Raica chỉ ghi lại một dòng khi dòng đó vẫn đúng như câu lệnh của bạn để lại. Dòng nào sau đó bị người khác sửa, xoá hoặc tạo lại thì được liệt kê và giữ nguyên.

## Khi nào không hoàn tác được

Hộp thoại nói trước khi bạn commit, kèm lý do. Hoàn tác chỉ áp dụng cho một câu `UPDATE` hoặc `DELETE`, hoặc một lần lưu trên bảng, ở một bảng thường, chạy qua Safe run. Các trường hợp sau không có hoàn tác:

- Script, câu lệnh có subquery, join hoặc `LIMIT`.
- Trên MySQL, dòng mới mà server không cho biết khoá, ví dụ khoá mặc định là UUID.
- Hàm cho kết quả khác nhau giữa hai lần gọi.
- Bảng không có khoá chính, có trigger, có khoá ngoại cascade, bảng chia partition hoặc kế thừa, có cột generated hay identity.
- Câu lệnh đổi chính khoá chính.
- Kiểu cột có thể không ghi lại được y nguyên.
- Hơn 1.000 dòng hoặc hơn 8 MiB giá trị cũ.

Giá trị cũ được lưu không mã hoá trong `~/.config/raica/undo`, chỉ tài khoản của bạn đọc được.

## Safe run không làm được gì

Safe run không phải hệ thống phân quyền. Rollback không đặt lại sequence hay bộ đếm, cũng không kéo lại được thứ trigger hoặc hàm đã gửi ra ngoài database. Muốn xem production mà không có rủi ro thì dùng tài khoản database không có quyền ghi. Danh sách đầy đủ và cách kiểm từng cam kết ở trang [Những gì Raica cam kết](../../safety.md) (tiếng Anh).
