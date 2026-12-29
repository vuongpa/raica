# Gỡ lỗi và hỏi đáp

## Raica không khởi động

Chạy `raica` trong terminal, nó in ra lý do không mở được cửa sổ.

Nếu báo không có màn hình, hãy chạy Raica bên trong phiên desktop Wayland hoặc X11.

Nếu báo thiếu driver đồ hoạ thì cài driver. Raica vẽ bằng Vulkan, hoặc OpenGL qua EGL.

```sh
sudo apt install mesa-vulkan-drivers libvulkan1
sudo dnf install mesa-vulkan-drivers vulkan-loader
sudo pacman -S vulkan-icd-loader vulkan-intel
```

Chọn dòng đúng với bản phân phối của bạn, theo thứ tự: Ubuntu hoặc Debian, Fedora, Arch. Trên Arch với card khác thì dùng `vulkan-radeon` hoặc `nvidia-utils`.

Nếu thiếu thư viện trên Ubuntu hoặc Debian, cài `libxkbcommon-x11-0` và `libxcb-xkb1`.

## Cửa sổ đen thui

Lỗi này từng gặp trên Ubuntu 22.04 không có driver đồ hoạ, ví dụ máy ảo không bật tăng tốc 3D. Chạy Raica bằng OpenGL phần mềm:

```sh
VK_ICD_FILENAMES=/nonexistent raica
```

## Chứng chỉ bị từ chối

`verify-full` kiểm cả chứng chỉ lẫn tên host bạn gõ. Hãy gõ đúng tên có trong chứng chỉ, hoặc chọn file CA đã ký nó. `verify-ca` bỏ qua tên host nhưng bắt buộc có file CA.

## SSH tunnel không lên

- Gặp host key lạ thì chạy lệnh Raica đưa ra, kiểm key, chấp nhận rồi kết nối lại.
- Gặp `Permission denied` thì thêm khoá vào ssh-agent bằng `ssh-add`, hoặc chọn file khoá ở trang SSH. Raica không hỏi passphrase được.
- Host và port ở trang Chính là địa chỉ nhìn từ máy SSH.

## Câu lệnh ghi tự bị rollback

Safe run chờ 30 giây. Transaction thủ công trên Production bị rollback sau 5 phút để yên.

## Raica từ chối chạy script

Trong Safe run, `BEGIN`, `COMMIT` và `ROLLBACK` đi cùng câu ghi bị từ chối, script trộn câu rollback được với câu không rollback được cũng vậy. Chạy riêng từng phần, hoặc chọn **Commit thủ công**.

## Sao không thấy nút hoàn tác

Chỉ câu `UPDATE` hoặc `DELETE` đơn giản, hoặc một lần lưu trên lưới, chạy qua Safe run mới hoàn tác được, và chỉ trong 7 ngày. Khi từ chối, hộp thoại có ghi lý do. Xem [khi nào không hoàn tác được](safe-run.md#khi-nào-không-hoàn-tác-được).

## Sao không sửa được mấy ô này

View, kết quả truy vấn, kết nối chỉ đọc và giá trị nhị phân không sửa được. Bảng không có khoá chính thì thêm dòng được nhưng không sửa được. Muốn sửa dữ liệu lấy từ truy vấn, hãy mở bảng đó từ cây bên trái.

## Mất kết nối

Raica nhận ra kết nối đã chết sau khi máy ngủ hoặc rớt mạng và mở kết nối mới. Nếu còn thay đổi chưa commit, nó báo là đã mất. Nếu mạng rớt trong lúc câu lệnh đang chạy, Raica báo mất kết nối PostgreSQL sau khoảng 40 giây. Với MySQL trên Linux, ước tính khoảng 11 phút, tính theo cấu hình keepalive của hệ thống chứ chưa đo.

## Raica cứ hỏi lại mật khẩu

Có thể keyring đang khoá hoặc dịch vụ keyring đã tắt. Mở khoá rồi kết nối lại. Trong trường hợp này Raica không ghi mật khẩu ra file.

## Chạy thử với cấu hình trắng

Trỏ Raica sang thư mục khác:

```sh
RAICA_CONFIG_DIR=/tmp/raica-test raica
```

## Đã thử trên hệ nào

Các gói Linux đã chạy thử trong container Ubuntu 22.04 và 24.04, và được dùng trên Ubuntu 26.04. Raica cũng đang được dùng trên macOS chip Apple Silicon. Windows chưa được thử và không có gói cài. Fedora, Arch và Debian chưa thử. Phần kiểm tra chạy trên X11, chưa thử Wayland.

Test tự động chạy trên Linux. Bộ chính dùng PostgreSQL 17, MySQL 8.4 và SQLite. MariaDB 11.8, CockroachDB 26.4, TiDB 8.5, MongoDB và Redis có bộ test riêng, chạy tách ra. Oracle chưa được thử với server thật.

## Báo lỗi

Chọn **Chép thông tin chẩn đoán** trong menu **Trợ giúp**, rồi [mở issue](https://github.com/vuongpa/raica/issues/new/choose) và dán vào.
