# UX của DBeaver Community: cách tương tác cần làm theo

Tài liệu mô tả hành vi và cách tổ chức thông tin, không mô tả diện mạo. Nguồn là wiki chính thức và mã nguồn DBeaver tại commit `be798a20c35cfeafcdf4833037e9866f829d3f41` (23/12/2026), chỉ đọc, không build, không chạy.

Ký hiệu nguồn:

- `W:Trang` = https://github.com/dbeaver/dbeaver/wiki/Trang
- Đường dẫn dạng `NAV/…` là file trong https://github.com/dbeaver/dbeaver/tree/be798a20c35cfeafcdf4833037e9866f829d3f41/plugins
- `NAV` = `org.jkiss.dbeaver.ui.navigator`, `DATA` = `org.jkiss.dbeaver.ui.editors.data`, `SQL` = `org.jkiss.dbeaver.ui.editors.sql`, `MODEL` = `org.jkiss.dbeaver.model`, `CORE` = `org.jkiss.dbeaver.core`
- `…/RSV.java` = `DATA/src/org/jkiss/dbeaver/ui/controls/resultset/ResultSetViewer.java`

Khi wiki và mã nguồn lệch nhau thì theo mã nguồn.

## 1. Bố cục cửa sổ

- Cột trái chiếm 25% bề ngang. Phía trên là hai tab chồng nhau: cây kết nối (tên hiện tại **Connections**, trước gọi Database Navigator) và **Projects**. Phía dưới (30% chiều cao cột) là **Files** (Project Explorer). Phần còn lại là vùng editor nhiều tab; vùng dưới phải chỉ xuất hiện khi có view cần đến. (`CORE/src/org/jkiss/dbeaver/ui/perspective/DBeaverPerspective.java`, `NAV/OSGI-INF/l10n/bundle.properties`)
- Project chứa Scripts, Bookmarks, Diagrams. Script SQL là file thật trong thư mục Scripts. (W:Project-Explorer)
- Mọi view và editor kéo, ghép, thu nhỏ, phóng to được; đúp vào thanh tab để phóng to. (W:Application-Window-Overview)
- Toolbar chính đi theo editor đang focus: kết nối mới, connect/reconnect/disconnect, commit, rollback, chế độ auto-commit, transaction log, khoá read-only, **chọn kết nối**, **chọn database/schema**, nút SQL. Nút không áp dụng được thì xám đi. (`CORE/plugin.xml`, W:Application-Window-Overview)
- Màu loại kết nối đi theo object ở cây, tab, editor và thanh công cụ của lưới. (W:Connection-Types, `…/RSV.java` `markConnectionTypeColor`)

## 2. Việc: tạo và cấu hình kết nối

- `Ctrl+Shift+N` mở wizard: chọn driver (có ô tìm) → trang Main (host, port, database, user, password; SQLite là đường dẫn file) → **Test Connection** → Finish. (W:Create-Connection)
- "Connection details" mở trang General: tên, **loại kết nối**, mô tả, kiểu xem cây, thư mục, bảo mật, bộ lọc object, khởi tạo (auto-commit, isolation, schema mặc định, keep-alive, SQL chạy khi nối). (W:Create-Connection)
- PostgreSQL có ô **Show all databases**; tắt thì không liệt kê các database khác. (W:Database-driver-PostgreSQL)
- Sửa kết nối: `F4` trên node kết nối hoặc menu chuột phải → Edit connection. (W:Connection-Types)

Ba loại kết nối dựng sẵn (W:Connection-Types, `MODEL/src/org/jkiss/dbeaver/model/connection/DBPConnectionType.java`):

| | Development (mặc định) | Test | Production |
|---|---|---|---|
| Màu nền | trắng | xanh lá nhạt | đỏ nhạt |
| Auto-commit | bật | bật | **tắt** |
| Hỏi trước khi chạy INSERT/UPDATE/DELETE | không | không | **có** |
| Hỏi (kèm xem script) trước khi lưu dữ liệu lưới | không | **có** | **có** |
| Tự đóng transaction rảnh | 30 phút | 15 phút | 10 phút |
| Tự ngắt kết nối rảnh | 4 giờ | 2 giờ | 1 giờ |

