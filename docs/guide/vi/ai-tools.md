# Cho công cụ AI đọc database

Công cụ AI như Claude hay Cursor có thể xem danh sách bảng và chạy câu đọc qua Raica. Công cụ tự khởi động `raica mcp`, chương trình này nói giao thức Model Context Protocol (MCP) qua standard input và output. Nó không mở cửa sổ và không mở cổng mạng nào. Công cụ AI dùng được với PostgreSQL, CockroachDB, MySQL, MariaDB và SQLite. Không dùng được với TiDB, MongoDB, Redis và Oracle.

**Những gì công cụ đọc được sẽ gửi tới dịch vụ AI phía sau nó.** Chỉ bật cho dữ liệu bạn được phép gửi tới đó.

## Bật cho một kết nối

1. Bấm chuột phải vào kết nối, chọn **Sửa kết nối**.
2. Tích **Cho công cụ AI đọc**. Mọi kết nối đều tắt sẵn cho tới khi bạn tích.
3. Bấm **Hoàn tất**. Với kết nối Production, Raica hỏi thêm một lần.

Raica tắt lại, hoặc hỏi lại, khi kết nối có thể không còn là thứ bạn đã đồng ý:

- Bản nhân đôi bắt đầu ở trạng thái tắt.
- Đánh dấu một kết nối là Production trong hộp rà soát kết nối Local thì mục này bị tắt.
- Đổi server của một kết nối Production thì Raica hỏi lại.

Kết nối bật **Hỏi mỗi lần nối** không dùng được, vì `raica mcp` không có cửa sổ để hỏi bạn.

## Thêm Raica vào công cụ

Claude Code:

```sh
claude mcp add raica -- raica mcp
```

Claude Desktop (`claude_desktop_config.json`) và Cursor (`~/.cursor/mcp.json`):

```json
{
  "mcpServers": {
    "raica": { "command": "raica", "args": ["mcp"] }
  }
}
```

Nếu công cụ không tìm thấy `raica`, hãy ghi đường dẫn đầy đủ. Trên Linux là kết quả của `command -v raica`. Trên macOS là `/Applications/Raica.app/Contents/MacOS/raica`.

### Nếu không đọc được mật khẩu

Một số công cụ khởi động server chỉ với một phần biến môi trường. Trên Linux, nếu câu truy vấn báo **The system keyring is not available**, hãy truyền địa chỉ session bus. `echo $DBUS_SESSION_BUS_ADDRESS` in ra giá trị của bạn.

```json
{
  "mcpServers": {
    "raica": {
      "command": "raica",
      "args": ["mcp"],
      "env": { "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus" }
    }
  }
}
```

Với SSH tunnel dùng SSH agent, truyền `SSH_AUTH_SOCK` theo cách tương tự.

## Công cụ làm được gì

| Công cụ | Trả về |
|---|---|
| `list_connections` | Các kết nối bạn đã mở: tên, id, loại database, loại kết nối và tên database. SQLite chỉ hiện tên file. Không có host, user hay mật khẩu |
| `list_tables` | Các schema của một kết nối, cùng bảng và view trong một schema |
| `describe_table` | Cột, khoá và index của một bảng hoặc view |
| `run_query` | Các dòng của một câu đọc |

Mỗi truy vấn trả 100 dòng, hoặc tối đa 1.000 khi công cụ yêu cầu. Một câu trả lời chứa tối đa 128 KiB, một giá trị tối đa 4 KiB. Câu lệnh chạy quá 15 giây thì bị dừng. Một câu SQLite được giữ tối đa 256 MiB bộ nhớ, một giá trị tối đa 16 MiB. Nếu câu lệnh không ngắt được, sau 45 giây `raica mcp` báo như vậy rồi thoát, công cụ phải khởi động lại nó.

## Raica giữ cho nó chỉ đọc bằng cách nào

Một câu lệnh phải qua được tất cả các lớp sau:

1. Phải là đúng một câu lệnh, bắt đầu bằng `SELECT`, `WITH`, `VALUES`, `TABLE`, `SHOW`, `EXPLAIN`, `DESCRIBE` hoặc `DESC`.
2. Raica phải phân loại nó là câu đọc. Khoá dòng như `FOR UPDATE` bị từ chối.
3. Hàm tác động ra ngoài transaction bị từ chối theo tên, ví dụ `pg_terminate_backend`, `dblink`, `nextval`, `load_file` và `get_lock`. Trên MySQL và MariaDB, câu nào chứa `/*!`, `/*M!`, `/*T!`, `outfile` hoặc `dumpfile` đều bị từ chối, kể cả khi nằm trong chuỗi.
4. Câu lệnh chạy trên một kết nối riêng, trong transaction chỉ đọc và luôn bị rollback. File SQLite được mở ở chế độ chỉ đọc.

Các lớp không che cùng một phạm vi. Trên MySQL và MariaDB, transaction chỉ đọc không chặn được procedure tự commit hay `INTO OUTFILE`. Chỉ ba lớp đầu chặn được hai thứ đó.

Mọi câu công cụ gửi qua `run_query` đều vào Lịch sử, ghi **AI chạy**, kể cả câu bị từ chối. Nếu không ghi được Lịch sử, công cụ không nhận được dòng nào.

## Dùng tài khoản chỉ đọc

Các lớp kiểm này không phải hệ thống phân quyền và không phải sự đảm bảo. Thứ bảo vệ được database là một tài khoản không có quyền ghi. [Tạo tài khoản chỉ đọc](../../safety.md#use-a-read-only-account) (tiếng Anh) và dùng nó cho các kết nối bạn mở cho công cụ AI.

Raica không chặn được những việc sau:

- Một function hoặc view trong database của bạn có thể tác động ra ngoài transaction dưới một cái tên Raica không biết.
- Công cụ đọc được mọi thứ tài khoản đọc được, kể cả bảng chứa mã băm mật khẩu hoặc token.
