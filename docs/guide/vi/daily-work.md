# Việc hằng ngày

## Tìm trong cây bên trái

Mở một kết nối để thấy database, schema, bảng, view, hàm, sequence, trigger và kiểu dữ liệu. Gõ vào ô **Lọc đối tượng** để thu gọn cây. Bấm `Ctrl+Shift+D` để tìm bảng hoặc view theo tên.

Bấm chuột phải vào bảng để mở dữ liệu, mở script, tạo sẵn câu `SELECT`, `INSERT`, `UPDATE`, `DELETE` hoặc DDL, xuất bảng, nhập file CSV vào bảng, hoặc chép tên.

## Đổi tên, xoá dòng hoặc xoá bảng

Bấm chuột phải vào một bảng rồi chọn **Đổi tên**, **Xoá hết dòng (truncate)** hoặc **Xoá bảng (drop)**. Raica viết câu lệnh vào một script mới và không chạy gì cả. Xem lại rồi bấm `Ctrl+Enter`. Câu này đi qua đúng bước xác nhận và Safe run như câu bạn tự gõ.

- **Đổi tên** điền sẵn tên hiện tại ở cả hai chỗ. Sửa chỗ thứ hai.
- Trên SQLite, **truncate** viết ra `DELETE FROM`.
- Raica không bao giờ thêm `CASCADE`. Nếu bảng khác phụ thuộc vào bảng này, bạn sẽ thấy máy chủ từ chối.

View và kết nối chỉ đọc không có các mục này.

## Phiên và khoá

Với PostgreSQL, MySQL và MariaDB, bấm chuột phải vào kết nối hoặc database rồi chọn **Phiên và khoá**. Tab liệt kê từng phiên kèm người dùng, database, máy gọi, trạng thái, thời gian và câu lệnh hiện tại. Cột **Bị chặn bởi** và **Đang chặn** cho biết ai đang chờ ai. Danh sách chỉ đổi khi bạn bấm **Làm mới** hoặc `F5`.

Chọn một phiên, rồi chọn **Dừng câu lệnh** để dừng câu đang chạy, hoặc **Kết thúc phiên** để ngắt kết nối và rollback transaction đang mở của nó. Raica hỏi trước và nêu rõ phiên nào, kết nối nào.

- Nếu phiên đã kết thúc hoặc đang chạy câu khác, Raica không làm gì và báo cho bạn. MySQL phân biệt hai lần chạy cùng một câu theo giây bắt đầu.
- Hai nút bị tắt trên kết nối chỉ đọc, và với chính phiên đang đọc danh sách.
- Muốn thấy câu lệnh của người khác, tài khoản PostgreSQL cần `pg_read_all_stats`, tài khoản MySQL cần `PROCESS`. Muốn dừng chúng thì cần `pg_signal_backend` hoặc `CONNECTION_ADMIN`.
- MySQL chỉ cho biết ai chặn ai khi `performance_schema` đang bật và tài khoản đọc được.

## Xem một bảng

Bấm đúp vào bảng để mở. Phần **Dữ liệu** hiện các dòng. Phần **Thuộc tính** hiện cột, khoá, khoá ngoại, bảng tham chiếu tới, index và DDL.

- Gõ điều kiện như `status = 'paid'` vào ô phía trên bảng rồi bấm `Enter` để lọc.
- Bấm tiêu đề cột để sắp xếp. `Alt`+bấm để thêm cột vào thứ tự sắp xếp.
- Bấm chuột phải vào ô, chọn **Lọc theo giá trị này**.
- Mỗi lần nạp 200 dòng. Cuộn xuống cuối, hoặc dùng các nút dưới bảng, để nạp thêm.
- Bấm `Tab` để chuyển giữa dạng bảng và dạng xem từng dòng.
- Bấm `F7` hoặc `Shift+Enter` để xem giá trị dài, định dạng JSON hoặc lưu ra file.

## Đi theo khoá ngoại

Bấm vào biểu tượng liên kết trong ô khoá ngoại, hoặc bấm `Alt+Space`, để mở dòng được tham chiếu. `Ctrl`+bấm để mở ở tab mới. Đi chiều ngược lại thì bấm chuột phải vào ô, chọn **Bảng tham chiếu tới**. `Alt+Left` và `Alt+Right` để lùi và tiến.

## Quay lại đúng chỗ cũ

`Alt+Left` quay lại bảng với đúng thứ tự sắp xếp, con trỏ và vị trí cuộn. Các tab bảng trùng tên được ghi thêm kết nối hoặc schema.

Trong khung SQL, phần soạn thảo chiếm hết chiều cao cho tới khi có kết quả. Kéo thanh chia một lần, Raica giữ chiều cao đó cho mọi script, kể cả sau khi mở lại.

Sau khi lưu trên lưới, thông báo và cảnh báo của máy chủ hiện dưới lưới, cả khi lưu bị lỗi.

## Sửa dữ liệu