- **Read-only** là thuộc tính riêng của kết nối, bật tắt được ngay trên toolbar; còn có các quyền chặn lẻ: sửa dữ liệu, sửa cấu trúc, chạy script, import. (W:Managing-security-restrictions-for-database-connection)
- Chế độ transaction: Auto-commit hoặc Manual commit, đổi trên toolbar. Manual thì có nút Commit, Rollback và chỉ báo số thay đổi đang chờ; có cửa sổ Transaction log và Pending transactions. **Smart commit** (mặc định tắt): SELECT chạy auto-commit, câu ghi tự chuyển sang manual. (W:Auto-and-Manual-Commit-Modes, W:Pending-Transactions)
- `DROP` và `UPDATE`/`DELETE` không có `WHERE` bị hỏi lại ở mọi loại kết nối; nhiều câu nguy hiểm thì có "Yes to All". (W:SQL-Execution, `SQL/src/org/jkiss/dbeaver/ui/editors/sql/SQLEditor.java`, `MODEL/src/org/jkiss/dbeaver/model/sql/SQLQuery.java` `isDeleteUpdateDangerous`)

## 3. Việc: tìm object trong cây

Phân cấp (thư mục chỉ hiện khi server hỗ trợ):

- PostgreSQL (`org.jkiss.dbeaver.ext.postgresql/plugin.xml`): kết nối → Databases → db → Schemas → schema → Tables, Foreign Tables, Views, Materialized Views, Indexes, Functions, Sequences, Data types, Aggregate functions. Cấp db còn có Event Triggers, Publications, Subscriptions, Extensions, Storage, System Info, Roles. Dưới bảng: Columns, Constraints, Foreign Keys, Indexes, Dependencies, References, Partitions, Triggers, Rules, Policies.
- MySQL/MariaDB (`org.jkiss.dbeaver.ext.mysql/plugin.xml`): kết nối → Databases → db → Tables, Views, Indexes, Procedures, Triggers, Events (MariaDB thêm Packages, Sequences); cấp kết nối còn Users, Administer, System Info. Dưới bảng: Columns, Constraints, Foreign Keys, References, Triggers, Indexes, Partitions.
- SQLite (cây generic cộng phần chèn của `org.jkiss.dbeaver.ext.sqlite/plugin.xml`, `org.jkiss.dbeaver.ext.generic/plugin.xml`): không có database/schema, vào thẳng Tables, Views, Indexes, Triggers…; dưới bảng: Columns, Keys, Foreign Keys, Indexes, References, Triggers.

Thao tác trên node:

- **Đúp chuột vào kết nối: mở/đóng nhánh** (mặc định; đổi được thành mở thuộc tính, connect/disconnect, mở script gần nhất, script mới). **Đúp chuột vào object (bảng, view, cột…): mở object editor**. (`NAV/src/org/jkiss/dbeaver/ui/internal/UINavigatorPreferencesInitializer.java`, `NAV/src/org/jkiss/dbeaver/ui/navigator/database/NavigatorViewBase.java`)
- `Enter` và `F4` trên object mở object editor. (W:Database-Object-Editor) Editor mở lại **tab con dùng lần trước**. (W:Database-Navigator, "Default editor page")
- `Ctrl+Enter` trên cây: mở script SQL gần nhất của kết nối; `Ctrl+Alt+Enter`: console không lưu file; `F3`: hộp chọn script (có nút New); `Ctrl+]`: script mới. (`SQL/plugin.xml`, W:SQL-Editor)
- `F2` đổi tên, `F5` làm mới, `Delete` xoá object (đụng DB thật), `Alt+Insert` tạo object cùng loại. (W:Shortcuts, W:Database-Navigator)
- Ô lọc trên cây: gõ là lọc và tô chỗ khớp, hỗ trợ `*` và nhiều mẫu; **chỉ lọc nhánh đã mở**. Có nút đổi phạm vi lọc (kết nối / schema / bảng), "chỉ hiện kết nối đang nối", Collapse All, **Link with editor** (`Ctrl+Shift+,`). (W:Filter-Database-Objects, W:Database-Navigator)
- Bên phải node có thống kê (ví dụ dung lượng bảng), cạnh tên kết nối có host. (`UINavigatorPreferencesInitializer.java`)
- Kéo object thả vào editor SQL để chèn tên. (W:Database-Navigator)

