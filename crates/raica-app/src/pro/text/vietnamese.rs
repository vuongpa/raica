use super::ProStrings;
use crate::pro::{
    data::{Refused, RowDifference, Skip},
    schema::{Change, Object, PartKind, Reason},
    slow::Blocked,
};

pub struct Vietnamese;

impl ProStrings for Vietnamese {
    fn banner(&self) -> &'static str {
        "Tính năng Pro. Miễn phí trong giai đoạn beta. Các bản sau sẽ cần tài khoản trả phí."
    }

    fn free_and_pro(&self) -> &'static str {
        "Miễn phí và Pro"
    }

    fn free_and_pro_lines(&self) -> [&'static str; 4] {
        [
            "Raica đang ở giai đoạn beta. Hiện tại mọi thứ đều miễn phí.",
            "Ba tính năng sẽ cần tài khoản trả phí ở các bản sau: so sánh schema, so sánh dữ liệu \
             và thống kê query chậm từ server.",
            "Phần còn lại vẫn miễn phí, gồm cả Safe run, hoàn tác, chế độ chỉ đọc và hộp xác nhận \
             trước câu lệnh phá huỷ.",
            "Giá và thời điểm chưa chốt. Chúng sẽ được ghi trong ghi chú phát hành trước khi có \
             bất kỳ thay đổi nào.",
        ]
    }

    fn tools(&self) -> &'static str {
        "So sánh và phân tích"
    }

    fn tools_label(&self) -> &'static str {
        "Phân tích"
    }

    fn compare_schemas(&self) -> &'static str {
        "So sánh schema"
    }

    fn compare_data(&self) -> &'static str {
        "So sánh dữ liệu"
    }

    fn slow_queries(&self) -> &'static str {
        "Query chậm"
    }

    fn source(&self) -> &'static str {
        "Nguồn"
    }

    fn target(&self) -> &'static str {
        "Đích"
    }

    fn connection(&self) -> &'static str {
        "Chọn kết nối"
    }

    fn schema(&self) -> &'static str {
        "Chọn schema"
    }

    fn table(&self) -> &'static str {
        "Chọn bảng"
    }

    fn compare(&self) -> &'static str {
        "So sánh"
    }

    fn comparing(&self) -> &'static str {
        "Đang so sánh…"
    }

    fn stop(&self) -> &'static str {
        "Dừng"
    }

    fn stopped(&self) -> &'static str {
        "Đã dừng so sánh. Không có kết quả."
    }

    fn different_engines(&self) -> &'static str {
        "Nguồn và đích phải cùng loại database."
    }

    fn choose_both(&self) -> &'static str {
        "Chọn nguồn và đích rồi bấm So sánh. Cả hai chỉ được đọc. \
         Script sẽ làm đích giống nguồn."
    }

    fn open_script(&self) -> &'static str {
        "Mở script trong SQL editor"
    }

    fn nothing_ticked(&self) -> &'static str {
        "Chọn ít nhất một thay đổi."
    }

    fn no_differences(&self) -> &'static str {
        "Không có khác biệt ở bảng, cột, khoá, index, khoá ngoại và view."
    }

    fn schema_summary(&self, differences: usize, ticked: usize) -> String {
        format!("{differences} khác biệt, đã chọn {ticked}")
    }

    fn change(&self, change: Change) -> &'static str {
        match change {
            Change::Missing => "Thêm",
            Change::Extra => "Xoá",
            Change::Changed => "Sửa",
        }
    }

    fn object(&self, object: Object) -> &'static str {
        match object {
            Object::Table => "bảng",
            Object::Column => "cột",
            Object::Part(PartKind::PrimaryKey) => "khoá chính",
            Object::Part(PartKind::Unique) => "ràng buộc unique",
            Object::Part(PartKind::Check) => "ràng buộc check",
            Object::Part(PartKind::Exclusion) => "ràng buộc exclusion",
            Object::Part(PartKind::Index) => "index",
            Object::Part(PartKind::ForeignKey) => "khoá ngoại",
            Object::View => "view",
        }
    }

    fn destructive(&self) -> &'static str {
        "Mất dữ liệu"
    }

    fn reason(&self, reason: &Reason) -> String {
        match reason {
            Reason::UnsupportedTable => {
                "Không sinh câu lệnh: chưa hỗ trợ bảng phân vùng, kế thừa, foreign và virtual"
                    .into()
            }
            Reason::Rebuild => "Không sinh câu lệnh: SQLite phải dựng lại bảng".into(),
            Reason::ColumnInUse => {
                "Không sinh câu lệnh: SQLite không xoá được cột đang nằm trong khoá hoặc ràng buộc"
                    .into()
            }
            Reason::CannotAdd => {
                "Không sinh câu lệnh: SQLite không thêm được cột này vào bảng".into()
            }
            Reason::Referenced => {
                "Không sinh câu lệnh: bảng khác đang tham chiếu, xoá có thể mất dữ liệu của chúng"
                    .into()
            }
            Reason::NeedsConversion => {
                "Không sinh câu lệnh: đổi kiểu này cần cách chuyển đổi do bạn viết".into()
            }
            Reason::UsedByView(view) => {
                format!("Không sinh câu lệnh: view {view} đang dùng cột này")
            }
            Reason::Generated => "Không sinh câu lệnh: biểu thức generated khác nhau".into(),
            Reason::Sequence => "Không sinh câu lệnh: cần thiết lập sequence".into(),
            Reason::AutoIncrement => {
                "Không sinh câu lệnh: cột AUTO_INCREMENT phải thêm cùng khoá của nó".into()
            }
            Reason::Missing(name) => {
                format!("Không sinh câu lệnh: schema đích không có {name}")
            }
        }
    }

    fn in_source(&self) -> &'static str {
        "Nguồn"
    }

    fn in_target(&self) -> &'static str {
        "Đích"
    }

    fn statements(&self) -> &'static str {
        "Câu lệnh"
    }

    fn pick_difference(&self) -> &'static str {
        "Chọn một khác biệt để xem hai bên và câu lệnh của nó."
    }

    fn rows_read(&self, rows: u64) -> String {
        format!("Đã đọc {rows} dòng")
    }

    fn refused(&self, refused: &Refused) -> String {
        match refused {
            Refused::NoPrimaryKey => {
                "Cả hai bảng phải có khoá chính mới so sánh từng dòng được.".into()
            }
            Refused::KeysDiffer => "Hai bảng có khoá chính khác nhau.".into(),
            Refused::KeyNotComparable(column) => format!(
                "Cột khoá chính {column} không so sánh chính xác được nên không so sánh được \
                 hai bảng."
            ),
        }
    }

    fn null_key(&self) -> &'static str {
        "Có dòng để NULL ở khoá chính nên không so sánh được."
    }

    fn unsorted(&self) -> &'static str {
        "Server không trả dòng theo thứ tự khoá ổn định. Không hiện kết quả."
    }

    fn incomplete(&self) -> &'static str {
        "Có bảng chưa đọc hết. Không hiện kết quả."
    }

    fn row_totals(&self, source: u64, target: u64) -> String {
        format!("Nguồn {source} dòng, đích {target} dòng")
    }

    fn missing_rows(&self, count: u64) -> String {
        format!("đích thiếu {count}")
    }

    fn extra_rows(&self, count: u64) -> String {
        format!("đích thừa {count}")
    }

    fn changed_rows(&self, count: u64) -> String {
        format!("khác {count}")
    }

    fn insert_rows(&self, count: u64) -> String {
        format!("Insert {count}")
    }

    fn update_rows(&self, count: u64) -> String {
        format!("Update {count}")
    }

    fn delete_rows(&self, count: u64) -> String {
        format!("Delete {count}")
    }

    fn same_data(&self) -> &'static str {
        "Các cột được so sánh có dữ liệu giống nhau."
    }

    fn too_many(&self, limit: u64) -> String {
        format!(
            "Có hơn {limit} dòng khác nhau nên không sinh script. Hãy dùng công cụ chuyên chép \
             cả bảng."
        )
    }

    fn skipped(&self, column: &str, skip: &Skip) -> String {
        match skip {
            Skip::OnlyInSource => format!("{column}: chỉ có ở nguồn, không so sánh"),
            Skip::OnlyInTarget => format!("{column}: chỉ có ở đích, không so sánh"),
            Skip::TypesDiffer(source, target) => {
                format!("{column}: nguồn {source}, đích {target}, không so sánh")
            }
            Skip::Generated => format!("{column}: server tự sinh, không so sánh"),
            Skip::Identity => format!("{column}: cột identity không ghi được, không so sánh"),
            Skip::Unsupported(kind) => {
                format!("{column}: kiểu {kind} không chép chính xác được, không so sánh")
            }
        }
    }

    fn referenced_warning(&self) -> &'static str {
        "Bảng khác đang tham chiếu bảng đích. Xoá dòng có thể lỗi hoặc xoá theo dữ liệu của chúng."
    }

    fn sequences_note(&self) -> &'static str {
        "Khoá được insert không làm sequence chạy tiếp."
    }

    fn unfilled_note(&self) -> &'static str {
        "Dòng được insert không có các cột không so sánh. Server dùng giá trị mặc định hoặc từ chối dòng đó."
    }

    fn difference_column(&self) -> &'static str {
        "Khác biệt"
    }

    fn row_change(&self, difference: &RowDifference) -> &'static str {
        match difference {
            RowDifference::Missing(_) => "Đích thiếu",
            RowDifference::Extra(_) => "Đích thừa",
            RowDifference::Changed { .. } => "Khác",
        }
    }

    fn column(&self) -> &'static str {
        "Cột"
    }

    fn reload(&self) -> &'static str {
        "Tải lại"
    }

    fn statement(&self) -> &'static str {
        "Câu lệnh"
    }

    fn calls(&self) -> &'static str {
        "Số lần gọi"
    }

    fn total_time(&self) -> &'static str {
        "Tổng ms"
    }

    fn mean_time(&self) -> &'static str {
        "Trung bình ms"
    }

    fn rows(&self) -> &'static str {
        "Số dòng"
    }

    fn open_in_editor(&self) -> &'static str {
        "Mở trong SQL editor"
    }

    fn no_statements(&self) -> &'static str {
        "Server chưa ghi nhận câu lệnh nào cho database này."
    }

    fn blocked(&self, blocked: &Blocked) -> String {
        match blocked {
            Blocked::NoStatistics => "SQLite không lưu thống kê query.".into(),
            Blocked::Unsupported(engine) => {
                format!("Chưa xem được query chậm trên {}.", engine.label())
            }
            Blocked::ExtensionMissing => {
                "Database này chưa bật extension pg_stat_statements. Quản trị viên bật bằng lệnh \
                 bên dưới. Server cũng cần có pg_stat_statements trong shared_preload_libraries, \
                 thêm vào thì phải khởi động lại. Raica không tự thay đổi gì."
                    .into()
            }
            Blocked::NotPreloaded => "pg_stat_statements đã cài nhưng chưa được nạp. Thêm nó vào \
                 shared_preload_libraries trong postgresql.conf rồi khởi động lại server."
                .into(),
            Blocked::SchemaOff => {
                "performance_schema đang tắt. Bật nó trong cấu hình server rồi khởi động lại."
                    .into()
            }
            Blocked::ConsumerOff => {
                "Server không thu thập tổng hợp câu lệnh. Quản trị viên bật bằng lệnh bên dưới."
                    .into()
            }
            Blocked::NoAccess(message) => format!(
                "User này không được đọc thống kê. Nhờ quản trị viên cấp quyền bên dưới.\n{message}"
            ),
        }
    }

    fn copy_command(&self) -> &'static str {
        "Copy lệnh"
    }

    fn own_only(&self, user: &str) -> String {
        format!(
            "Chỉ đọc được câu lệnh do {user} chạy. Muốn xem tất cả, quản trị viên chạy \
             GRANT pg_read_all_stats TO {user}."
        )
    }

    fn copied(&self) -> &'static str {
        "Đã copy"
    }
}
