# Tài liệu Raica

Raica là chương trình miễn phí, mã nguồn mở để làm việc với database PostgreSQL, CockroachDB, MySQL, MariaDB, TiDB và SQLite trên Linux và macOS. Bản phát hành kế tiếp thêm [MongoDB, Redis và Oracle ở chế độ chỉ đọc](connect.md#mongodb-redis-và-oracle). Với kết nối bạn đánh dấu là production, câu lệnh ghi chạy trong một transaction trước rồi chờ bạn quyết.

- [Cài đặt](install.md). Gói cho Linux và macOS, kiểm checksum, gỡ cài đặt.
- [Kết nối database](connect.md). Dán URL, nhập kết nối, SSH tunnel, TLS, mật khẩu.
- [Safe run và hoàn tác](safe-run.md). Chuyện gì xảy ra trước và sau khi bạn ghi vào production.
- [Việc hằng ngày](daily-work.md). Xem bảng, lọc, sửa dữ liệu, viết SQL, xuất file, lịch sử.
- [So sánh và phân tích](analyze.md). So sánh schema, so sánh dữ liệu, query chậm.
- [Công cụ AI](ai-tools.md). Cho Claude hoặc Cursor đọc database, và chỉ đọc.
- [Phím tắt](shortcuts.md).
- [Riêng tư và an toàn](privacy.md). Kết nối mạng, file trên máy bạn, giới hạn.
- [Gỡ lỗi và hỏi đáp](troubleshooting.md).

## Tôi muốn

| Việc | Xem ở đâu |
|---|---|
| Mở kết nối từ một URL | [Dán URL kết nối](connect.md#dán-url-kết-nối) |
| Mang kết nối từ DBeaver sang | [Nhập từ DBeaver hoặc .pgpass](connect.md#nhập-từ-dbeaver-hoặc-pgpass) |
| Vào database nằm sau máy bastion | [Đi qua SSH tunnel](connect.md#đi-qua-ssh-tunnel) |
| Kiểm chứng chỉ của server | [Mã hoá bằng TLS](connect.md#mã-hoá-bằng-tls) |
| Gỡ lại thay đổi đã commit | [Hoàn tác thay đổi đã commit](safe-run.md#hoàn-tác-thay-đổi-đã-commit) |
| Giữ transaction mở | [Tự commit bằng tay](safe-run.md#tự-commit-bằng-tay) |
| Lọc và sửa dòng | [Xem một bảng](daily-work.md#xem-một-bảng) và [Sửa dữ liệu](daily-work.md#sửa-dữ-liệu) |
| Xem kế hoạch truy vấn | [Viết SQL](daily-work.md#viết-sql) |
| Xuất ra CSV hoặc JSON | [Làm việc với kết quả](daily-work.md#làm-việc-với-kết-quả) |
| Chặn mọi câu lệnh ghi | [Chọn loại kết nối](connect.md#chọn-loại-kết-nối) |

[Những gì Raica cam kết](../../safety.md) (tiếng Anh) liệt kê từng cam kết an toàn, kèm bài test chứng minh hoặc ghi rõ là kiểm bằng tay.

![Một truy vấn và kết quả trên kết nối đánh dấu production](../../images/light.png)