Menu chuột phải (W:Database-Navigator; thứ tự nhóm theo `NAV/src/org/jkiss/dbeaver/ui/navigator/NavigatorUtils.java`, `CORE/plugin.xml`, `SQL/plugin.xml`); mục mặc định khi đúp được in đậm:

- **Kết nối**: Set as default (khi áp dụng), SQL Editor ▸ (Open SQL script, Last edited, New, Open SQL console), Create ▸, Edit connection, Filter ▸, Connect / Invalidate-Reconnect / Disconnect, Copy, Paste, Delete, Rename, Refresh.
- **Schema/database**: Set as default, SQL Editor ▸, Edit/View, Create ▸, View Diagram, Filter ▸, Tools ▸, Generate SQL ▸ (DDL), Copy, Rename, Delete, Refresh.
- **Bảng/view**: Edit/View object, **View Data**, SQL Editor ▸, Read data in SQL console, Filter ▸ (Hide, Show only, Configure, Toggle, Clear), Generate SQL ▸ (SELECT, INSERT, UPDATE, DELETE, MERGE, DDL), Export Data, Import Data, Compare, Tools ▸, Copy, Copy Advanced Info (tên đầy đủ), Delete, Rename, Refresh.
- **Thư mục (Tables, Columns…)**: Create new, Configure filter, Refresh.

## 4. Việc: xem cấu trúc một bảng

- Object editor có ba tab: **Properties**, **Data** (chỉ bảng và view), **ER Diagram** (bảng và schema). (W:Database-Object-Editor, `DATA/plugin.xml`, `org.jkiss.dbeaver.ui.editors.erd/plugin.xml`)
- Trên editor có **breadcrumb** đường dẫn cha (kết nối → db → schema → bảng); mỗi mắt xích bấm được để xem con hoặc mở editor. (W:Database-Object-Editor, `NAV/src/org/jkiss/dbeaver/ui/navigator/breadcrumb/NodeBreadcrumbViewer.java`)
- Properties: khối thuộc tính chung ở trên, các tab dọc cho phần con (cột, khoá, index, DDL…); chuyển bằng `Alt+Shift+↑/↓`. Thanh dưới: tìm, lọc, chọn cột, refresh, tạo, xoá, **Save** (`Ctrl+S`, mở hộp xem SQL trước khi ghi), Revert. (W:Properties-Editor, W:Shortcuts)
- Trong SQL editor: `Ctrl`+bấm vào tên bảng hoặc `F4` mở object đó. (W:SQL-Editor, `SQL/plugin.xml`)

## 5. Việc: xem, lọc, sắp xếp dữ liệu

Lưới Data và lưới kết quả SQL là **cùng một component**. (W:Data-Editor)

