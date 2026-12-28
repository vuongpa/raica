use raica_domain::{
    CertificateFault, CsvFault, Dialect, Environment, Error, Feature, ImportFault, ImportNote,
    NoUndo, PasswordHome, Refusal, RowEffect, Skip, SkipReason, SshFault, SslMode, Totals,
    Transport, Uncounted, UrlFault, sql::Hazard,
};

use super::Strings;
use crate::{connections::DraftError, export::Folder, grid::Lock, safety::Action};

pub struct Vietnamese;

impl Vietnamese {
    fn counted(&self, count: u64, noun: &str) -> String {
        format!("{} {noun}", self.number(count))
    }
}

fn ssh_fault(fault: SshFault) -> &'static str {
    match fault {
        SshFault::MissingHost => "Chưa nhập SSH host",
        SshFault::UnsafeHost => {
            "SSH host không được bắt đầu bằng - hay chứa khoảng trắng, ký tự shell"
        }
        SshFault::UnsafeUser => {
            "User SSH không được bắt đầu bằng - hay chứa khoảng trắng, ký tự shell"
        }
        SshFault::SocketTarget => "Không đi qua SSH tunnel tới đường dẫn socket được",
    }
}

impl Strings for Vietnamese {
    fn language_name(&self) -> &'static str {
        "Tiếng Việt"
    }

    fn thousands_separator(&self) -> char {
        '.'
    }

    fn decimal_separator(&self) -> char {
        ','
    }

    fn date_time_format(&self) -> &'static str {
        "%d/%m %H:%M:%S"
    }

    fn command_help(&self) -> &'static str {
        "Cách dùng:
  raica              Mở cửa sổ
  raica mcp          MCP server chỉ đọc cho công cụ AI, qua stdin và stdout
  raica --version    In phiên bản
  raica --help       In trợ giúp này

