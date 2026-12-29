# Cài đặt Raica

## Linux

Bạn cần máy x86_64 có glibc 2.35 trở lên, tức là Ubuntu 22.04 hoặc bản phân phối cùng đời hay mới hơn.

### Cài bằng một lệnh

```sh
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | sh
```

Script tải bản phát hành mới nhất, kiểm mã SHA-256 rồi cài vào `~/.local`, không cần quyền root. Nó thêm Raica vào menu ứng dụng và liệt kê thư viện hệ thống còn thiếu nếu có.

Muốn cài một phiên bản cụ thể thì đặt `RAICA_VERSION`:

```sh
curl -fsSL https://raw.githubusercontent.com/vuongpa/raica/main/scripts/get.sh | RAICA_VERSION=0.5.0 sh
```

### Gói cho Debian và Ubuntu

Tải [raica-linux-x86_64.deb](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.deb), rồi cài từ thư mục chứa file:

```sh
sudo apt install ./raica-linux-x86_64.deb
```

### File nén

Tải [raica-linux-x86_64.tar.gz](https://github.com/vuongpa/raica/releases/latest/download/raica-linux-x86_64.tar.gz), giải nén và chạy:

```sh
tar -xzf raica-linux-x86_64.tar.gz
./raica-linux-x86_64/raica
```

### Linux cần thêm gì

- Một phiên đồ hoạ Wayland hoặc X11.
- Vulkan, hoặc OpenGL qua EGL.
- Keyring hỗ trợ Secret Service, ví dụ GNOME Keyring hoặc KWallet, để lưu mật khẩu. Máy không có keyring thì Raica lưu vào một file riêng và nói rõ cho bạn.
- Lệnh `ssh`, chỉ cần khi dùng SSH tunnel.

## macOS

Bạn cần máy Mac chip Apple Silicon. Raica đang được dùng trên macOS, nhưng test tự động chỉ chạy trên Linux, nên gặp lỗi thì báo lại giúp.

1. Tải [raica-macos-arm64.dmg](https://github.com/vuongpa/raica/releases/latest/download/raica-macos-arm64.dmg).
2. Mở file rồi kéo Raica vào **Applications**.
3. Mở Raica. macOS sẽ chặn lần mở đầu vì ứng dụng không được ký bằng chứng chỉ Apple developer và chưa notarize.
4. Vào **System Settings > Privacy & Security**, chọn **Open Anyway**.

Bạn cũng có thể gỡ dấu tải về bằng Terminal:

```sh
xattr -dr com.apple.quarantine /Applications/Raica.app
```

## Windows

Không có gói cho Windows, và Raica chưa được thử trên Windows.

## Kiểm file tải về

Mỗi gói có một file `.sha256` đi kèm. Tải cả hai vào cùng thư mục rồi chạy:

```sh
sha256sum -c raica-linux-x86_64.deb.sha256
```

Trên macOS dùng `shasum -a 256 -c raica-macos-arm64.dmg.sha256`.

## Cập nhật

Raica không tự cập nhật và không tự kiểm tra bản mới. Mục **Xem bản mới trên GitHub** trong menu **Trợ giúp** mở trang phát hành. Cài gói mới đè lên bản cũ là xong.

Nếu bạn đang dùng 0.2, lần mở đầu tiên mật khẩu được chuyển từ `secrets.json` sang keyring của hệ điều hành. Muốn quay về 0.2 thì phải gõ lại mật khẩu.

Khi lên từ 0.5.0 sang bản kế tiếp, lưu ý: bản 0.5.0 không mở được file kết nối do bản mới lưu. Bản cũ của file được giữ lại là `connections.json.v6.bak`, xem [lịch sử thay đổi](../../../CHANGELOG.md#unreleased) (tiếng Anh).

## Gỡ cài đặt

Cài bằng gói `.deb`:

```sh
sudo apt remove raica
```

Cài bằng script:

```sh
rm -r ~/.local/opt/raica ~/.local/bin/raica ~/.local/share/applications/raica.desktop ~/.local/share/icons/hicolor/1024x1024/apps/raica.png
```

Trên macOS, kéo Raica vào thùng rác.

Kết nối, script và lịch sử vẫn nằm trong `~/.config/raica`, mật khẩu vẫn nằm trong keyring. Muốn xoá luôn thì xoá các kết nối trong Raica trước khi gỡ.