- Trên cùng: ô lọc nhận **biểu thức WHERE** (không gõ chữ WHERE), `Enter` để áp, có gợi ý `Ctrl+Space`, lịch sử bộ lọc (Manage Filters), nút xoá mọi lọc/sắp xếp, nút Custom Filters, back/forward. (W:Data-Filters, W:Data-Editor)
- Cửa sổ **Custom Filters**: bảng cột với Visible, Pinned, Order (bấm 1/2/3 lần = ASC/DESC/bỏ), Criteria; tab Custom nhập WHERE và ORDER BY. (W:Data-Filters)
- Sắp xếp: biểu tượng/menu ở tiêu đề cột hoặc `Ctrl+2`; sắp nhiều cột theo thứ tự chọn. Chiến lược mặc định **Smart**: phía client hoặc server tuỳ tình huống. (W:Data-Filters, `MODEL/src/org/jkiss/dbeaver/ModelPreferences.java`)
- Lọc nhanh từ ô (`F11`): Filter by value (=, <>, >, <), dạng nhập tay, theo nội dung clipboard, IS NULL, IS NOT NULL; `Ctrl+F11` lọc theo các giá trị khác nhau của cột. (W:Data-Filters, `DATA/plugin.xml`)
- Khoá ngoại: ô có biểu tượng liên kết, `Alt+Space` hoặc bấm để nhảy sang bảng đích đã lọc sẵn **ngay trong editor**, `Ctrl`+bấm mở tab mới; "Referencing tables" đi chiều ngược; back/forward quay lại. (W:Navigation)
- **Nạp trang**: mặc định **200 dòng**, cuộn tới cuối tự nạp tiếp; `Ctrl+Alt+N` nạp trang sau, `Ctrl+Shift+=` nạp hết. (`ModelPreferences.java` `RESULT_SET_MAX_ROWS`, `DATA/plugin.xml`, W:Navigation)
- **Thanh dưới lưới** theo thứ tự: Refresh (kèm tự làm mới định kỳ) · nhóm sửa (Save, Cancel, undo, redo, sửa/thêm/nhân bản/xoá dòng) · dòng đầu/trước/sau/cuối, fetch page, fetch all · cấu hình · export · ô **fetch size** sửa trực tiếp · **Calculate total row count** (bấm mới đếm) · thống kê vùng chọn · thông báo "N row(s) fetched" kèm thời gian. (`…/RSV.java` `createStatusBar0`, `DATA/plugin.xml`)
- Góc trên trái lưới có chỉ báo vì sao sửa được hay không: khoá chính đang dùng, không có khoá unique, khoá ảo, thiếu metadata, kết nối read-only. (W:Data-Editor)

## 6. Việc: đọc kỹ một dòng hoặc một giá trị