1. Bấm đúp vào ô, hoặc bấm `Enter` hay `F2`, rồi gõ giá trị mới.
2. `Alt+Insert` thêm dòng, `Ctrl+Alt+Insert` nhân bản dòng, `Alt+Delete` xoá dòng.
3. Bấm **Lệnh SQL** để kiểm các câu lệnh sẽ chạy.
4. Bấm `Ctrl+S` để lưu, hoặc `Ctrl+R` để bỏ.

Lưu là ghi tất cả hoặc không ghi gì. View và kết quả truy vấn không sửa được. Bảng không có khoá chính chỉ thêm dòng được.

Raica cũng từ chối lưu khi giá trị khoá đang hiện không chỉ đúng được một dòng, ví dụ `TIMESTAMP` của MySQL trong giờ bị lặp lại khi đồng hồ lùi. Hãy sửa dòng đó bằng câu lệnh SQL. Nếu bạn đã đổi thiết lập phiên như múi giờ hay bộ ký tự sau khi tải bảng, hãy đặt lại rồi tải lại bảng.

## Nhập file CSV

1. Bấm chuột phải vào bảng, chọn **Nhập CSV**, hoặc bấm **Nhập** dưới lưới của bảng.
2. Chọn file, dấu phân cách, dòng đầu có phải tên cột không, và chuỗi nào nghĩa là `NULL`.
3. Ghép từng cột trong file với một cột của bảng, hoặc **Bỏ qua**. Mặc định ghép theo tên, file không có dòng tên thì ghép theo vị trí.
4. Xem 20 dòng đầu rồi bấm **Nhập**.

Trên kết nối Production, các dòng được chạy thử bằng Safe run trước, chỉ được ghi khi bạn bấm **Commit**. Dòng đã nhập không hoàn tác được từ Lịch sử.

- Mọi dòng nằm trong một transaction. Một dòng lỗi thì không dòng nào được giữ, Raica báo số dòng trong file và thông báo của server.
- Chỉ giá trị không nằm trong dấu nháy mới thành `NULL`, nên `""` vẫn là chuỗi rỗng. File do Raica xuất ra đọc lại đúng như vậy.
- File phải là UTF-8. Không có tuỳ chọn xoá sạch hay tạo lại bảng.
- Với MySQL, việc nhập chạy ở chế độ strict nên giá trị không vừa cột sẽ báo lỗi. SQLite chứa được chữ trong mọi cột, trừ bảng `STRICT`.
- Không nhập được vào cột nhị phân hay cột `BIT` của MySQL, vào view, hay qua kết nối chỉ đọc.
- **Dừng** kết thúc việc nhập và không giữ dòng nào của file. Ở chế độ commit tay, các sửa đổi đang chờ vẫn còn, và nút **Commit** bật lại khi nhập xong.

## Chép và đếm

Chọn nhiều ô bằng `Shift`+bấm hoặc `Shift`+phím mũi tên. Thanh trạng thái hiện số ô, tổng, trung bình, nhỏ nhất và lớn nhất. `Ctrl+C` chép ra, các cột cách nhau bằng tab. Menu chuột phải chép được dạng CSV, JSON, Markdown hoặc câu `INSERT`.

`Ctrl+V` dán nguyên nội dung clipboard vào từng ô đang chọn.

## Viết SQL

Bấm `Ctrl+]` để mở script mới. Raica tự lưu script trong lúc bạn gõ và mở lại các tab sau khi khởi động lại. `F3` liệt kê script của kết nối, `F2` đổi tên. `Ctrl+O` mở file `.sql`, `Ctrl+Shift+S` lưu script thành file.

Dấu chấm phẩy hoặc một dòng trống kết thúc câu lệnh.