`raica mcp` chỉ dùng được kết nối đã bật \"Cho công cụ AI đọc\".
Hướng dẫn: https://github.com/vuongpa/raica/blob/main/docs/guide/vi/ai-tools.md"
    }

    fn unknown_argument(&self, argument: &str) -> String {
        format!("Không hiểu tham số: {argument}\nChạy raica --help để xem raica nhận gì.")
    }

    fn ai_access_option(&self) -> &'static str {
        "Cho công cụ AI đọc"
    }

    fn ai_access_note(&self) -> &'static str {
        "Công cụ dùng raica mcp truy vấn được. Dữ liệu đọc được sẽ gửi tới công cụ AI."
    }

    fn ai_access_needs_saved_password(&self) -> &'static str {
        "Công cụ AI không dùng được kết nối hỏi mật khẩu mỗi lần."
    }

    fn ai_access_prod_title(&self) -> &'static str {
        "Cho công cụ AI đọc Production?"
    }

    fn ai_access_prod_message(&self) -> &'static str {
        "Công cụ AI sẽ truy vấn được database Production này. Dữ liệu truy vấn được sẽ gửi tới công cụ AI và đơn vị vận hành nó. Lớp bảo vệ chắc chắn là tài khoản database chỉ có quyền đọc."
    }

    fn ai_access_allow(&self) -> &'static str {
        "Cho công cụ AI đọc"
    }

    fn history_from_ai(&self) -> &'static str {
        "AI chạy"
    }

    fn app_name(&self) -> &'static str {
        "Raica"
    }

    fn error(&self, error: &Error) -> String {
        match error {
            Error::Connection(message)
            | Error::Query(message)
            | Error::QueryAt { message, .. }
            | Error::Storage(message) => message.clone(),
            Error::Cancelled => "Đã huỷ câu lệnh".into(),
            Error::RolledBack => "Đã rollback".into(),
            Error::ReadOnly => "Kết nối này đang ở chế độ chỉ đọc".into(),
            Error::Conflict(refusal) | Error::Refused(refusal) => self.refusal(refusal),
        }
    }

    fn refusal(&self, refusal: &Refusal) -> String {
        match refusal {
            Refusal::MissingSqliteFile => "Chưa chọn file SQLite".into(),
            Refusal::UnknownConnection => "Kết nối không còn tồn tại".into(),
            Refusal::NoDatabaseChosen => {
                "Tab này chưa có database, chọn trên thanh công cụ hoặc chạy USE trước".into()
            }
            Refusal::OracleMode => {
                "sql_mode=ORACLE luôn tắt: Raica không đọc được câu lệnh ở chế độ này".into()
            }
            Refusal::WrongServer(engine) => format!(
                "Server này là {name}. Chọn loại database {name}",
                name = engine.label()
            ),
            Refusal::UnsupportedEngine(engine) => format!("Chưa hỗ trợ {}", engine.label()),
            Refusal::Unsupported(engine, feature) => {
                let feature = match feature {
                    Feature::Writes => "sửa dữ liệu",
                    Feature::Editing => "sửa dòng",
                    Feature::Undo => "hoàn tác",
                    Feature::Import => "nhập file",
                    Feature::Sessions => "xem danh sách phiên",
                    Feature::AiTools => "công cụ AI",
                };
                format!("{} chưa hỗ trợ {feature}", engine.label())
            }
            Refusal::Driver(detail) => format!("Lỗi nội bộ của driver: {detail}"),
            Refusal::ConnectTimeout(seconds) => {
                format!("Hết thời gian chờ kết nối ({seconds} giây)")
            }
            Refusal::Disconnected => "Mất kết nối".into(),
            Refusal::CsvLine { line, fault } => {
                let fault = match fault {
                    CsvFault::UnterminatedQuote => "có dấu nháy mở mà không đóng".into(),
                    CsvFault::TextAfterQuote => "còn chữ sau dấu nháy đóng".into(),
                    CsvFault::NotUtf8 => "nội dung không phải UTF-8".into(),
                    CsvFault::TooLong => "dòng dài hơn 16 MiB".into(),
                    CsvFault::NulCharacter => {
                        "có ký tự NUL, PostgreSQL không lưu được".to_string()
                    }
                    CsvFault::FieldCount { expected, found } => {
                        format!("có {found} giá trị trong khi cần {expected}")
                    }
                };
                format!("Dòng {line}: {fault}")
            }
            Refusal::ImportRow { line, message } => format!("Dòng {line}: {message}"),
            Refusal::CsvChanged => "File đã khác lúc xem trước, hãy chọn lại".into(),
            Refusal::NotAFile => "Hãy chọn một file".into(),
            Refusal::BitColumn(column) => {
                format!("Cột {column} kiểu BIT chưa sửa được từ lưới, hãy dùng câu lệnh SQL")
            }
            Refusal::BinaryColumn(column) => {
                format!("Cột {column} là dữ liệu nhị phân, chưa sửa được từ lưới")
            }
            Refusal::InexactKey(column) => format!(
                "Giá trị đang hiện ở cột khoá {column} không chỉ đúng được một dòng, hãy sửa dòng này bằng câu lệnh SQL"
            ),
            Refusal::SessionSettings => "Một thiết lập phiên làm khoá bị đọc khác đi. Hãy đặt lại, tải lại bảng rồi thử lại".into(),
            Refusal::AmbiguousChange(rows) => format!(
                "Một thay đổi đụng {} dòng thay vì đúng 1 dòng, đã hoàn tác toàn bộ",
                self.number(*rows)
            ),
            Refusal::SkippedInsert => {
                "Bảng đã bỏ qua một dòng mới, do quy tắc trùng dữ liệu hoặc do trigger, đã hoàn tác toàn bộ".into()
            }
            Refusal::UndecodedText(column) => format!(
                "Cột {column} có chữ không giải mã được nên không ghi lại đúng được"
            ),
            Refusal::UnsafeFilter => "Bộ lọc WHERE chỉ được là một điều kiện đọc dữ liệu".into(),
            Refusal::OpenTransaction => {
                "Phiên này đang mở một transaction, hãy COMMIT hoặc ROLLBACK trước khi lưu".into()
            }
            Refusal::FailedTransaction => {
                "Transaction đã lỗi, hãy ROLLBACK trước khi chạy tiếp".into()
            }
            Refusal::TransactionLost(writes) => format!(
                "Transaction chứa {} câu ghi chưa commit không còn mở, hãy kiểm tra dữ liệu rồi ROLLBACK để chạy tiếp",
                self.number(u64::from(*writes))
            ),
            Refusal::CommitUnknown => {
                "Không rõ commit có thành công. Kiểm tra dữ liệu rồi ROLLBACK để chạy tiếp".into()
            }
            Refusal::ImplicitCommit(writes) => format!(
                "Câu này sẽ tự commit {} câu ghi đang chờ, hãy COMMIT hoặc ROLLBACK trước",
                self.number(u64::from(*writes))
            ),
            Refusal::SettingKeptOff(name) => format!(
                "{name} luôn tắt: nếu bật, các thay đổi đang chờ có thể bị tự commit"
            ),
            Refusal::BinaryExport(column) => {
                format!("Cột {column} là dữ liệu nhị phân, không xuất thành SQL INSERT được")
            }
            Refusal::DuplicateScriptName(name) => format!("Đã có script tên {name}"),
            Refusal::EmptyScriptName => "Tên script không được để trống".into(),
            Refusal::UnknownScript => "Script không còn tồn tại".into(),
            Refusal::Certificate { host, fault } => format!(
                "Từ chối chứng chỉ của {host}: {}",
                self.certificate_fault(fault)
            ),
            Refusal::CertificateFile { path, reason } => {
                format!("Không dùng được file chứng chỉ {path}: {reason}")
            }
            Refusal::MissingRootCertificate => "verify-ca cần file chứng chỉ CA".into(),
            Refusal::KeyringUnreachable(reason) => {
                format!("Không truy cập được keyring của hệ điều hành: {reason}")
            }
            Refusal::SshTunnel { detail, command } => {
                let failed = format!("SSH tunnel lỗi: {detail}");
                match command {
                    Some(command) => {
                        format!("{failed}\nChạy lệnh này một lần trong terminal: {command}")
                    }
                    None => failed,
                }
            }
            Refusal::SshTarget { target, detail } => {
                format!("SSH chạy được nhưng máy SSH không tới được {target}: {detail}")
            }
            Refusal::SshSettings(fault) => ssh_fault(*fault).into(),
            Refusal::NewerFile(path) => {
                format!("{path} do bản Raica mới hơn ghi, được giữ nguyên")
            }
            Refusal::ClientCopy => {
                "COPY qua STDIN/STDOUT chưa được hỗ trợ, hãy chạy SELECT rồi xuất CSV".into()
            }
            Refusal::ReadTooSlow(seconds) => {
                format!("Câu lệnh chạy quá {seconds} giây nên đã bị dừng")
            }
            Refusal::NotExportable => {
                "Chỉ câu chỉ đọc mới chạy lại được để xuất tất cả dòng".into()
            }
            Refusal::NeedsSafeRun => "Câu ghi này phải đi qua Safe run".into(),
            Refusal::ImportRunning => {
                "Đang nhập file, hãy đợi xong hoặc bấm dừng rồi mới commit".into()
            }
            Refusal::OwnTransaction => {
                "Safe run tự mở transaction, hãy bỏ BEGIN, COMMIT và ROLLBACK hoặc chuyển sang Commit thủ công"
                    .into()
            }
            Refusal::MixedRollback => {
                "Hãy chạy câu không rollback được tách riêng khỏi các câu ghi khác".into()
            }
            Refusal::NotTransactional(table) => format!(
                "Bảng {table} không hỗ trợ transaction, ghi vào đó không hoàn tác được"
            ),
            Refusal::LostBeforeCommit => {
                "Mất kết nối trước khi COMMIT, chưa có gì được ghi".into()
            }
            Refusal::TransactionEnded => {
                "Một câu lệnh đã tự kết thúc transaction, hãy kiểm tra dữ liệu đã lưu".into()
            }
            Refusal::Undo(reason) => {
                format!("Không hoàn tác được: {}", self.no_undo(reason))
            }
            Refusal::AmbiguousParameter(name) => format!(
                "Raica không biết chắc :{name} có nằm ngoài chuỗi và comment hay không. Viết dấu nháy trong chuỗi thành '' và tránh đặt \\ ngay trước dấu nháy."
            ),
            Refusal::NulParameter(name) => {
                format!("Giá trị của :{name} có ký tự NUL, kiểu chữ của PostgreSQL không lưu được")
            }
            Refusal::SessionChanged => {
                "Phiên đã kết thúc hoặc đã chuyển sang câu khác, hãy làm mới và xem lại".into()
            }
            Refusal::OwnSession => "Đây là phiên Raica dùng để hiện danh sách này".into(),
        }
    }

    fn no_undo(&self, reason: &NoUndo) -> String {
        match reason {
            NoUndo::Unsupported => "engine này chưa hỗ trợ hoàn tác".into(),
            NoUndo::Import => "không hoàn tác được các dòng nhập từ file".into(),
            NoUndo::Script => "chỉ hoàn tác được khi chạy đúng một câu".into(),
            NoUndo::Statement => {
                "chỉ hoàn tác được UPDATE hoặc DELETE đơn giản trên một bảng".into()
            }
            NoUndo::Subquery => "câu lệnh có truy vấn con".into(),
            NoUndo::Function(name) => {
                format!("Raica không chắc {name}() trả lại cùng kết quả khi gọi lần nữa")
            }
            NoUndo::NotATable => "đích không phải bảng thường".into(),
            NoUndo::Partitioned => "bảng được phân vùng".into(),
            NoUndo::Inherited => "bảng có kế thừa".into(),
            NoUndo::Temporary => "bảng tạm".into(),
            NoUndo::Rewritten => "bảng có row level security hoặc rule".into(),
            NoUndo::NoPrimaryKey => "bảng không có khoá chính".into(),
            NoUndo::KeyChanged(column) => format!("câu lệnh đổi cột khoá chính {column}"),
            NoUndo::NewKey => "máy chủ không cho biết khoá của dòng mới".into(),
            NoUndo::NullKey => "có dòng mang NULL trong khoá chính".into(),
            NoUndo::Trigger(name) => format!("bảng có trigger {name}"),
            NoUndo::Cascade(name) => format!("khoá ngoại {name} xoá hoặc sửa dây chuyền"),
            NoUndo::Replacing => "bảng tự thay dòng khi trùng khoá (ON CONFLICT REPLACE)".into(),
            NoUndo::Generated(column) => format!("cột {column} là cột sinh tự động"),
            NoUndo::Identity(column) => format!("cột {column} là cột identity"),
            NoUndo::ColumnType { column, type_name } => {
                format!("cột {column} kiểu {type_name}, có thể không ghi lại được chính xác")
            }
            NoUndo::TypedJson(column) => {
                format!("cột {column} có giá trị JSON sẽ mất kiểu khi ghi lại")
            }
            NoUndo::Hidden => {
                "tài khoản không liệt kê được hết trigger và khoá ngoại của bảng này".into()
            }
            NoUndo::TooManyRows(limit) => {
                format!("đụng hơn {} dòng", self.number(*limit))
            }
            NoUndo::TooLarge => "dữ liệu cũ quá lớn để giữ lại".into(),
            NoUndo::NoRows => "không dòng nào khớp".into(),
            NoUndo::Unchanged => "câu lệnh không làm giá trị nào khác đi".into(),
            NoUndo::Mismatch => "dòng đọc trước đó không khớp với dòng câu lệnh đã đổi".into(),
            NoUndo::SideEffects => "câu lệnh còn ghi vào chỗ khác".into(),
            NoUndo::Uncounted => "máy chủ không cho biết bảng nào đã bị ghi".into(),
            NoUndo::Missing => "không tìm thấy bảng ở đây".into(),
            NoUndo::Unreadable(detail) => format!("không đọc được dữ liệu cũ: {detail}"),
            NoUndo::OtherServer => {
                "đây không phải máy chủ hoặc database mà câu lệnh đã chạy".into()
            }
            NoUndo::TableChanged => "bảng đã đổi cấu trúc từ lúc chạy câu lệnh".into(),
            NoUndo::SessionSettings => {
                "một thiết lập phiên làm chữ gửi lên máy chủ bị hiểu khác đi".into()
            }
            NoUndo::ReadBack(row) => {
                format!("dòng {row} ghi lại sẽ không đọc ra đúng như cũ")
            }
        }
    }

    fn settings_title(&self) -> &'static str {
        "Thiết lập"
    }

    fn settings_hint(&self) -> &'static str {
        "Thiết lập (Ctrl+,)"
    }

    fn font(&self) -> &'static str {
        "Phông chữ"
    }

    fn font_default(&self) -> &'static str {
        "Mặc định"
    }

    fn text_size(&self) -> &'static str {
        "Cỡ chữ"
    }

    fn accent_colour(&self) -> &'static str {
        "Màu nhấn"
    }

    fn density(&self) -> &'static str {
        "Mật độ"
    }

    fn corners(&self) -> &'static str {
        "Bo góc"
    }

    fn tree_side(&self) -> &'static str {
        "Vị trí"
    }

    fn row_counts(&self) -> &'static str {
        "Hiện số dòng ước lượng"
    }

    fn line_spacing(&self) -> &'static str {
        "Giãn dòng"
    }

    fn tab_width(&self) -> &'static str {
        "Độ rộng tab"
    }

    fn keyword_case(&self) -> &'static str {
        "Từ khoá khi định dạng"
    }

    fn wrap_lines(&self) -> &'static str {
        "Tự xuống dòng"
    }

    fn line_numbers(&self) -> &'static str {
        "Hiện số dòng"
    }

    fn suggest_while_typing(&self) -> &'static str {
        "Gợi ý khi gõ"
    }

    fn row_density(&self) -> &'static str {
        "Mật độ dòng"
    }

    fn grid_lines(&self) -> &'static str {
        "Đường kẻ"
    }

    fn striped_rows(&self) -> &'static str {
        "Kẻ sọc dòng"
    }

    fn null_text(&self) -> &'static str {
        "Chữ hiện cho NULL"
    }

    fn rows_per_load(&self) -> &'static str {
        "Số dòng mỗi lần nạp"
    }

    fn show_status_bar(&self) -> &'static str {
        "Hiện thanh trạng thái"
    }

    fn status_bar_note(&self) -> &'static str {
        "Còn giao dịch đang mở thì vẫn hiện."
    }

    fn reopen_tabs(&self) -> &'static str {
        "Mở lại tab lần trước"
    }

    fn restore_section(&self) -> &'static str {
        "Khôi phục mặc định"
    }

    fn restore_all(&self) -> &'static str {
        "Khôi phục tất cả"
    }

    fn settings_sections(&self) -> [&'static str; 5] {
        [
            "Giao diện",
            "Cây đối tượng",
            "Trình soạn SQL",
            "Lưới dữ liệu",
            "Cửa sổ",
        ]
    }

    fn densities(&self) -> [&'static str; 2] {
        ["Gọn", "Thoáng"]
    }

    fn tree_sides(&self) -> [&'static str; 2] {
        ["Trái", "Phải"]
    }

    fn line_spacings(&self) -> [&'static str; 3] {
        ["Sát", "Vừa", "Thoáng"]
    }

    fn keyword_cases(&self) -> [&'static str; 3] {
        ["HOA", "thường", "Giữ nguyên"]
    }

    fn grid_fonts(&self) -> [&'static str; 2] {
        ["Giao diện", "Code"]
    }

    fn grid_line_choices(&self) -> [&'static str; 3] {
        ["Cả hai", "Chỉ ngang", "Không"]
    }

    fn formatted_value_note(&self) -> &'static str {
        "Bỏ chọn Định dạng JSON để sửa."
    }

    fn cancel(&self) -> &'static str {
        "Huỷ"
    }

    fn close(&self) -> &'static str {
        "Đóng"
    }

    fn save(&self) -> &'static str {
        "Lưu"
    }

    fn cancelled(&self) -> &'static str {
        "Đã huỷ"
    }

    fn loading(&self) -> &'static str {
        "Đang tải…"
    }

    fn retry(&self) -> &'static str {
        "Thử lại"
    }

    fn connecting(&self) -> &'static str {
        "Đang nối…"
    }

    fn read_only_tag(&self) -> &'static str {
        "chỉ đọc"
    }

    fn new_connection(&self) -> &'static str {
        "Kết nối mới"
    }

    fn new_sql_tab(&self) -> &'static str {
        "Tab SQL mới"
    }

    fn new_query_tab(&self) -> &'static str {
        "Tab truy vấn mới"
    }

    fn cut(&self) -> &'static str {
        "Cắt"
    }

    fn copy(&self) -> &'static str {
        "Chép"
    }

    fn paste(&self) -> &'static str {
        "Dán"
    }

    fn select_all(&self) -> &'static str {
        "Chọn tất cả"
    }

    fn language(&self) -> &'static str {
        "Ngôn ngữ"
    }

    fn restore_failed(&self, error: &Error) -> String {
        format!("Không mở lại được tab cũ: {}", self.error(error))
    }

    fn close_dirty_tab_title(&self) -> &'static str {
        "Đóng tab còn thay đổi chưa lưu?"
    }

    fn close_dirty_tab_message(&self, rows: u64) -> String {
        format!("{} thay đổi sẽ bị bỏ.", self.rows(rows))
    }

    fn close_and_discard(&self) -> &'static str {
        "Đóng, bỏ thay đổi"
    }

    fn delete_connection_title(&self) -> &'static str {
        "Xoá kết nối?"
    }

    fn delete_connection_message(&self, name: &str) -> String {
        format!("Hồ sơ \"{name}\" và mật khẩu đã lưu sẽ bị xoá. Database không bị đụng tới.")
    }

    fn delete(&self) -> &'static str {
        "Xoá"
    }

    fn delete_connection_closes(&self, tabs: u64, rows: u64, scripts: u64) -> String {
        let mut effects = Vec::new();
        if tabs > 0 {
            effects.push(format!("đóng {}", self.counted(tabs, "tab")));
        }
        if rows > 0 {
            effects.push(format!(
                "bỏ {} chưa lưu",
                self.counted(rows, "dòng thay đổi")
            ));
        }
        if scripts > 0 {
            effects.push(format!(
                "xoá {}",
                self.counted(scripts, "script SQL đã lưu")
            ));
        }
        format!("Việc này cũng {}.", effects.join(", "))
    }

    fn quit_title(&self) -> &'static str {
        "Thoát khi còn thay đổi chưa lưu?"
    }

    fn quit_message(&self, rows: u64, tabs: u64) -> String {
        format!(
            "Còn {} chưa lưu trong {}. Thoát là mất.",
            self.counted(rows, "dòng thay đổi"),
            self.counted(tabs, "tab")
        )
    }

    fn discard_and_quit(&self) -> &'static str {
        "Bỏ thay đổi và thoát"
    }

    fn statement_history(&self) -> &'static str {
        "Lịch sử câu lệnh"
    }

    fn no_connection_selected(&self) -> &'static str {
        "Chưa chọn kết nối"
    }

    fn connected(&self) -> &'static str {
        "Đã nối"
    }

    fn not_connected(&self) -> &'static str {
        "Chưa nối"
    }

    fn filter_objects(&self) -> &'static str {
        "Lọc đối tượng"
    }

    fn no_connections(&self) -> &'static str {
        "Chưa có kết nối"
    }

    fn connect(&self) -> &'static str {
        "Kết nối"
    }

    fn disconnect(&self) -> &'static str {
        "Ngắt kết nối"
    }

    fn edit_connection_item(&self) -> &'static str {
        "Sửa kết nối…"
    }

    fn delete_connection_item(&self) -> &'static str {
        "Xoá kết nối…"
    }

    fn copy_name(&self) -> &'static str {
        "Chép tên"
    }

    fn open_data(&self) -> &'static str {
        "Mở dữ liệu"
    }

    fn run_hint(&self) -> &'static str {
        "Ctrl+Enter: câu tại con trỏ hoặc đoạn bôi đen"
    }

    fn run_script_hint(&self) -> &'static str {
        "Alt+X: chạy tất cả câu lệnh"
    }

    fn running(&self) -> &'static str {
        "Đang chạy…"
    }

    fn previous_still_running(&self) -> &'static str {
        "Đang chạy câu trước, bấm Esc để huỷ"
    }

    fn format_refused(&self) -> &'static str {
        "Chưa định dạng: kết quả sẽ không giữ nguyên được mọi thành phần của câu lệnh"
    }

    fn nothing_to_run(&self) -> &'static str {
        "Không có câu lệnh nào để chạy"
    }

    fn only_reads_load_more(&self) -> &'static str {
        "Chỉ tải thêm được cho câu đọc dữ liệu"
    }

    fn rows_affected(&self, rows: u64) -> String {
        format!("Xong: {} bị ảnh hưởng", self.rows(rows))
    }

    fn rows(&self, rows: u64) -> String {
        self.counted(rows, "dòng")
    }

    fn export_csv(&self) -> &'static str {
        "Xuất CSV"
    }

    fn export_json(&self) -> &'static str {
        "Xuất JSON"
    }

    fn export_markdown(&self) -> &'static str {
        "Xuất Markdown"
    }

    fn result_file_stem(&self) -> &'static str {
        "ket-qua"
    }

    fn completion_table(&self) -> &'static str {
        "bảng"
    }

    fn where_placeholder(&self) -> &'static str {
        "Ví dụ: status = 'paid'  (Enter để lọc)"
    }

    fn json_filter_placeholder(&self) -> &'static str {
        "Lọc JSON, ví dụ {\"status\": \"paid\"}  (Enter để lọc)"
    }

    fn data(&self) -> &'static str {
        "Dữ liệu"
    }

    fn refresh(&self) -> &'static str {
        "Làm mới"
    }

    fn add_row(&self) -> &'static str {
        "Thêm dòng"
    }

    fn delete_row(&self) -> &'static str {
        "Xoá dòng"
    }

    fn discard_changes(&self) -> &'static str {
        "Bỏ thay đổi"
    }

    fn order(&self) -> &'static str {
        "Sắp xếp"
    }

    fn value_panel(&self) -> &'static str {
        "Bảng giá trị"
    }

    fn script(&self) -> &'static str {
        "Lệnh SQL"
    }

    fn view_sql(&self) -> &'static str {
        "Xem SQL"
    }

    fn save_count(&self, pending: u64) -> String {
        format!("Lưu ({})", self.number(pending))
    }

    fn discard_title(&self) -> &'static str {
        "Bỏ thay đổi chưa lưu?"
    }

    fn discard_message(&self, rows: u64) -> String {
        format!("Bảng đang có {} thay đổi chưa lưu.", self.rows(rows))
    }

    fn save_connection_lost(&self, detail: &str) -> String {
        format!("Mất kết nối khi lưu, hãy Làm mới để kiểm tra dữ liệu: {detail}")
    }

    fn save_rejected(&self, detail: &str) -> String {
        format!("Không lưu được, chưa có gì được ghi: {detail}")
    }

    fn no_changes(&self) -> &'static str {
        "Chưa có thay đổi nào"
    }

    fn still_saving(&self) -> &'static str {
        "Đang lưu, chờ lưu xong"
    }

    fn cut_title(&self) -> &'static str {
        "Câu lệnh bị cắt ở dòng trống"
    }

    fn cut_message(&self, word: &str) -> String {
        format!(
            "Dòng trống kết thúc câu lệnh. Khối bắt đầu bằng {word} sẽ không nằm trong câu này."
        )
    }

    fn run_cut(&self) -> &'static str {
        "Chạy không có phần đó"
    }

    fn save_and_disconnect(&self) -> &'static str {
        "Lưu và ngắt kết nối"
    }

    fn sql_preview_title(&self) -> &'static str {
        "SQL sẽ chạy khi lưu"
    }

    fn rows_saved(&self, rows: u64) -> String {
        format!("Đã lưu {}", self.rows(rows))
    }

    fn lock(&self, lock: &Lock) -> String {
        match lock {
            Lock::GridResult => "Kết quả chỉ để xem".into(),
            Lock::QueryResult => "Kết quả truy vấn chỉ để xem, mở bảng để sửa".into(),
            Lock::ReadOnlyConnection => self.error(&Error::ReadOnly),
            Lock::View => "View chỉ để xem, không sửa được".into(),
            Lock::NoPrimaryKey => {
                "Bảng không có khoá chính nên không sửa hay xoá được, chỉ xem và thêm dòng".into()
            }
            Lock::BinaryKey => {
                "Khoá chính là dữ liệu nhị phân nên không sửa hay xoá được từ lưới".into()
            }
            Lock::BinaryColumn(column) => format!(
                "Cột {column} chứa dữ liệu nhị phân nên không sửa được từ lưới, hãy dùng câu lệnh SQL"
            ),
            Lock::BitColumn(column) => format!(
                "Cột {column} có kiểu BIT nên không sửa được từ lưới, hãy dùng câu lệnh SQL"
            ),
            Lock::BinaryValue => "Không sửa được dữ liệu nhị phân".into(),
            Lock::Engine => "Engine này chưa sửa được dòng trên lưới".into(),
            Lock::Busy => "Chờ lưu hoặc tải xong rồi sửa".into(),
        }
    }

    fn select_first(&self) -> &'static str {
        "Chọn một ô hoặc dòng trước"
    }

    fn default_value(&self) -> &'static str {
        "mặc định"
    }

    fn bytes(&self, length: u64) -> String {
        format!("[{}]", self.counted(length, "byte"))
    }

    fn copy_row(&self) -> &'static str {
        "Chép dòng"
    }

    fn edit_cell(&self) -> &'static str {
        "Sửa ô"
    }

    fn set_null(&self) -> &'static str {
        "Đặt NULL"
    }

    fn revert_row(&self) -> &'static str {
        "Bỏ thay đổi của dòng"
    }

    fn filter_by_value(&self) -> &'static str {
        "Lọc theo giá trị này"
    }

    fn view_value(&self) -> &'static str {
        "Xem giá trị…"
    }

    fn value_is_null(&self) -> &'static str {
        "Giá trị đang là NULL, không gõ gì thì vẫn là NULL"
    }

    fn apply(&self) -> &'static str {
        "Áp dụng"
    }

    fn column(&self) -> &'static str {
        "Cột"
    }

    fn column_type(&self) -> &'static str {
        "Kiểu"
    }

    fn primary_key(&self) -> &'static str {
        "Khoá chính"
    }

    fn nullable(&self) -> &'static str {
        "Cho phép NULL"
    }

    fn column_default(&self) -> &'static str {
        "Mặc định"
    }

    fn yes(&self) -> &'static str {
        "có"
    }

    fn references(&self) -> &'static str {
        "Tham chiếu tới"
    }

    fn referenced_columns(&self) -> &'static str {
        "Cột tham chiếu"
    }

    fn no_ddl(&self) -> &'static str {
        "Database này không trả về DDL"
    }

    fn history_filter(&self) -> &'static str {
        "Lọc theo nội dung SQL"
    }

    fn no_history(&self) -> &'static str {
        "Chưa có câu lệnh nào"
    }

    fn deleted_connection(&self) -> &'static str {
        "kết nối đã xoá"
    }

    fn history_cancelled(&self) -> &'static str {
        "đã huỷ"
    }

    fn history_rolled_back(&self) -> &'static str {
        "đã rollback"
    }

    fn history_failed(&self) -> &'static str {
        "lỗi"
    }

    fn copy_sql(&self) -> &'static str {
        "Chép SQL"
    }

    fn more_statements(&self, count: u64) -> String {
        format!("… và {} nữa", self.counted(count, "câu"))
    }

    fn more_messages(&self, count: u64) -> String {
        format!("… và {} thông báo nữa không được giữ", self.number(count))
    }

    fn parameters_title(&self) -> &'static str {
        "Giá trị tham số"
    }

    fn parameter_text(&self) -> &'static str {
        "Chữ"
    }

    fn parameter_raw(&self) -> &'static str {
        "Nguyên văn"
    }

    fn parameters_run(&self) -> &'static str {
        "Chạy"
    }

    fn parameters_explain(&self) -> &'static str {
        "Xem plan"
    }

    fn destructive_title(&self) -> &'static str {
        "Câu lệnh phá huỷ dữ liệu"
    }

    fn destructive_prod_title(&self) -> &'static str {
        "Phá huỷ dữ liệu trên PROD?"
    }

    fn write_prod_title(&self) -> &'static str {
        "Chạy câu lệnh ghi trên PROD?"
    }

    fn writes_to_prod(&self, statements: u64) -> String {
        format!(
            "{} sẽ ghi vào database prod.",
            self.counted(statements, "câu")
        )
    }

    fn hazard(&self, hazard: &Hazard) -> String {
        match hazard {
            Hazard::DeleteAllRows(table) => {
                format!("DELETE không có WHERE, xoá toàn bộ dòng của {table}")
            }
            Hazard::UpdateAllRows(table) => {
                format!("UPDATE không có WHERE, sửa toàn bộ dòng của {table}")
            }
            Hazard::Truncate(table) => format!("TRUNCATE xoá toàn bộ dòng của {table}"),
            Hazard::Drop { kind, name } => format!("DROP {kind} xoá hẳn {name}"),
            Hazard::AlterDrop(table) => {
                format!("ALTER TABLE có DROP, làm mất dữ liệu của {table}")
            }
            Hazard::Other => "Có lệnh xoá hoặc ghi đè dữ liệu không giới hạn".into(),
        }
    }

    fn action(&self, action: Action<'_>) -> String {
        match action {
            Action::DeleteAll(table) => format!("Xoá toàn bộ {table}"),
            Action::UpdateAll(table) => format!("Sửa toàn bộ {table}"),
            Action::Drop(name) => format!("Xoá hẳn {name}"),
            Action::AlterStructure(table) => format!("Sửa cấu trúc {table}"),
            Action::Unnamed => "Chạy câu phá huỷ".into(),
        }
    }

    fn write_to_prod(&self) -> &'static str {
        "Ghi lên prod"
    }

    fn run_destructive(&self, statements: u64) -> String {
        format!("Chạy {} câu phá huỷ", self.number(statements))
    }

    fn exported(&self, rows: u64, path: &str) -> String {
        format!("Đã xuất {} ra {path}", self.rows(rows))
    }

    fn export_failed(&self, path: &str, reason: &str) -> String {
        format!("Không ghi được {path}: {reason}")
    }

    fn folder(&self, folder: Folder) -> &'static str {
        match folder {
            Folder::Downloads => "Tải xuống",
            Folder::Documents => "Tài liệu",
            Folder::Desktop => "Màn hình nền",
            Folder::Home => "Thư mục nhà",
        }
    }

    fn export_partial(&self, rows: u64) -> String {
        format!("Chỉ xuất {} đang tải, còn dòng chưa tải", self.rows(rows))
    }

    fn export_all(&self, rows: u64) -> String {
        format!("Xuất {}", self.rows(rows))
    }

    fn export_title(&self, format: &str) -> String {
        format!("Xuất ra file {format}")
    }

    fn choose_folder(&self) -> &'static str {
        "Chọn thư mục…"
    }

    fn save_file(&self) -> &'static str {
        "Lưu file"
    }

    fn overwrite(&self) -> &'static str {
        "Ghi đè"
    }

    fn file_exists(&self) -> &'static str {
        "Tệp này đã tồn tại. Lưu sẽ ghi đè lên nó."
    }

    fn export_unsaved(&self, count: u64) -> String {
        format!("Không gồm {} thay đổi chưa lưu", self.number(count))
    }

    fn no_folder_picker(&self) -> &'static str {
        "Hệ thống không có hộp chọn thư mục, hãy bấm thư mục bên cạnh hoặc sửa đường dẫn"
    }

    fn edit_connection_title(&self) -> &'static str {
        "Sửa kết nối"
    }

    fn name_placeholder(&self) -> &'static str {
        "Để trống sẽ lấy host/database"
    }

    fn default_port_placeholder(&self) -> &'static str {
        "mặc định"
    }

    fn database_placeholder(&self) -> &'static str {
        "tên database"
    }

    fn sqlite_path_placeholder(&self) -> &'static str {
        "/đường/dẫn/tới/file.db"
    }

    fn ask_every_time(&self) -> &'static str {
        "Hỏi mỗi lần nối"
    }

    fn password_not_saved(&self) -> &'static str {
        "Không lưu, sẽ hỏi khi nối"
    }

    fn password_home(&self, home: PasswordHome) -> &'static str {
        match home {
            PasswordHome::Keyring => "Lưu trong keyring của hệ điều hành",
            PasswordHome::File => "Không có keyring, lưu trong file riêng",
            PasswordHome::Unreachable => "Keyring không truy cập được, chưa lưu được",
        }
    }

    fn environment_placeholder(&self) -> &'static str {
        "Chọn một loại"
    }

    fn local_remote_title(&self) -> &'static str {
        "Không phải máy này"
    }

    fn local_remote_message(&self, host: &str) -> String {
        format!(
            "{host} là máy khác. Nếu để Local thì ghi vào đó sẽ không có cảnh báo hay bảo vệ nào."
        )
    }

    fn keep_local(&self) -> &'static str {
        "Vẫn để Local"
    }

    fn review_title(&self) -> &'static str {
        "Xem lại các kết nối Local"
    }

    fn review_message(&self) -> &'static str {
        "Các kết nối này trỏ tới máy khác nhưng đang đặt Local, nên ghi vào đó không được bảo vệ."
    }

    fn review_keep(&self) -> &'static str {
        "Giữ nguyên"
    }

    fn password_asked_every_time(&self) -> &'static str {
        "Kết nối này không lưu mật khẩu"
    }

    fn stored_password_unreadable(&self, detail: &str) -> String {
        format!("Không đọc được mật khẩu đã lưu: {detail}")
    }

    fn testing_connection(&self) -> &'static str {
        "Đang kiểm tra kết nối…"
    }

    fn connection_succeeded(&self) -> &'static str {
        "Kết nối thành công"
    }

    fn saving(&self) -> &'static str {
        "Đang lưu…"
    }

    fn no_file_picker(&self) -> &'static str {
        "Hệ thống không có hộp chọn file, hãy gõ đường dẫn"
    }

    fn database_kind(&self) -> &'static str {
        "Loại database"
    }

    fn connection_name(&self) -> &'static str {
        "Tên kết nối"
    }

    fn password(&self) -> &'static str {
        "Mật khẩu"
    }

    fn database_file(&self) -> &'static str {
        "File database"
    }

    fn choose_file(&self) -> &'static str {
        "Chọn file…"
    }

    fn environment(&self) -> &'static str {
        "Loại kết nối"
    }

    fn read_only_by_text(&self) -> &'static str {
        "Server không tự chặn ghi được. Hãy dùng tài khoản không có quyền ghi."
    }
    fn read_only_option(&self) -> &'static str {
        "Chỉ đọc (chặn mọi câu lệnh ghi ở mức phiên)"
    }

    fn read_only_option_by_text(&self) -> &'static str {
        "Chỉ đọc (Raica kiểm từng câu và từ chối câu ghi)"
    }

    fn test_connection(&self) -> &'static str {
        "Kiểm tra kết nối"
    }

    fn cancel_test(&self) -> &'static str {
        "Huỷ kiểm tra"
    }

    fn finish(&self) -> &'static str {
        "Hoàn tất"
    }

    fn main_tab(&self) -> &'static str {
        "Chính"
    }

    fn driver_properties(&self) -> &'static str {
        "Thuộc tính driver"
    }

    fn use_tunnel(&self) -> &'static str {
        "Kết nối qua SSH tunnel"
    }

    fn ssh_user(&self) -> &'static str {
        "User SSH"
    }

    fn ssh_key(&self) -> &'static str {
        "File khoá"
    }

    fn ssh_default(&self) -> &'static str {
        "theo ~/.ssh/config"
    }

    fn ssh_note(&self) -> &'static str {
        "Raica chạy lệnh ssh của hệ thống nên dùng được ~/.ssh/config, ssh-agent và jump host. Không bao giờ hỏi mật khẩu hay passphrase. Host và port ở trang Chính là địa chỉ nhìn từ máy SSH."
    }

    fn through_ssh(&self, host: &str) -> String {
        format!("Qua SSH {host}: host và port là địa chỉ nhìn từ máy đó")
    }

    fn tunnelled_local_message(&self, ssh_host: &str) -> String {
        format!(
            "Kết nối đi qua SSH tới {ssh_host} nên không phải máy này. Nếu để Local thì ghi vào đó sẽ không có cảnh báo hay bảo vệ nào."
        )
    }

    fn test_tunnel(&self) -> &'static str {
        "Thử tunnel"
    }

    fn testing_tunnel(&self) -> &'static str {
        "Đang mở tunnel…"
    }

    fn tunnel_succeeded(&self) -> &'static str {
        "Tunnel chạy được, cổng database có trả lời"
    }

    fn tunnel_failed_title(&self) -> &'static str {
        "SSH tunnel bị lỗi"
    }

    fn copy_command(&self) -> &'static str {
        "Chép lệnh"
    }

    fn environment_name(&self, environment: Environment) -> &'static str {
        match environment {
            Environment::Local => "Máy cục bộ",
            Environment::Dev => "Phát triển",
            Environment::Staging => "Staging",
            Environment::Prod => "Production",
        }
    }

    fn auto_commit(&self) -> &'static str {
        "Tự commit"
    }

    fn manual_commit(&self) -> &'static str {
        "Commit thủ công"
    }

    fn back(&self) -> &'static str {
        "Lùi (Alt+Left)"
    }

    fn forward(&self) -> &'static str {
        "Tiến (Alt+Right)"
    }

    fn clear_filter(&self) -> &'static str {
        "Bỏ lọc và sắp xếp"
    }

    fn remove_filter(&self) -> &'static str {
        "Bỏ lọc"
    }

    fn columns_folder(&self) -> &'static str {
        "Cột"
    }

    fn keys_folder(&self) -> &'static str {
        "Khoá"
    }

    fn foreign_keys_folder(&self) -> &'static str {
        "Khoá ngoại"
    }

    fn indexes_folder(&self) -> &'static str {
        "Index"
    }

    fn databases_folder(&self) -> &'static str {
        "Database"
    }

    fn schemas_folder(&self) -> &'static str {
        "Schema"
    }

    fn tables_folder(&self) -> &'static str {
        "Bảng"
    }

    fn views_folder(&self) -> &'static str {
        "View"
    }

    fn materialized_folder(&self) -> &'static str {
        "Materialized view"
    }

    fn commit_hint(&self) -> &'static str {
        "Commit transaction đang mở"
    }

    fn rollback_hint(&self) -> &'static str {
        "Rollback transaction đang mở"
    }

    fn copied(&self) -> &'static str {
        "Đã chép"
    }

    fn copy_as(&self) -> &'static str {
        "Chép dạng"
    }

    fn copy_full_name(&self) -> &'static str {
        "Chép tên đầy đủ"
    }

    fn definition(&self) -> &'static str {
        "Định nghĩa"
    }

    fn duplicate_row(&self) -> &'static str {
        "Nhân bản dòng"
    }

    fn estimated_rows(&self) -> &'static str {
        "Số dòng ước tính"
    }

    fn export_data(&self) -> &'static str {
        "Xuất"
    }

    fn filter_history(&self) -> &'static str {
        "Lịch sử bộ lọc"
    }

    fn first_row(&self) -> &'static str {
        "Dòng đầu"
    }

    fn next_page(&self) -> &'static str {
        "Nạp trang tiếp"
    }

    fn last_row(&self) -> &'static str {
        "Nạp hết và tới dòng cuối"
    }

    fn last_loaded_row(&self) -> &'static str {
        "Tới dòng cuối đã tải"
    }

    fn generate_sql(&self) -> &'static str {
        "Tạo SQL"
    }

    fn go_to_referenced(&self) -> &'static str {
        "Tới dòng được tham chiếu"
    }

    fn go_to_referenced_new_tab(&self) -> &'static str {
        "Mở dòng được tham chiếu ở tab mới"
    }

    fn referencing_tables(&self) -> &'static str {
        "Bảng tham chiếu tới"
    }

    fn name(&self) -> &'static str {
        "Tên"
    }

    fn new_connection_hint(&self) -> &'static str {
        "Kết nối mới (Ctrl+Shift+N)"
    }

    fn new_sql_hint(&self) -> &'static str {
        "Trình soạn SQL (script gần nhất)"
    }

    fn open_object(&self) -> &'static str {
        "Mở đối tượng"
    }

    fn open_script(&self) -> &'static str {
        "Mở script SQL"
    }

    fn recent_script(&self) -> &'static str {
        "Script SQL gần nhất"
    }

    fn properties(&self) -> &'static str {
        "Thuộc tính"
    }

    fn read_only_on(&self) -> &'static str {
        "Đang chỉ đọc, bấm để cho phép ghi"
    }

    fn read_only_off(&self) -> &'static str {
        "Đang ghi được, bấm để chỉ đọc"
    }

    fn revert_cell(&self) -> &'static str {
        "Trả ô về gốc"
    }

    fn row_count(&self) -> &'static str {
        "Đếm dòng"
    }

    fn run_new_tab_hint(&self) -> &'static str {
        "Ctrl+\\: chạy ra tab kết quả mới"
    }

    fn schema_placeholder(&self) -> &'static str {
        "Schema"
    }

    fn show_all_databases(&self) -> &'static str {
        "Hiện tất cả database"
    }

    fn sort_ascending(&self) -> &'static str {
        "Sắp xếp tăng dần"
    }

    fn sort_descending(&self) -> &'static str {
        "Sắp xếp giảm dần"
    }

    fn sort_none(&self) -> &'static str {
        "Bỏ sắp xếp"
    }

    fn sql_editor(&self) -> &'static str {
        "Trình soạn SQL"
    }

    fn query_console(&self) -> &'static str {
        "Console truy vấn"
    }

    fn table(&self) -> &'static str {
        "Bảng"
    }

    fn transaction_failed(&self) -> &'static str {
        "Transaction bị lỗi, hãy rollback để chạy tiếp"
    }

    fn transaction_open(&self) -> &'static str {
        "Đang mở transaction"
    }

    fn transaction_unknown(&self) -> &'static str {
        "Không rõ commit có thành công, hãy kiểm tra dữ liệu rồi rollback để chạy tiếp"
    }

    fn unique(&self) -> &'static str {
        "Duy nhất"
    }

    fn value(&self) -> &'static str {
        "Giá trị"
    }

    fn view_object(&self) -> &'static str {
        "Xem đối tượng"
    }

    fn rename_table(&self) -> &'static str {
        "Đổi tên…"
    }

    fn truncate_table(&self) -> &'static str {
        "Xoá hết dòng (truncate)…"
    }

    fn drop_table(&self) -> &'static str {
        "Xoá bảng (drop)…"
    }

    fn sessions_and_locks(&self) -> &'static str {
        "Phiên và khoá"
    }

    fn session_columns(&self) -> [&'static str; 9] {
        [
            "Phiên",
            "Người dùng",
            "Database",
            "Máy gọi",
            "Trạng thái",
            "Thời gian",
            "Bị chặn bởi",
            "Đang chặn",
            "Câu lệnh",
        ]
    }

    fn cancel_statement(&self) -> &'static str {
        "Dừng câu lệnh"
    }

    fn terminate_session(&self) -> &'static str {
        "Kết thúc phiên"
    }

    fn session_count(&self, sessions: u64) -> String {
        format!("{} phiên", self.number(sessions))
    }

    fn sessions_blocked(&self, sessions: u64) -> String {
        format!("{} phiên đang chờ khoá", self.number(sessions))
    }

    fn cancel_statement_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String {
        format!(
            "Dừng câu lệnh của phiên {session} (người dùng {user}, database {database}) \
             trên {connection}? Phiên vẫn mở."
        )
    }

    fn terminate_session_message(
        &self,
        session: u64,
        user: &str,
        database: &str,
        connection: &str,
    ) -> String {
        format!(
            "Kết thúc phiên {session} (người dùng {user}, database {database}) trên {connection}? \
             Phiên bị ngắt kết nối và transaction đang mở bị rollback."
        )
    }

    fn cancel_sent(&self, session: u64) -> String {
        format!("Đã yêu cầu server huỷ câu lệnh của phiên {session}")
    }

    fn terminate_sent(&self, session: u64) -> String {
        format!("Đã yêu cầu server kết thúc phiên {session}")
    }

    fn sessions_read_only(&self) -> &'static str {
        "Kết nối này chỉ đọc nên không huỷ được câu lệnh hay kết thúc phiên nào."
    }

    fn sessions_others_hidden(&self, dialect: Dialect) -> &'static str {
        match dialect {
            Dialect::Mysql => {
                "Tài khoản này không có quyền PROCESS nên chỉ thấy phiên của chính nó."
            }
            Dialect::Postgres | Dialect::Sqlite => {
                "Tài khoản này không thuộc pg_read_all_stats nên câu lệnh và trạng thái của người \
                 dùng khác bị ẩn."
            }
            Dialect::Oracle => {
                "Oracle ẩn câu lệnh và trạng thái của người dùng khác với tài khoản này."
            }
            Dialect::Mongo | Dialect::Redis => {
                "Engine này không liệt kê phiên của các kết nối khác."
            }
        }
    }

    fn sessions_blockers_unknown(&self, reason: &str) -> String {
        format!("Không đọc được ai đang chặn ai: {reason}")
    }

    fn sessions_this_list(&self) -> &'static str {
        "(Raica, đang đọc danh sách này)"
    }

    fn lock_holder_without_session(&self) -> &'static str {
        "không có phiên"
    }

    fn sessions_stopped(&self) -> &'static str {
        "Bấm Làm mới để liệt kê các phiên."
    }

    fn caret(&self, line: u64, column: u64, statement: u64, total: u64) -> String {
        format!("Dòng {line}, cột {column} · câu {statement}/{total}")
    }

    fn fetched(&self, rows: u64) -> String {
        format!("đã nạp {}", self.rows(rows))
    }

    fn fetched_more(&self, rows: u64) -> String {
        format!("đã nạp {}, còn nữa", self.rows(rows))
    }

    fn total_rows(&self, rows: u64) -> String {
        format!("Tổng: {}", self.number(rows))
    }

    fn result_title(&self, index: u64) -> String {
        format!("Kết quả {index}")
    }

    fn uncommitted(&self, writes: u64) -> String {
        format!("{} câu ghi chưa commit", self.number(writes))
    }

    fn uncommitted_lost(&self, writes: u64) -> String {
        format!(
            "Transaction đang mở có {} câu ghi chưa commit, sẽ bị rollback.",
            self.number(writes)
        )
    }

    fn transaction_lost(&self, writes: u64) -> String {
        format!(
            "Transaction chứa {} câu ghi chưa commit không còn mở. Kiểm tra dữ liệu rồi rollback.",
            self.number(writes)
        )
    }

    fn save_guarded_title(&self, environment: &str) -> String {
        format!("Lưu thay đổi lên {environment}?")
    }

    fn save_guarded_message(&self, rows: u64, table: &str) -> String {
        format!("Sẽ ghi {} thay đổi dòng vào {table}.", self.number(rows))
    }

    fn stop(&self) -> &'static str {
        "Dừng"
    }

    fn safe_run(&self) -> &'static str {
        "Safe run"
    }

    fn safe_run_title(&self, environment: &str) -> String {
        format!("Safe run trên {environment}: chưa có gì được commit")
    }

    fn rows_changed(&self, table: &str, effect: RowEffect, rows: u64) -> String {
        let verb = match effect {
            RowEffect::Inserted => "thêm",
            RowEffect::Updated => "sửa",
            RowEffect::Deleted => "xoá",
            RowEffect::Touched => "đụng",
        };
        let table = if table.is_empty() {
            "Không rõ bảng"
        } else {
            table
        };
        format!("{table}: {verb} {}", self.rows(rows))
    }

    fn no_rows_changed(&self) -> &'static str {
        "Không dòng nào thay đổi"
    }

    fn counts_not_reported(&self) -> &'static str {
        "Server không cho biết số dòng theo từng bảng"
    }

    fn uncounted(&self, uncounted: &Uncounted) -> String {
        match uncounted {
            Uncounted::ForeignKey {
                table,
                parent,
                rule,
            } => format!("Không đếm được: {table} còn bị đổi theo {rule} từ {parent}"),
            Uncounted::Trigger { name, table } => {
                format!("Không đếm được: trigger {name} trên {table} có thể ghi thêm dòng")
            }
            Uncounted::NotARowCount => {
                "Không đếm được số dòng của câu lệnh trả về kết quả riêng, như RETURNING, \
                 EXPLAIN ANALYZE, TRACE hoặc câu ghi nằm trong truy vấn"
                    .into()
            }
            Uncounted::StatisticsOff => {
                "Server đang tắt track_counts, không đếm được số dòng theo bảng".into()
            }
        }
    }

    fn sessions_waiting(&self, sessions: u64) -> String {
        format!("{} phiên đang chờ bạn", self.number(sessions))
    }

    fn waiting_unknown(&self, engine: &str) -> String {
        format!(
            "{engine} không liệt kê được phiên đang chờ bạn. Có thể có người bị chặn cho tới khi \
             bạn chọn"
        )
    }

    fn rolls_back_in(&self, seconds: u64) -> String {
        format!("Tự rollback sau {seconds} giây")
    }

    fn undo_button(&self) -> &'static str {
        "Hoàn tác"
    }

    fn undo_ready(&self, days: u64) -> String {
        format!(
            "Commit xong vẫn hoàn tác được từ Lịch sử trong {}. Dòng nào bị sửa tiếp sau đó sẽ được giữ nguyên.",
            self.counted(days, "ngày")
        )
    }

    fn undo_refused(&self, reason: &NoUndo) -> String {
        format!(
            "Commit rồi sẽ không hoàn tác được: {}",
            self.no_undo(reason)
        )
    }

    fn undo_not_saved(&self, error: &Error) -> String {
        format!(
            "Commit rồi sẽ không hoàn tác được vì không lưu được dòng cũ: {}",
            self.error(error)
        )
    }

    fn undo_restores(&self, rows: u64) -> String {
        format!("Hoàn tác thay đổi của {}", self.rows(rows))
    }

    fn undo_skipped(&self, rows: u64) -> String {
        format!("Giữ nguyên: {}", self.rows(rows))
    }

    fn skipped_row(&self, key: &str, why: Skip) -> String {
        let why = match why {
            Skip::Changed => "đã bị sửa sau khi lệnh chạy",
            Skip::Gone => "đã bị xoá sau khi lệnh chạy",
            Skip::Present => "đã có lại một dòng mang khoá này",
        };
        format!("{key}: {why}")
    }

    fn more_rows(&self, rows: u64) -> String {
        format!("… và {} nữa", self.rows(rows))
    }

    fn undo_preparing(&self) -> &'static str {
        "Đang chuẩn bị hoàn tác…"
    }

    fn undo_gone(&self) -> &'static str {
        "Dòng cũ không còn được lưu"
    }

    fn undo_nothing(&self) -> &'static str {
        "Không có gì được khôi phục"
    }

    fn undo_failed(&self) -> &'static str {
        "Chưa hoàn tác được"
    }

    fn safe_committed(&self) -> &'static str {
        "Đã commit"
    }

    fn safe_rolled_back(&self) -> &'static str {
        "Đã rollback, không có gì thay đổi"
    }

    fn safe_expired(&self) -> &'static str {
        "Hết thời gian quyết định, đã rollback. Không có gì thay đổi"
    }

    fn safe_partly(&self) -> &'static str {
        "Đã rollback, nhưng bảng không có transaction vẫn giữ thay đổi. Hãy kiểm tra dữ liệu"
    }

    fn irreversible_title(&self) -> &'static str {
        "Câu này không rollback được"
    }

    fn irreversible_message(&self) -> &'static str {
        "Server áp dụng ngay. Không xem trước và không hoàn tác được."
    }

    fn run_irreversible(&self) -> &'static str {
        "Chạy, không hoàn tác được"
    }

    fn pending_rows(&self, rows: u64, held: &str) -> String {
        format!("{} đang chờ, đã giữ {held}", self.rows(rows))
    }

    fn rolls_back_when_idle(&self, left: &str) -> String {
        format!("tự rollback sau {left} nếu không chạy gì")
    }

    fn idle_warning(&self, connection: &str) -> String {
        format!(
            "{connection}: transaction đang mở sẽ tự rollback sau 1 phút nếu bạn không chạy gì hay commit"
        )
    }

    fn idle_rolled_back(&self, connection: &str, rows: u64) -> String {
        format!(
            "{connection}: 5 phút không thao tác, đã rollback {}",
            self.rows(rows)
        )
    }

    fn save_to(&self, environment: &str) -> String {
        format!("Lưu lên {environment}")
    }

    fn undo(&self) -> &'static str {
        "Hoàn tác"
    }

    fn redo(&self) -> &'static str {
        "Làm lại"
    }

    fn minimize(&self) -> &'static str {
        "Thu nhỏ"
    }

    fn maximize(&self) -> &'static str {
        "Phóng to"
    }

    fn restore(&self) -> &'static str {
        "Khôi phục"
    }

    fn pin(&self) -> &'static str {
        "Ghim"
    }

    fn unpin(&self) -> &'static str {
        "Bỏ ghim"
    }

    fn open_tabs(&self) -> &'static str {
        "Các tab đang mở"
    }

    fn show_password(&self) -> &'static str {
        "Hiện mật khẩu"
    }

    fn hide_password(&self) -> &'static str {
        "Ẩn mật khẩu"
    }

    fn clear(&self) -> &'static str {
        "Xoá"
    }

    fn paste_url(&self) -> &'static str {
        "Dán URL"
    }

    fn url_applied(&self) -> &'static str {
        "Đã điền theo URL"
    }

    fn url_not_applied(&self, parameters: &str) -> String {
        format!("không áp dụng: {parameters}")
    }

    fn url_fault(&self, fault: &UrlFault) -> String {
        match fault {
            UrlFault::Unreadable => {
                "Không đọc được URL này. Mã hoá %xx cho # ? / trong user và mật khẩu".into()
            }
            UrlFault::Scheme(scheme) => {
                format!("Không hỗ trợ {scheme}://. Dùng postgres, mysql, mariadb hoặc sqlite")
            }
            UrlFault::Ssl(value) => format!("Không hỗ trợ {value}, nên chưa điền gì"),
            UrlFault::SeveralHosts => "Không hỗ trợ URL có nhiều host".into(),
            UrlFault::MissingPath => "URL sqlite không có đường dẫn file".into(),
        }
    }

    fn duplicate(&self) -> &'static str {
        "Nhân bản"
    }

    fn duplicate_of(&self, name: &str) -> String {
        format!("{name} (bản sao)")
    }

    fn csv_import(&self) -> &'static str {
        "Nhập CSV…"
    }

    fn csv_title(&self) -> &'static str {
        "Nhập file CSV"
    }

    fn csv_into(&self, table: &str) -> String {
        format!("Vào bảng {table}")
    }

    fn csv_file(&self) -> &'static str {
        "File"
    }

    fn csv_delimiter(&self) -> &'static str {
        "Dấu phân cách"
    }

    fn csv_tab(&self) -> &'static str {
        "Tab"
    }

    fn csv_header(&self) -> &'static str {
        "Dòng đầu là tên cột"
    }

    fn csv_null(&self) -> &'static str {
        "NULL là"
    }

    fn csv_empty_value(&self) -> &'static str {
        "giá trị rỗng"
    }

    fn csv_column(&self, number: u64) -> String {
        format!("Cột {number}")
    }

    fn csv_file_column(&self) -> &'static str {
        "Cột trong file"
    }

    fn csv_first_value(&self) -> &'static str {
        "Giá trị đầu"
    }

    fn csv_table_column(&self) -> &'static str {
        "Cột trong bảng"
    }

    fn csv_skip(&self) -> &'static str {
        "Bỏ qua"
    }

    fn csv_preview(&self, rows: u64) -> String {
        format!("Xem trước {}", self.rows(rows))
    }

    fn csv_empty(&self) -> &'static str {
        "File không có dòng dữ liệu nào"
    }

    fn csv_no_columns(&self) -> &'static str {
        "Hãy chọn ít nhất một cột để ghi"
    }

    fn csv_guarded_title(&self, environment: &str) -> String {
        format!("Nhập vào {environment}?")
    }

    fn csv_guarded_message(&self, file: &str, table: &str) -> String {
        format!("Mọi dòng của {file} sẽ được thêm vào {table} trong một transaction.")
    }

    fn csv_import_to(&self, environment: &str) -> String {
        format!("Nhập vào {environment}")
    }

    fn csv_importing(&self, rows: u64) -> String {
        format!("Đang nhập, đã gửi {}", self.rows(rows))
    }

    fn csv_imported(&self, rows: u64) -> String {
        format!("Đã nhập {}", self.rows(rows))
    }

    fn csv_failed(&self, detail: &str) -> String {
        format!("Chưa nhập gì, không có dòng nào được ghi: {detail}")
    }

    fn csv_unknown(&self, detail: &str) -> String {
        format!("Không chắc việc nhập đã xong hay chưa, hãy kiểm tra dữ liệu: {detail}")
    }

    fn import_connections(&self) -> &'static str {
        "Nhập kết nối"
    }

    fn import_short(&self) -> &'static str {
        "Nhập"
    }

    fn import_count(&self, count: usize) -> String {
        format!("Nhập {count}")
    }

    fn import_reading(&self) -> &'static str {
        "Đang đọc…"
    }

    fn import_no_dbeaver(&self) -> &'static str {
        "Không thấy workspace DBeaver. Chọn file data-sources.json"
    }

    fn import_no_pgpass(&self) -> &'static str {
        "Không thấy file .pgpass. Chọn một file"
    }

    fn import_nothing(&self) -> &'static str {
        "File này không có kết nối nào"
    }

    fn import_unreadable(&self, file: &str, detail: &str) -> String {
        format!("Không đọc được {file}: {detail}")
    }

    fn import_fault(&self, file: &str, fault: &ImportFault) -> String {
        match fault {
            ImportFault::Unreadable(detail) => format!("{file} không phải JSON hợp lệ: {detail}"),
            ImportFault::NotDataSources => format!("{file} không chứa kết nối DBeaver"),
        }
    }

    fn import_note(&self, note: &ImportNote) -> String {
        match note {
            ImportNote::ClientCertificate => "Không hỗ trợ chứng chỉ client".into(),
            ImportNote::StoredCertificate => {
                "Chứng chỉ CA nằm trong DBeaver. Hãy chọn file CA".into()
            }
            ImportNote::Proxy => "Không nhập cấu hình proxy".into(),
            ImportNote::SshPassword => "Không hỗ trợ mật khẩu SSH. Dùng khoá hoặc ssh-agent".into(),
            ImportNote::JumpHosts => "Khai jump host bằng ProxyJump trong ~/.ssh/config".into(),
            ImportNote::MissingNetworkProfile(name) => {
                format!("File thiếu network profile {name}, nên không có tunnel và SSL của nó")
            }
        }
    }

    fn import_skipped(&self, name: &str, reason: &SkipReason) -> String {
        let why = match reason {
            SkipReason::Database(kind) => format!("chưa hỗ trợ {kind}"),
            SkipReason::Url(fault) => self.url_fault(fault),
            SkipReason::Ssh(fault) => self.draft_error(DraftError::Ssh(*fault)).into(),
            SkipReason::AnyHost => "dòng dành cho mọi host không chỉ ra máy chủ nào".into(),
        };
        format!("Không nhập {name}: {why}")
    }

    fn import_already_saved(&self) -> &'static str {
        "Đã có sẵn"
    }

    fn import_user(&self) -> &'static str {
        "User khi còn thiếu"
    }

    fn import_passwords(&self) -> &'static str {
        "Nhập cả mật khẩu"
    }

    fn import_dbeaver_passwords(&self) -> &'static str {
        "Không đọc mật khẩu đã lưu trong DBeaver. Điền sau khi nhập"
    }

    fn import_untyped(&self, count: usize) -> String {
        format!("Số kết nối đã tick còn thiếu loại: {count}")
    }

    fn import_local_message(&self, names: &str) -> String {
        format!(
            "Đánh dấu Local nhưng không nằm trên máy này: {names}. Lệnh ghi vào đó không được cảnh báo hay bảo vệ."
        )
    }

    fn draft_error(&self, error: DraftError) -> &'static str {
        match error {
            DraftError::MissingSqlitePath => "Chưa nhập đường dẫn file SQLite",
            DraftError::InvalidPort => "Port phải là số từ 1 đến 65535",
            DraftError::MissingRootCertificate => "verify-ca cần file chứng chỉ CA",
            DraftError::MissingEnvironment => "Hãy chọn loại kết nối",
            DraftError::InvalidSshPort => "Port SSH phải là số từ 1 đến 65535",
            DraftError::Ssh(fault) => ssh_fault(fault),
        }
    }

    fn transport(&self, transport: Transport) -> &'static str {
        match transport {
            Transport::Plain => "Không mã hoá",
            Transport::Encrypted => "Mã hoá, chưa xác thực",
            Transport::Verified => "Đã xác thực",
        }
    }

    fn ssl_outcome(&self, mode: SslMode) -> &'static str {
        match mode {
            SslMode::Disable => "Không mã hoá",
            SslMode::Prefer => "Chỉ mã hoá nếu máy chủ hỗ trợ, không xác thực máy chủ",
            SslMode::Require => "Mã hoá, không xác thực máy chủ",
            SslMode::VerifyCa => "Kiểm chứng chỉ theo file CA, không kiểm tên máy",
            SslMode::VerifyFull => "Kiểm cả chuỗi chứng chỉ và tên máy",
        }
    }

    fn certificate_fault(&self, fault: &CertificateFault) -> String {
        match fault {
            CertificateFault::UnknownIssuer => "không do một CA được tin cậy ký".into(),
            CertificateFault::NameMismatch => "được cấp cho tên máy khác".into(),
            CertificateFault::Expired => "đã hết hạn".into(),
            CertificateFault::NotYetValid => "chưa tới thời gian hiệu lực".into(),
            CertificateFault::Revoked => "đã bị thu hồi".into(),
            CertificateFault::Invalid(detail) => detail.clone(),
        }
    }

    fn identity_not_verified(&self) -> &'static str {
        "Chưa xác thực máy chủ"
    }

    fn connection_not_encrypted(&self) -> &'static str {
        "Kết nối không mã hoá"
    }

    fn ca_file(&self) -> &'static str {
        "File CA"
    }

    fn ca_file_required(&self) -> &'static str {
        "File PEM, bắt buộc"
    }

    fn ca_file_optional(&self) -> &'static str {
        "File PEM, để trống thì dùng chứng chỉ của hệ điều hành"
    }

    fn export_fetched(&self, rows: u64) -> String {
        format!("Dòng đã nạp ({})", self.number(rows))
    }

    fn export_every(&self) -> &'static str {
        "Tất cả dòng"
    }

    fn export_rerun(&self) -> &'static str {
        "Chạy lại câu truy vấn trên máy chủ và ghi dần từng dòng ra file. Có thể huỷ."
    }

    fn export_prod_title(&self, environment: &str) -> String {
        format!("Chạy lại câu này trên {environment}?")
    }

    fn export_prod_message(&self) -> &'static str {
        "Xuất tất cả dòng sẽ chạy lại câu truy vấn và đọc mọi dòng từ máy chủ."
    }

    fn export_run(&self) -> &'static str {
        "Chạy và xuất"
    }

    fn exporting_title(&self) -> &'static str {
        "Đang xuất tất cả dòng"
    }

    fn rows_written(&self, rows: u64) -> String {
        format!("Đã ghi {}", self.rows(rows))
    }

    fn export_cancelled(&self) -> &'static str {
        "Đã huỷ xuất, không ghi file nào"
    }

    fn repeated_column(&self, name: &str) -> String {
        format!(
            "Không sắp xếp và lọc được vì có hai cột cùng tên {name}, hãy đặt bí danh cho từng cột"
        )
    }

    fn repeated_column_short(&self, name: &str) -> String {
        format!("Không sắp xếp: trùng cột {name}")
    }

    fn find(&self) -> &'static str {
        "Tìm"
    }

    fn replace_with(&self) -> &'static str {
        "Thay bằng"
    }

    fn replace(&self) -> &'static str {
        "Thay"
    }

    fn replace_all(&self) -> &'static str {
        "Thay tất cả"
    }

    fn replaced(&self) -> &'static str {
        "Đã thay"
    }

    fn match_case(&self) -> &'static str {
        "Phân biệt hoa thường"
    }

    fn whole_word(&self) -> &'static str {
        "Nguyên từ"
    }

    fn previous_match(&self) -> &'static str {
        "Kết quả trước"
    }

    fn next_match(&self) -> &'static str {
        "Kết quả sau"
    }

    fn no_results(&self) -> &'static str {
        "Không thấy"
    }

    fn format_json(&self) -> &'static str {
        "Định dạng JSON"
    }

    fn save_to_file(&self) -> &'static str {
        "Lưu…"
    }

    fn save_value_title(&self) -> &'static str {
        "Lưu giá trị"
    }

    fn saved_to(&self, path: &str) -> String {
        format!("Đã lưu vào {path}")
    }

    fn find_in_rows(&self) -> &'static str {
        "Tìm trong các dòng đã nạp"
    }

    fn searching_rows(&self, rows: u64) -> String {
        format!("{rows} dòng đã nạp")
    }

    fn no_match_in_rows(&self, rows: u64) -> String {
        format!("Không thấy trong {rows} dòng đã nạp")
    }

    fn match_in_rows(&self, at: u64, count: u64, rows: u64) -> String {
        format!("{at}/{count} trong {rows} dòng đã nạp")
    }

    fn rename(&self) -> &'static str {
        "Đổi tên"
    }

    fn rename_script(&self) -> &'static str {
        "Đổi tên script"
    }

    fn delete_script(&self) -> &'static str {
        "Xoá script"
    }

    fn delete_script_message(&self, name: &str) -> String {
        format!("Xoá {name}? Không hoàn tác được.")
    }

    fn delete_script_keeps_file(&self, path: &str) -> String {
        format!("File {path} vẫn còn trên đĩa.")
    }

    fn open_sql_file(&self) -> &'static str {
        "Mở file SQL"
    }

    fn open_file(&self) -> &'static str {
        "Mở"
    }

    fn save_script_as(&self) -> &'static str {
        "Lưu script thành file"
    }

    fn file_changed_title(&self) -> &'static str {
        "File đã đổi trên đĩa"
    }

    fn file_changed_message(&self, path: &str) -> String {
        format!(
            "{path} đã bị sửa ngoài Raica sau lần mở hoặc lưu gần nhất. Ghi đè bằng nội dung trong editor?"
        )
    }

    fn file_too_large(&self, path: &str) -> String {
        format!("{path} lớn hơn 5 MB nên không mở")
    }

    fn file_not_text(&self, path: &str) -> String {
        format!("{path} không phải văn bản UTF-8 nên không mở")
    }

    fn file_unreadable(&self, path: &str, error: &str) -> String {
        format!("Không đọc được {path}: {error}")
    }

    fn file_unwritable(&self, path: &str, error: &str) -> String {
        format!("Không lưu được {path}: {error}")
    }

    fn theme(&self) -> &'static str {
        "Giao diện"
    }

    fn theme_system(&self) -> &'static str {
        "Theo hệ thống"
    }

    fn theme_light(&self) -> &'static str {
        "Sáng"
    }

    fn theme_dark(&self) -> &'static str {
        "Tối"
    }

    fn help(&self) -> &'static str {
        "Trợ giúp"
    }

    fn check_for_updates(&self) -> &'static str {
        "Xem bản mới trên GitHub"
    }

    fn copy_diagnostics(&self) -> &'static str {
        "Chép thông tin chẩn đoán"
    }

    fn diagnostics_copied(&self) -> &'static str {
        "Đã chép thông tin chẩn đoán"
    }

    fn totals(&self, totals: &Totals) -> String {
        match &totals.numbers {
            Some(numbers) => format!(
                "Đếm {} · Tổng {} · TB {} · Nhỏ nhất {} · Lớn nhất {}",
                totals.count, numbers.sum, numbers.average, numbers.least, numbers.greatest
            ),
            None => format!("Đếm {}", totals.count),
        }
    }

    fn reopen_closed_tab(&self) -> &'static str {
        "Mở lại tab vừa đóng"
    }

    fn explain_hint(&self) -> &'static str {
        "Xem kế hoạch của câu lệnh, không chạy nó (Ctrl+Shift+E)"
    }

    fn nothing_to_explain(&self) -> &'static str {
        "Câu này không có kế hoạch để xem: đặt con trỏ vào một truy vấn, INSERT, UPDATE hoặc DELETE"
    }

    fn plan_title(&self) -> &'static str {
        "Kế hoạch"
    }

    fn functions_folder(&self) -> &'static str {
        "Hàm"
    }

    fn sequences_folder(&self) -> &'static str {
        "Sequence"
    }

    fn triggers_folder(&self) -> &'static str {
        "Trigger"
    }

    fn types_folder(&self) -> &'static str {
        "Kiểu dữ liệu"
    }

    fn view_definition(&self) -> &'static str {
        "Xem định nghĩa"
    }

    fn no_definition(&self) -> &'static str {
        "Server không trả về định nghĩa của đối tượng này"
    }

    fn deep_skip(&self, skip: u64) -> String {
        format!(
            "Skip sâu: server phải đọc và bỏ qua {skip} tài liệu trước dòng đầu tiên, hãy lọc theo một trường đã có index"
        )
    }

    fn document(&self) -> &'static str {
        "Tài liệu"
    }
}