- `Tab` chuyển Grid ↔ **Record** (cột thành hàng). `Ctrl+`` đổi kiểu trình bày (Grid, Text…). (W:Data-View-and-Format, `DATA/plugin.xml`)
- Panel bên phải, `F7` bật tắt, `Ctrl+Tab` chuyển focus lưới ↔ panel (W:Panels, W:Shortcuts):
  - **Value**: xem/sửa text dài, JSON, XML, nhị phân; format, load/save file; Apply hoặc Auto-apply (mới đưa vào lưới, chưa ghi DB). (W:Value-Panel)
  - **Grouping**: kéo cột vào để GROUP BY, mặc định COUNT, thêm hàm, lọc trùng (COUNT > 1), phần trăm, xem câu query. (W:Grouping-Panel)
  - **Calc**: tự tính trên vùng ô đang chọn (count, distinct, sum, avg, min, max, median, mode). (W:Calc-Panel)
  - **Metadata**: kiểu, độ dài, nullable, default, ràng buộc của từng cột; chỉ đọc. (W:Metadata-Panel)
  - **References**: dòng cha và các dòng con theo khoá ngoại. (W:References-Panel)

Menu chuột phải trên ô (`…/RSV.java` `fillContextMenu`, W:Data-Editor): Copy, Advanced Copy ▸, Paste, Advanced Paste │ Filter ▸, Order ▸, Navigate ▸, Edit ▸ │ Panels ▸, View/Format ▸, Hints ▸, Logical structure ▸, Layout ▸ │ Export data, Open with ▸, Generate SQL ▸ │ Refresh. Tiêu đề cột thay Copy bằng Copy column names.

## 7. Việc: sửa dữ liệu

- Đúp chuột hoặc `Enter`: **sửa tại ô**. `Shift+Enter`: hộp/editor riêng cho giá trị dài; CLOB/BLOB mở tab riêng. (W:Data-Viewing-and-Editing, `DATA/plugin.xml`)
- Menu Edit: Set NULL, Set default (`Ctrl+Backspace`), Reset ô về gốc (`Esc`), Add (`Alt+Insert`), Duplicate (`Ctrl+Alt+Insert`), Delete (`Alt+Delete`), chép giá trị dòng trên (`Ctrl+D`) hoặc dòng dưới. (`…/RSV.java`, `DATA/plugin.xml`)
- **Thay đổi chờ lưu**: không ghi ngay. Dòng xoá tô đỏ, chỉ xoá khi Save. `Ctrl+Z`/`Ctrl+Y` hoàn tác giá trị ô (không hoàn tác thêm/xoá dòng). (W:Data-Viewing-and-Editing)
- **Save** `Ctrl+S`, **Cancel** `Ctrl+R`; mũi tên cạnh Save: **Generate script** (xem/chép SQL, không ghi), Apply and commit, bật tắt hỏi trước khi lưu. (`DATA/plugin.xml`)
- Refresh, lọc lại hoặc đóng khi còn thay đổi: "Result set was edited. Do you want to save changes in the database?" Yes / No / Cancel. (`…/RSV.java` `checkForChanges`, `DATA/OSGI-INF/l10n/bundle.properties`)
- Dán: `Ctrl+V` vào ô; `Ctrl+Shift+V` dán nhiều dòng/cột từ TSV, chọn cách hiểu NULL. (W:Data-Viewing-and-Editing)

## 8. Việc: mang dữ liệu ra

- `Ctrl+C`: chép ô/vùng dạng TSV. `Ctrl+Shift+C`: Advanced Copy (header, số dòng, quote, delimiter); `Ctrl+Alt+Shift+C`: chép lại với thiết lập lần trước. (W:Data-Viewing-and-Editing, `CORE/plugin.xml`)
- Advanced Copy ▸ Copy as CSV, JSON, Markdown, SQL (INSERT/UPDATE), XML, HTML, TXT, source code. (W:Data-Viewing-and-Editing)
- **Export wizard** (từ cây, lưới, hoặc "Export from Query"): định dạng và cột → cách đọc dữ liệu (query lại hay dùng dòng đã nạp, chỉ dòng/cột đang chọn) → thiết lập định dạng (delimiter, header, chuỗi NULL, encoding) → đích file → xem lại → chạy nền. Export lấy **toàn bộ** kết quả và giữ bộ lọc, thứ tự đang áp. (W:Data-export, W:Data-Editor)

## 9. Việc: viết và chạy SQL

- Mỗi kết nối có nhiều script, **tự lưu khi đóng**; tên tab dạng `<kết nối> Script`. Console thì không tạo file, `Ctrl+S` biến console thành script. (`SQL/src/org/jkiss/dbeaver/ui/editors/sql/internal/SQLEditorPreferencesInitializer.java`, `SQLEditor.java` `DEFAULT_TITLE_PATTERN`, W:Script-Management)
- Kết nối (`Ctrl+9`) và database/schema (`Ctrl+0`) của editor đổi được trên toolbar **mà giữ nguyên nội dung SQL**. (W:SQL-Editor, `NAV/plugin.xml`)

| Phím | Việc (`SQL/plugin.xml`, W:SQL-Execution) |
|---|---|
| `Ctrl+Enter` | chạy câu tại con trỏ hoặc đoạn bôi đen, dùng lại tab kết quả chưa ghim |
| `Ctrl+\` | như trên, mở tab kết quả mới |
| `Alt+X` | chạy cả script (hoặc các câu trong vùng chọn) tuần tự |
| `Ctrl+Alt+Shift+X` | chạy cả script, mỗi câu một tab |
| `Alt+P` | chạy từ vị trí con trỏ |
| `Ctrl+Shift+E` | explain plan |
| `Ctrl+Alt+Shift+C` | đếm số dòng của câu |
| `Alt+↑` / `Alt+↓` | nhảy tới câu trước/sau |

- Câu lệnh tách bằng `;` và cả dòng trống. Script lỗi thì mặc định **dừng và rollback**. Tham số `:name` mở hộp nhập giá trị; biến `@set`. (`ModelPreferences.java`, `SQLEditorPreferencesInitializer.java`, W:SQL-Execution)
- Lỗi hiện biểu tượng cạnh câu trong editor, rê chuột xem chi tiết. (W:SQL-Editor)
- Tab kết quả đặt theo tên bảng (`Album`, có join thì `Album(+)`), đổi được bằng `-- title: …`. Ghim `Ctrl+Shift+P` (tab ghim nằm bên trái, không bị ghi đè, phải bỏ ghim mới đóng), đóng `Ctrl+Shift+\`, menu "close all except/same query". (W:SQL-Execution, `SQL/plugin.xml`)
- Bố cục: `Ctrl+T` ẩn/hiện vùng kết quả, `Ctrl+Shift+T` phóng to, `Alt+T` chuyển focus, chia ngang hoặc dọc. Panel phụ: **Output** server (`Ctrl+Shift+O`), Execution log, Variables, Outline. (`SQL/plugin.xml`, W:SQL-Editor)
- **Gợi ý**: tự bật ngay khi gõ chữ và dấu `.`, `Ctrl+Space` gọi tay, khớp theo "chứa", chỉ một đề xuất thì chèn luôn, sau `*` thì bung danh sách cột. (`SQLEditorPreferencesInitializer.java`, W:SQL-Assist-and-Auto-Complete)
- Format `Ctrl+Shift+F`; comment `Ctrl+/`, `Ctrl+Shift+/`. Template: gõ tên rồi `Tab`, hoặc `Ctrl+Alt+Space` theo wiki (biến `${table}`, `${cursor}`…). (W:SQL-Formatting, W:SQL-Templates, `SQL/plugin.xml`)

## 10. Việc: tìm và mở lại

- `Ctrl+Shift+D` **Open Database Object**: gõ mẫu tên, tìm trong kết nối đang hoạt động, mở thẳng editor. (`NAV/plugin.xml`, `NAV/src/org/jkiss/dbeaver/ui/navigator/actions/NavigatorHandlerObjectGoto.java`)
- Search (`Ctrl+H`): **DB Metadata** (Starts with/Contains/Like, tối đa 100, chọn loại object và kết nối) và **DB Full-Text** (tìm giá trị trong dữ liệu, mặc định 10 dòng mỗi bảng); đúp kết quả để mở. (W:DB-Metadata-Search, W:DB-Full-Text-Search, W:Search-Tool)
- `Ctrl+F` tìm trong lưới đang mở. (W:Search-Tool)
- Mở lại: `F3` danh sách script, menu Recent SQL script, `Alt+←/→` lịch sử điều hướng editor, `Ctrl+E` danh sách editor đang mở, `Ctrl+3` tìm lệnh. (W:SQL-Editor, W:Shortcuts)
- **Query Manager**: log mọi câu đã chạy kèm thời gian, thời lượng, số dòng, lỗi; lọc theo loại. Bản CE xoá lịch sử khi khởi động lại. (W:Query-Manager)

## 11. Phím tắt chung

`Ctrl+Shift+N` kết nối mới · `F4` mở object · `F5` refresh · `F2` đổi tên · `Ctrl+S` lưu · `Ctrl+F4` đóng editor, `Ctrl+Shift+F4` đóng hết · `Ctrl+PageUp/Down` chuyển tab · `Ctrl+Alt+Shift+K` commit, `Ctrl+Alt+Shift+R` rollback (Windows; Linux là `Ctrl+4`, `Ctrl+8`). (W:Shortcuts, `CORE/plugin.xml`) Trên macOS wiki ghi `⌘` cho Enter, S, C, V, Z nhưng `⌃` cho nhiều phím riêng của DBeaver. (W:Shortcuts)

## 12. Ưu tiên

**Phải chép để dùng hằng ngày**, theo thứ tự:

1. Cây đúng phân cấp và đúng thao tác: đúp kết nối mở nhánh, đúp bảng mở editor, `Enter`/`F4`, menu chuột phải (View Data, SQL Editor, Generate SQL, Copy tên, Refresh), lọc cây.
2. SQL editor: kết nối + schema chọn được trên editor, `Ctrl+Enter` / `Ctrl+\` / `Alt+X`, gợi ý tự bật, lỗi tại chỗ, script tự lưu và mở lại theo kết nối.
3. Lưới: ô WHERE, sắp xếp, lọc theo giá trị từ chuột phải, fetch size + nạp tiếp, đếm dòng theo yêu cầu, thông báo số dòng và thời gian.
4. Sửa dữ liệu: sửa tại ô, chờ lưu, Save/Cancel/Script, Set NULL, thêm/nhân bản/xoá dòng, hỏi khi rời lúc còn thay đổi.
5. An toàn: Dev/Test/Prod có màu, hỏi trên Prod, read-only, cảnh báo DROP và UPDATE/DELETE thiếu WHERE, commit/rollback thủ công.
6. Value panel, record mode, `Ctrl+C` và Copy as (CSV, JSON, Markdown, SQL INSERT), export CSV/JSON.
7. Object editor Properties/Data (cột, khoá, index, DDL), breadcrumb, mở object theo tên (`Ctrl+Shift+D`), nhảy theo khoá ngoại có back/forward.

**Có thì tốt**: ghim tab kết quả; lịch sử câu lệnh; Custom Filters (ẩn/ghim cột); format SQL; template; Calc và Grouping; panel References/Metadata; tìm metadata nhiều kết nối; output server; explain; thư mục kết nối; Smart commit; dán nâng cao.

**Bỏ qua ở bản đầu**: ER Diagram, full-text search dữ liệu, import/migrate/compare, Projects và Git, Driver manager, task scheduler, chart/spatial, virtual keys và virtual model, dashboard/session/admin, tuỳ biến toolbar và ghép view tự do.

**Lệch giữa `docs/spec.md` 0.1 và DBeaver**: trong DBeaver `Ctrl+T` là ẩn/hiện vùng kết quả (script mới là `Ctrl+]`); đóng editor theo wiki là `Ctrl+F4` (`⌘W` trên macOS); `Esc` trong lưới là trả ô về gốc; trang mặc định 200 dòng (spec ghi 500); đúp kết nối là mở nhánh, không phải nối (mở nhánh kết nối chưa nối thì wiki không nói rõ có tự nối).

## 13. Chưa xác nhận được

- Không chạy DBeaver, nên chưa thấy thứ tự thật của từng mục menu lúc hiển thị; menu ở mục 3 và 6 là dựng từ khai báo và code, có thể thiếu hoặc khác thứ tự theo driver và phiên bản.
- Bấm một lần vào tiêu đề cột có sắp xếp hay chỉ chọn cột: chưa xác nhận.
- `Enter` trên node kết nối (suy là giống đúp chuột), hành vi mở nhánh khi chưa nối.
- Phím huỷ câu đang chạy: có lệnh cancel nhưng không thấy key binding trong `SQL/plugin.xml`.
- `F4` trên kết nối: W:Connection-Types nói mở thuộc tính kết nối, W:SQL-Editor nói mở hộp chọn script; theo binding thì `F4` là "mở object", script là `F3`.
- Wiki ghi một số phím SQL editor khác mã nguồn (`Ctrl+6`, `Ctrl+Alt+T`, `Ctrl+Shift+O` để import); tài liệu này lấy theo mã nguồn.
- Phím mặc định do Eclipse cung cấp (đóng tab, tìm, chuyển tab) không nằm trong repo, chỉ dựa vào wiki. Trang dbeaver.com/docs không được tải riêng; đã đọc bản wiki trên GitHub.