| Để | Bấm |
|---|---|
| Chạy câu tại con trỏ hoặc phần đang bôi | `Ctrl+Enter` |
| Chạy ra tab kết quả mới | `Ctrl+\` |
| Chạy cả script | `Alt+X` |
| Xem kế hoạch dạng cây, không chạy câu lệnh | `Ctrl+Shift+E` |
| Huỷ câu đang chạy | `Esc` |

Gợi ý hiện khi bạn gõ, hoặc bấm `Ctrl+Space`. Sau `JOIN` hoặc `ON`, Raica gợi ý cách join theo khoá ngoại. Ngay sau dấu `*`, nó gợi ý danh sách cột. `Ctrl`+bấm vào tên bảng hay alias, hoặc đặt con trỏ rồi bấm `F4`, để mở bảng đó.

## Tham số

Viết `:ten` ở chỗ cần giá trị, ví dụ `select * from users where email = :email`. Khi chạy hoặc xem kế hoạch, Raica hỏi từng giá trị:

- **Chữ** thành một chuỗi có dấu nháy. Dấu nháy và dấu `\` bên trong không thể làm chuỗi kết thúc sớm.
- **NULL** ghi ra `NULL`.
- **Nguyên văn** đưa đúng những gì bạn gõ vào câu lệnh. Dùng cho số trong `LIMIT` của MySQL, một danh sách hay một biểu thức. Phần này là SQL, nên gõ cẩn thận như viết câu lệnh. Trên SQLite, cũng dùng nó khi so một số với một biểu thức như `sum(total)`, vì ở đó giá trị Chữ không bao giờ khớp với số.

Hộp thoại hiện câu lệnh sẽ chạy. Bước xác nhận trên Production, Safe run và Lịch sử đều thấy đúng câu đó. Raica nhớ giá trị theo kết nối cho tới khi bạn thoát.

Dấu hai chấm không được coi là tham số khi nằm trong chuỗi, comment, tên trong dấu nháy hay thân `$$`, cũng như trong `::`, `:=` hoặc lát cắt mảng. Trước dấu hai chấm cần có khoảng trắng, `(`, `,` hoặc một toán tử như `=`.

Kiểu text của PostgreSQL không chứa được ký tự NUL, nên Raica từ chối giá trị đó. Với MySQL, giá trị có `\` hoặc NUL được ghi dưới dạng thập lục phân. Nếu câu lệnh có tham số chứa một chuỗi đọc được theo hai cách, như `'it\'s'`, Raica không chạy. Hãy viết dấu nháy bên trong chuỗi là `''`.

## Định dạng SQL

Bấm `Ctrl+Shift+F` để định dạng phần đang bôi, hoặc cả script nếu không bôi gì. Việc định dạng chỉ đổi khoảng trắng, chỗ xuống dòng và chữ hoa thường của từ khoá. Raica so câu lệnh trước và sau, nếu còn chỗ nào khác đi thì giữ nguyên văn bản. `Ctrl+Z` hoàn tác trong một bước.

Thân của thủ tục, hàm và trigger kiểu `BEGIN ... END` được giữ nguyên cách trình bày.

## Thông báo của máy chủ

Notice và warning của PostgreSQL, warning của MySQL hiện bên dưới kết quả của đúng câu lệnh sinh ra chúng, kể cả khi câu lệnh lỗi. Safe run hiện chúng trước khi bạn chọn Commit. Raica giữ 200 thông báo đầu và đếm phần còn lại.

## Làm việc với kết quả

Mỗi lần chạy, kết quả hiện bên dưới khung SQL. Bấm `Ctrl+Shift+P` để ghim tab kết quả. Kết quả truy vấn cũng lọc và sắp xếp được.

Chọn **Xuất** dưới bảng kết quả để ghi ra CSV, JSON hoặc Markdown. Nếu mới nạp một phần, bạn có thể chọn **Tất cả dòng**. Khi đó Raica chạy lại truy vấn, trên Production thì hỏi trước. Kết quả truy vấn MongoDB và Redis chỉ xuất được các dòng đã nạp.

## Lịch sử

Bấm `Ctrl+H` khi con trỏ ở ngoài khung SQL, hoặc bấm nút đồng hồ. Lịch sử giữ 500 câu gần nhất kèm giờ chạy, kết nối và thời gian chạy, đánh dấu câu bị huỷ, bị rollback hoặc bị lỗi. Gõ để lọc. Bấm vào một câu để mở nó trong script mới.

## Ngôn ngữ và giao diện

Thanh công cụ cho đổi giữa tiếng Anh và tiếng Việt, giữa giao diện sáng, tối và theo hệ thống.

## Thiết lập

Bấm `Ctrl+,` hoặc nút bánh răng. Đổi là thấy ngay, và được lưu cùng các tab đang mở.

- **Giao diện**: chủ đề, ngôn ngữ, màu nhấn (mặc định đen trắng, hoặc teal, xanh lá, tím, xám than), phông chữ, cỡ chữ từ 11 đến 18 (mặc định 14), mật độ gọn hoặc thoáng, và độ bo góc.
- **Cây đối tượng**: cỡ chữ riêng, nằm bên trái hay bên phải, có hiện số dòng ước lượng không.
- **Trình soạn SQL**: phông chữ code, cỡ chữ từ 10 đến 22 (mặc định 12), giãn dòng, độ rộng tab, tự xuống dòng, số dòng, gợi ý khi gõ, và kiểu chữ của từ khoá khi định dạng SQL.
- **Lưới dữ liệu**: phông chữ giao diện hoặc code, cỡ chữ từ 10 đến 18 (mặc định 12), mật độ dòng, kẻ sọc, đường kẻ, chữ hiện cho NULL, và số dòng mỗi lần nạp. Chữ hiện cho NULL không được để trống.
- **Cửa sổ**: thanh trạng thái, và có mở lại tab lần trước không. Khi còn giao dịch đang mở hoặc đang kết nối thì thanh trạng thái vẫn hiện.

Khi cửa sổ hẹp, thanh công cụ bỏ hai nút ngôn ngữ và chủ đề. Cả hai có trong Thiết lập. Khi chữ lớn mà cửa sổ nhỏ, thanh công cụ bỏ thêm nút đồng hồ; bấm `Ctrl+H` ở ngoài ô soạn SQL để mở Lịch sử.

**Khôi phục mặc định** đặt lại mục đang xem, **Khôi phục tất cả** đặt lại mọi mục. Cả hai không đổi ngôn ngữ.

Màu của Production và Staging, thời gian chờ của Safe run, và việc hỏi trước lệnh phá huỷ không chỉnh được.
