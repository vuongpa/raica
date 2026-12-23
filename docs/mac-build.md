# Build Raica trên macOS

Bản macOS chưa được kiểm trên máy thật, lỗi biên dịch hay giao diện đều nên được báo hoặc sửa.

## Yêu cầu

Xcode Command Line Tools (`xcode-select --install`) và rustup với Rust stable mới nhất (bản đã dùng là 1.100.1). Không cần Homebrew, không cần full Xcode.

## Build và cài

```bash
git clone https://github.com/vuongpa/raica.git
cd raica
./scripts/install.sh
open ~/Applications/Raica.app
```

Lần build đầu mất vài phút vì phải biên dịch GPUI. Nếu build đòi `metal` thì kiểm feature `runtime_shaders` trong `crates/raica-app/Cargo.toml` đã được bật (`cargo tree -e features -i gpui_platform`).

## Kiểm sau khi mở

1. Nút đỏ, vàng, xanh không đè lên nút đầu tiên của toolbar. Kéo toolbar thì cửa sổ đi theo.
2. Tạo một kết nối tới database local hoặc dev, mở cây, mở một bảng.
3. `Cmd+]` mở tab SQL, `Cmd+Enter` chạy câu tại con trỏ, `Cmd+C` chép ô.
4. Sửa một ô, chưa lưu, bấm `Cmd+Q`: phải hỏi lại trước khi thoát. Nút đỏ cũng vậy.
5. Gõ tiếng Việt vào ô dữ liệu và editor bằng bộ gõ của macOS.
6. Xuất CSV: hộp chọn file của macOS hiện ra và file được ghi.

Không nối vào database prod để thử. Muốn thử prod thì bật cờ "Read-only" khi tạo kết nối.

## Sửa lỗi và đưa về

Phần riêng cho macOS giữ sau `cfg(target_os = "macos")`, không làm đổi hành vi Linux. Quy ước mã: không comment, viết thẳng, không đặt tên `*Repository`; `cargo clippy --workspace --all-targets -- -D warnings` phải sạch. Test tích hợp của driver cần Docker (xem `README.md`), không bắt buộc để build.
