use std::error::Error as _;

use raica_domain::Error;

fn describe(error: &oracle::Error) -> String {
    let mut message = error.to_string();
    if let Some(database) = error.db_error() {
        if database.offset() > 0 {
            message.push_str(&format!(" (at byte {})", database.offset()));
        }
        let action = database.action();
        if !action.is_empty() {
            message.push_str(&format!("\nACTION: {action}"));
        }
    }
    let mut source = error.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !message.contains(&text) {
            message.push_str(&format!(": {cause}"));
        }
        source = cause.source();
    }
    message
}

fn lost(code: i32) -> bool {
    matches!(
        code,
        28 | 1012 | 1017 | 1033 | 1034 | 1089 | 1092 | 3113 | 3114 | 3135 | 12153
            ..=12171
                | 12504
                | 12505
                | 12514
                | 12516
                | 12518
                | 12520
                | 12521
                | 12528
                | 12535
                | 12537
                | 12541
                | 12543
                | 12545
                | 12547
                | 12560
                | 12569
                | 12570
                | 12571
    )
}

pub(super) fn connection(error: oracle::Error) -> Error {
    Error::Connection(describe(&error))
}

pub(super) fn query(error: oracle::Error, read_only: bool) -> Error {
    if let Some(code) = error.oci_code() {
        if code == 1013 {
            return Error::Cancelled;
        }
        if read_only && matches!(code, 1456 | 16000) {
            return Error::ReadOnly;
        }
        if lost(code) {
            return connection(error);
        }
    }
    if error.kind() == oracle::ErrorKind::DpiError
        && matches!(
            error.dpi_code(),
            Some(1001)
                | Some(1010)
                | Some(1047)
                | Some(1072)
                | Some(1075)
                | Some(1080)
                | Some(1085)
        )
    {
        return connection(error);
    }
    Error::Query(describe(&error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(deprecated)]
    fn ora(code: i32, message: &str) -> oracle::Error {
        oracle::Error::OciError(oracle::DbError::new(code, 0, message, "", ""))
    }

    #[test]
    fn maps_cancel_and_read_only() {
        assert_eq!(
            query(ora(1013, "ORA-01013: user requested cancel"), false),
            Error::Cancelled
        );
        assert_eq!(
            query(
                ora(
                    1456,
                    "ORA-01456: may not perform insert/delete/update operation"
                ),
                true
            ),
            Error::ReadOnly
        );
    }

    #[test]
    fn maps_lost_connection() {
        assert!(matches!(
            query(
                ora(3113, "ORA-03113: end-of-file on communication channel"),
                false
            ),
            Error::Connection(_)
        ));
        assert!(matches!(
            connection(ora(12541, "ORA-12541: Cannot connect")),
            Error::Connection(_)
        ));
    }

    #[test]
    fn keeps_query_errors_as_query() {
        assert_eq!(
            query(ora(942, "ORA-00942: table or view does not exist"), true),
            Error::Query("OCI Error: ORA-00942: table or view does not exist".into())
        );
    }
}
