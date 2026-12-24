# Riêng tư và an toàn

## Kết nối mạng

Raica không gửi dữ liệu sử dụng, không gửi báo cáo lỗi và không tự kiểm tra bản mới. Bản beta này không có tài khoản và không kiểm bản quyền, kể cả với [tính năng Pro](pro.md). Nó chỉ kết nối tới các server database bạn cấu hình, và tới máy SSH của chúng qua lệnh `ssh` của bạn khi kết nối dùng tunnel. Trong Raica không có HTTP client.

Trong menu **Trợ giúp**, mục **Xem bản mới trên GitHub** mở một trang trên trình duyệt. Mục **Chép thông tin chẩn đoán** đưa phiên bản Raica, hệ điều hành, máy chủ hiển thị và card đồ hoạ vào clipboard. Trong đó không có host, user hay mật khẩu, và Raica không gửi đi đâu.

Bạn tự kiểm được việc kết nối mạng trên Linux:

```sh
strace -f -qq -e trace=connect -o raica.connect raica
grep AF_INET raica.connect
```

## Công cụ AI

Không có gì mở cho công cụ AI cho tới khi bạn bật trên một kết nối. Khi đã bật, những dòng công cụ đọc được sẽ rời khỏi máy bạn qua công cụ đó. Các câu lệnh nó gửi được lưu trong `history.jsonl`. Xem [Cho công cụ AI đọc database](ai-tools.md).

## File trên máy bạn

Raica lưu file trong `~/.config/raica`, cả trên Linux và macOS, và chỉ tài khoản của bạn đọc được.

| File | Chứa gì |
|---|---|
| `connections.json` | Host, port, user, database, máy SSH và đường dẫn file khoá của từng kết nối |
| `keyring.json` | Kết nối nào có mật khẩu nằm trong keyring |
| `secrets.json` | Mật khẩu, không mã hoá. Chỉ có trên máy không có keyring |
| `history.jsonl` | Các câu lệnh đã chạy, dạng chữ thường |
| `scripts/` | Script bạn đã lưu, dạng chữ thường |
| `workspace.json` | Tab đang mở, ngôn ngữ, giao diện và các thiết lập khác |
| `undo/` | Giá trị cũ của các dòng còn hoàn tác được, không mã hoá, giữ 7 ngày |

Mật khẩu bạn gõ trong câu lệnh, ví dụ `CREATE USER`, sẽ nằm lại trong lịch sử và trong script.

Keyring bảo vệ mật khẩu lúc lưu trữ. Khi keyring đang mở khoá, nó không chặn được chương trình khác chạy dưới tài khoản của bạn.

## Những gì Raica không chặn được

- Loại kết nối là do bạn chọn. Safe run chỉ chạy trên kết nối Production.
- Nếu bạn tự mở port forward, một server ở xa sẽ trông như máy của bạn.
- Câu `SELECT` gọi một hàm có ghi dữ liệu được tính là câu đọc và chạy ngay.
- Raica phân tích SQL dựa trên chữ, nó không phải bộ phân tích của server.

Trang [Những gì Raica cam kết](../../safety.md) (tiếng Anh) liệt kê từng cam kết kèm cách đã kiểm, và hướng dẫn tạo tài khoản database chỉ đọc.

## Báo lỗi bảo mật

Báo riêng qua [GitHub security advisories](https://github.com/vuongpa/raica/security/advisories/new). Đừng mở issue công khai.
