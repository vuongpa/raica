# Raica 0.2: bộ giao diện riêng và UX theo DBeaver

Bổ sung cho `spec.md`. Chỗ nào hai tài liệu lệch nhau thì theo tài liệu này. Hành vi tham chiếu ở `ux-dbeaver.md`: chép cách làm việc của DBeaver, không chép diện mạo.

## Bộ giao diện `raica-ui`

Bỏ hẳn `gpui-component` và `gpui-kit`. Chỉ dùng `gpui` và `gpui-base` (lớp hành vi không vẽ gì: nhập chữ có IME, chọn, undo, editor, popup, focus, cuộn, chia khung). Mọi thứ nhìn thấy được do `raica-ui` vẽ. `raica-ui` không phụ thuộc `raica-domain`; app truyền dữ liệu và hàm tô màu vào.

Thành phần: button (primary, default, ghost, danger), icon button, icon SVG, text field, password field, SQL editor có số dòng và tô cú pháp, checkbox, segmented control, select, menu và context menu có phím tắt ở cột phải và menu con, toolbar, tabs có ghim và đóng, breadcrumb, split pane kéo được, tree ảo hoá, data table ảo hoá (chọn ô và vùng, kéo rộng cột, tiêu đề dính, số dòng, sửa tại ô), dialog, toast, tooltip, status bar, scrollbar, spinner, badge.

Mỗi component một file, token nằm một chỗ (`theme`), component không tự đặt màu hay cỡ cứng.

## Diện mạo

Phần mềm làm việc kiểu cũ: chữ nhỏ, dày thông tin, control trông chuẩn và quen. Theme sáng không có mảng nền tối nào. Đích hình ảnh là `design/prototype/index.html` (tạo bằng `python3 design/prototype/build.py`): nền xanh xám chuyển sắc, nút nổi, tab đang mở có vạch cam, icon nhiều màu. Bảng token dưới đây là bản nền; màu, gradient, bóng và bo góc lấy theo `theme.py` và để hết trong module theme.

| Token | Sáng (mặc định) | Tối |
|---|---|---|
| nền nội dung | `#ffffff` | `#1d2023` |
| nền khung, toolbar | `#f0f0f1` | `#26292d` |
| navigator, thanh trạng thái | `#ffffff` / `#f0f0f1`, chữ `#1d2327`, mục chọn `#dfe5fa` | theo nền khung |
| đường viền | `#c3c4c7` | `#3c4046` |
| chữ chính / phụ | `#1d2327` / `#50575e` | `#e6e7e9` / `#a7aaad` |
| sọc hàng | `#f6f7f7` | `#22252a` |
| nhấn | `#2f4cd6` | `#8199ff` |
| nguy hiểm | `#b32d2e` | `#f08a8b` |

Chữ 12px/15px bằng font hệ thống ở mọi nơi, kể cả cây và lưới dữ liệu, chỉ dùng 400 và 600. Riêng code (editor SQL, điều kiện lọc) dùng Meslo Wide 105 12px/15px, đóng gói trong `crates/raica-ui/assets/fonts/`. Số trong lưới dùng tabular-nums, mỗi bản ghi một dòng. Hàng dày như vim: cây và lưới 18px, header lưới 19px, menu 19px, control 22px, toolbar 32px. Viền 1px, bo 2px. Không cạnh nào vuông sắc: nút, ô nhập, tab, menu, mục đang chọn trong cây và menu, ô đang chọn trong lưới, dialog đều bo 2px. Icon 14px, thẳng hàng với chữ. Không câu giải thích, khẩu hiệu hay màn chào: chỗ cần giải thích thì dùng tooltip. Mọi thao tác chậm hơn 200ms có chỉ báo. Tương phản chữ tối thiểu 4.5:1. Môi trường staging vàng, prod đỏ, hiện ở cây, tab và toolbar.

## UX

Cửa sổ: toolbar chính (kết nối mới, connect/disconnect, commit, rollback, auto/manual, khoá chỉ đọc, chọn kết nối, chọn database/schema, nút SQL) theo editor đang focus, nút không dùng được thì xám; cột trái là cây kết nối có ô lọc; còn lại là vùng editor nhiều tab; thanh trạng thái.

Phải làm đúng theo `ux-dbeaver.md` mục 12, thứ tự ưu tiên 1 đến 7: cây và thao tác trên cây; SQL editor; lưới dữ liệu; sửa chờ lưu; an toàn môi trường và commit thủ công; value panel, record mode, Copy as; object editor Properties/Data, breadcrumb, `Ctrl+Shift+D`, nhảy khoá ngoại có back/forward. Trong phần "có thì tốt" làm thêm ghim tab kết quả.

Phím tắt theo DBeaver (macOS đổi `Ctrl` thành `Cmd`): `Ctrl+]` script mới, `Ctrl+Enter`, `Ctrl+\`, `Alt+X`, `Ctrl+Shift+N`, `Ctrl+Shift+D`, `F3`, `F4`, `F5`, `F7`, `Tab` chuyển Grid/Record trong lưới, `Ctrl+S`, `Ctrl+R` bỏ thay đổi, `Ctrl+F4` và `Ctrl+W` đóng tab, `Ctrl+Shift+P` ghim tab kết quả, `Ctrl+T` ẩn/hiện vùng kết quả, `Alt+Insert`, `Alt+Delete`, `Ctrl+Space`.

Môi trường ánh xạ sang loại kết nối của DBeaver: local và dev như Development; staging như Test (hỏi trước khi lưu lưới); prod như Production (mặc định manual commit, hỏi trước câu ghi và trước khi lưu lưới).

Ngôn ngữ giữ như 0.1: tiếng Anh mặc định, tiếng Việt chọn được.
