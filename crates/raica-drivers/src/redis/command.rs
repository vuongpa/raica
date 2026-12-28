use raica_domain::{Cell, Column, ColumnKind, ResultSet};
use redis::Value;

pub(super) const FETCH_CAP: usize = 5000;

const DENIED: [&str; 22] = [
    "KEYS",
    "CONFIG",
    "DEBUG",
    "MONITOR",
    "CLIENT",
    "CLUSTER",
    "ACL",
    "SLOWLOG",
    "LATENCY",
    "SHUTDOWN",
    "MODULE",
    "REPLICAOF",
    "SLAVEOF",
    "MIGRATE",
    "SCRIPT",
    "EVAL",
    "EVALSHA",
    "EVAL_RO",
    "EVALSHA_RO",
    "FCALL",
    "FCALL_RO",
    "FUNCTION",
];

pub(super) fn parse_command_line(text: &str) -> std::result::Result<Vec<String>, String> {
    let chars: Vec<char> = text.chars().collect();
    let count = chars.len();
    let mut index = 0;
    let mut args = Vec::new();
    while index < count {
        while index < count && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= count {
            break;
        }
        let first = chars[index];
        let mut arg = String::new();
        if first == '"' || first == '\'' {
            let quote = first;
            index += 1;
            let mut closed = false;
            while index < count {
                let ch = chars[index];
                if quote == '"' {
                    if ch == '"' {
                        index += 1;
                        closed = true;
                        break;
                    }
                    if ch == '\\' && index + 1 < count {
                        let escaped = chars[index + 1];
                        index += 2;
                        match escaped {
                            'n' => arg.push('\n'),
                            'r' => arg.push('\r'),
                            't' => arg.push('\t'),
                            'b' => arg.push('\u{8}'),
                            'a' => arg.push('\u{7}'),
                            'x' if index + 1 < count
                                && chars[index].is_ascii_hexdigit()
                                && chars[index + 1].is_ascii_hexdigit() =>
                            {
                                let high = chars[index].to_digit(16).unwrap_or(0);
                                let low = chars[index + 1].to_digit(16).unwrap_or(0);
                                let code = (high << 4) | low;
                                if let Some(decoded) = char::from_u32(code) {
                                    arg.push(decoded);
                                }
                                index += 2;
                            }
                            other => arg.push(other),
                        }
                    } else {
                        arg.push(ch);
                        index += 1;
                    }
                } else if ch == '\'' {
                    index += 1;
                    closed = true;
                    break;
                } else if ch == '\\' && index + 1 < count && chars[index + 1] == '\'' {
                    arg.push('\'');
                    index += 2;
                } else {
                    arg.push(ch);
                    index += 1;
                }
            }
            if !closed {
                return Err("unbalanced quotes in request".into());
            }
            if index < count && !chars[index].is_whitespace() {
                return Err("unbalanced quotes in request".into());
            }
            args.push(arg);
        } else {
            while index < count && !chars[index].is_whitespace() {
                let ch = chars[index];
                if ch == '\\' && index + 1 < count {
                    arg.push(chars[index + 1]);
                    index += 2;
                } else {
                    arg.push(ch);
                    index += 1;
                }
            }
            args.push(arg);
        }
    }
    if args.is_empty() {
        return Err("empty command".into());
    }
    Ok(args)
}

pub(super) fn denied_command(command: &str) -> bool {
    DENIED.iter().any(|name| name.eq_ignore_ascii_case(command))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct CommandInfo {
    pub(super) name: String,
    pub(super) flags: Vec<String>,
    pub(super) subcommands: Vec<CommandInfo>,
}

fn scalar_string(value: &Value) -> Option<String> {
    match value {
        Value::SimpleString(text) => Some(text.clone()),
        Value::BulkString(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
        Value::Okay => Some("OK".into()),
        Value::Int(number) => Some(number.to_string()),
        _ => None,
    }
}

fn flag_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) | Value::Set(items) => items
            .iter()
            .filter_map(scalar_string)
            .map(|flag| flag.to_ascii_lowercase())
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn parse_command_entry(value: &Value) -> Option<CommandInfo> {
    let Value::Array(fields) = value else {
        return None;
    };
    if fields.len() < 3 {
        return None;
    }
    let name = scalar_string(&fields[0])?;
    let flags = flag_list(&fields[2]);
    let subcommands = match fields.get(9) {
        Some(Value::Array(items)) => items.iter().filter_map(parse_command_entry).collect(),
        _ => Vec::new(),
    };
    Some(CommandInfo {
        name,
        flags,
        subcommands,
    })
}

pub(super) fn parse_command_info_reply(value: &Value) -> Option<CommandInfo> {
    let Value::Array(entries) = value else {
        return None;
    };
    entries.first().and_then(parse_command_entry)
}

fn flags_allow_read(flags: &[String]) -> bool {
    let has = |wanted: &str| flags.iter().any(|flag| flag == wanted);
    has("readonly") && !has("write") && !has("admin") && !has("blocking")
}

pub(super) fn allows_read(info: &CommandInfo, args: &[String]) -> bool {
    if !info.subcommands.is_empty() {
        let Some(subcommand) = args.get(1) else {
            return false;
        };
        let wanted = format!(
            "{}|{}",
            info.name.to_ascii_lowercase(),
            subcommand.to_ascii_lowercase()
        );
        return info.subcommands.iter().any(|entry| {
            entry.name.eq_ignore_ascii_case(&wanted)
                && entry.subcommands.is_empty()
                && flags_allow_read(&entry.flags)
        });
    }
    flags_allow_read(&info.flags)
}

pub(super) fn bytes_of(value: &Value) -> Option<Vec<u8>> {
    match value {
        Value::BulkString(bytes) => Some(bytes.clone()),
        Value::SimpleString(text) => Some(text.as_bytes().to_vec()),
        Value::VerbatimString { text, .. } => Some(text.as_bytes().to_vec()),
        Value::Int(number) => Some(number.to_string().into_bytes()),
        Value::Double(number) => Some(format_double(*number).into_bytes()),
        Value::Boolean(flag) => Some(if *flag {
            b"true".to_vec()
        } else {
            b"false".to_vec()
        }),
        Value::Okay => Some(b"OK".to_vec()),
        Value::BigNumber(bytes) => Some(bytes.clone()),
        _ => None,
    }
}

pub(super) fn text_of(value: &Value) -> Option<String> {
    bytes_of(value).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn format_double(number: f64) -> String {
    format!("{number}")
}

pub(super) fn bytes_cell(bytes: Vec<u8>) -> Cell {
    match String::from_utf8(bytes) {
        Ok(text) => Cell::text(text),
        Err(error) => Cell::Binary(error.as_bytes().len()),
    }
}

pub(super) fn cell_of(value: &Value) -> Cell {
    match value {
        Value::Nil => Cell::Null,
        Value::Int(number) => Cell::text(number.to_string()),
        Value::Double(number) => Cell::text(format_double(*number)),
        Value::Boolean(flag) => Cell::text(if *flag { "true" } else { "false" }),
        Value::BulkString(bytes) => bytes_cell(bytes.clone()),
        Value::SimpleString(text) => Cell::text(text.clone()),
        Value::Okay => Cell::text("OK"),
        Value::VerbatimString { text, .. } => Cell::text(text.clone()),
        other => Cell::text(json_value(other)),
    }
}

pub(super) fn items_from(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) | Value::Set(items) => items.clone(),
        _ => Vec::new(),
    }
}

pub(super) fn pairs_from(value: &Value) -> Vec<(Value, Value)> {
    match value {
        Value::Array(items) => items
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect(),
        Value::Map(pairs) => pairs.clone(),
        _ => Vec::new(),
    }
}

fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if (control as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn json_object(pairs: &[(String, String)]) -> String {
    let fields: Vec<String> = pairs
        .iter()
        .map(|(field, value)| format!("{}:{}", json_string(field), json_string(value)))
        .collect();
    format!("{{{}}}", fields.join(","))
}

pub(super) fn json_value(value: &Value) -> String {
    match value {
        Value::Nil => "null".into(),
        Value::Int(number) => number.to_string(),
        Value::Double(number) => format_double(*number),
        Value::Boolean(flag) => flag.to_string(),
        Value::BulkString(bytes) => json_string(&String::from_utf8_lossy(bytes)),
        Value::SimpleString(text) => json_string(text),
        Value::Okay => json_string("OK"),
        Value::VerbatimString { text, .. } => json_string(text),
        Value::Array(items) | Value::Set(items) => {
            let parts: Vec<String> = items.iter().map(json_value).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Map(pairs) => {
            let parts: Vec<String> = pairs
                .iter()
                .map(|(key, value)| format!("{}:{}", json_value(key), json_value(value)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Attribute { data, .. } => json_value(data),
        Value::Push { data, .. } => {
            let parts: Vec<String> = data.iter().map(json_value).collect();
            format!("[{}]", parts.join(","))
        }
        Value::BigNumber(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        Value::ServerError(error) => json_string(&error.to_string()),
        _ => "null".into(),
    }
}

pub(super) fn column(name: &str, kind: ColumnKind, type_name: &str) -> Column {
    Column {
        name: name.into(),
        type_name: type_name.into(),
        kind,
    }
}

pub(super) fn key_columns(kind: &str) -> Vec<Column> {
    let type_name = if kind.is_empty() { "string" } else { kind };
    match kind {
        "hash" => vec![
            column("field", ColumnKind::Text, type_name),
            column("value", ColumnKind::Text, type_name),
        ],
        "list" => vec![
            column("index", ColumnKind::Number, type_name),
            column("value", ColumnKind::Text, type_name),
        ],
        "set" => vec![column("member", ColumnKind::Text, type_name)],
        "zset" => vec![
            column("member", ColumnKind::Text, type_name),
            column("score", ColumnKind::Number, type_name),
        ],
        "stream" => vec![
            column("id", ColumnKind::Text, type_name),
            column("value", ColumnKind::Text, type_name),
        ],
        _ => vec![column("value", ColumnKind::Text, type_name)],
    }
}

fn stream_rows(value: &Value) -> Vec<Vec<Cell>> {
    items_from(value)
        .into_iter()
        .filter_map(|entry| {
            let Value::Array(parts) = entry else {
                return None;
            };
            let id = parts.first()?;
            let fields = parts.get(1).map(items_from).unwrap_or_default();
            let pairs: Vec<(String, String)> = fields
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| {
                    (
                        text_of(&pair[0]).unwrap_or_default(),
                        text_of(&pair[1]).unwrap_or_default(),
                    )
                })
                .collect();
            Some(vec![cell_of(id), Cell::text(json_object(&pairs))])
        })
        .collect()
}

pub(super) fn key_rows(kind: &str, value: &Value) -> Vec<Vec<Cell>> {
    let mut rows = match kind {
        "string" => match value {
            Value::Nil => Vec::new(),
            other => vec![vec![cell_of(other)]],
        },
        "hash" => pairs_from(value)
            .into_iter()
            .map(|(field, entry)| vec![cell_of(&field), cell_of(&entry)])
            .collect(),
        "list" => items_from(value)
            .into_iter()
            .enumerate()
            .map(|(index, entry)| vec![Cell::text(index.to_string()), cell_of(&entry)])
            .collect(),
        "set" => items_from(value)
            .into_iter()
            .map(|member| vec![cell_of(&member)])
            .collect(),
        "zset" => pairs_from(value)
            .into_iter()
            .map(|(member, score)| vec![cell_of(&member), cell_of(&score)])
            .collect(),
        "stream" => stream_rows(value),
        _ => Vec::new(),
    };
    rows.truncate(FETCH_CAP);
    rows
}

fn scalar_kind(value: &Value) -> (ColumnKind, &'static str) {
    match value {
        Value::Int(_) => (ColumnKind::Number, "integer"),
        Value::Double(_) => (ColumnKind::Number, "double"),
        Value::Boolean(_) => (ColumnKind::Bool, "boolean"),
        Value::BulkString(bytes) if std::str::from_utf8(bytes).is_err() => {
            (ColumnKind::Binary, "binary")
        }
        _ => (ColumnKind::Text, "string"),
    }
}

fn scalar_set(value: &Value) -> ResultSet {
    let (kind, type_name) = scalar_kind(value);
    let columns = vec![column("value", kind, type_name)];
    let rows = match value {
        Value::Nil => Vec::new(),
        other => vec![vec![cell_of(other)]],
    };
    ResultSet {
        columns,
        rows,
        truncated: false,
    }
}

fn list_set(value: &Value) -> ResultSet {
    let columns = vec![column("value", ColumnKind::Text, "string")];
    let rows = items_from(value)
        .into_iter()
        .map(|item| vec![cell_of(&item)])
        .collect();
    ResultSet {
        columns,
        rows,
        truncated: false,
    }
}

fn pair_set(value: &Value, first: &str, second: &str, second_kind: ColumnKind) -> ResultSet {
    let type_name = match second_kind {
        ColumnKind::Number => "double",
        _ => "string",
    };
    let columns = vec![
        column(first, ColumnKind::Text, "string"),
        column(second, second_kind, type_name),
    ];
    let rows = pairs_from(value)
        .into_iter()
        .map(|(left, right)| vec![cell_of(&left), cell_of(&right)])
        .collect();
    ResultSet {
        columns,
        rows,
        truncated: false,
    }
}

fn scan_parts(value: &Value) -> Option<Vec<Value>> {
    let Value::Array(parts) = value else {
        return None;
    };
    if parts.len() < 2 {
        return None;
    }
    Some(items_from(&parts[1]))
}

fn xread_set(value: &Value) -> ResultSet {
    let columns = vec![
        column("stream", ColumnKind::Text, "string"),
        column("id", ColumnKind::Text, "string"),
        column("value", ColumnKind::Text, "string"),
    ];
    let mut rows = Vec::new();
    for stream in items_from(value) {
        let Value::Array(parts) = stream else {
            continue;
        };
        let Some(name) = parts.first() else {
            continue;
        };
        let entries = parts.get(1).cloned().unwrap_or(Value::Nil);
        for entry in stream_rows(&entries) {
            let mut row = vec![cell_of(name)];
            row.extend(entry);
            rows.push(row);
        }
    }
    ResultSet {
        columns,
        rows,
        truncated: false,
    }
}

fn generic_set(value: &Value) -> ResultSet {
    match value {
        Value::Nil
        | Value::Int(_)
        | Value::Double(_)
        | Value::Boolean(_)
        | Value::BulkString(_)
        | Value::SimpleString(_)
        | Value::Okay
        | Value::VerbatimString { .. }
        | Value::BigNumber(_) => scalar_set(value),
        Value::Array(_) => list_set(value),
        Value::Set(_) => list_set(value),
        Value::Map(_) => pair_set(value, "field", "value", ColumnKind::Text),
        Value::Attribute { data, .. } => generic_set(data),
        Value::Push { data, .. } => list_set(&Value::Array(data.clone())),
        _ => scalar_set(value),
    }
}

pub(super) fn result_for(args: &[String], value: &Value) -> ResultSet {
    let command = args
        .first()
        .map(|name| name.to_ascii_uppercase())
        .unwrap_or_default();
    let with_scores = matches!(
        command.as_str(),
        "ZRANGE" | "ZREVRANGE" | "ZRANGEBYSCORE" | "ZREVRANGEBYSCORE"
    ) && args
        .iter()
        .skip(1)
        .any(|arg| arg.eq_ignore_ascii_case("WITHSCORES"));
    if with_scores {
        return pair_set(value, "member", "score", ColumnKind::Number);
    }
    match command.as_str() {
        "GET" | "GETRANGE" | "SUBSTR" | "HGET" | "LINDEX" | "ZSCORE" | "ZRANK" | "ZREVRANK"
        | "TTL" | "PTTL" | "EXISTS" | "STRLEN" | "LLEN" | "HLEN" | "SCARD" | "ZCARD" | "XLEN" => {
            scalar_set(value)
        }
        "MGET" | "HMGET" | "LRANGE" | "SMEMBERS" | "SUNION" | "SINTER" | "SDIFF" | "HKEYS"
        | "HVALS" | "ZRANGE" | "ZREVRANGE" | "ZRANGEBYSCORE" | "ZREVRANGEBYSCORE"
        | "ZRANGEBYLEX" | "ZREVRANGEBYLEX" => list_set(value),
        "HGETALL" => pair_set(value, "field", "value", ColumnKind::Text),
        "HSCAN" => match scan_parts(value) {
            Some(items) => pair_set(&Value::Array(items), "field", "value", ColumnKind::Text),
            None => pair_set(value, "field", "value", ColumnKind::Text),
        },
        "ZSCAN" => match scan_parts(value) {
            Some(items) => pair_set(&Value::Array(items), "member", "score", ColumnKind::Number),
            None => pair_set(value, "member", "score", ColumnKind::Number),
        },
        "SCAN" | "SSCAN" => match scan_parts(value) {
            Some(items) => list_set(&Value::Array(items)),
            None => list_set(value),
        },
        "XRANGE" | "XREVRANGE" => {
            let columns = key_columns("stream");
            let rows = stream_rows(value);
            ResultSet {
                columns,
                rows,
                truncated: false,
            }
        }
        "XREAD" => xread_set(value),
        _ => generic_set(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> Value {
        Value::BulkString(value.as_bytes().to_vec())
    }

    fn simple(value: &str) -> Value {
        Value::SimpleString(value.into())
    }

    fn array(items: Vec<Value>) -> Value {
        Value::Array(items)
    }

    #[test]
    fn parses_quotes_and_escapes() {
        assert_eq!(
            parse_command_line(r#"SET "a b" 'c d'"#).unwrap(),
            vec!["SET", "a b", "c d"]
        );
        assert_eq!(
            parse_command_line(r#"GET "a\"b\\c\n""#).unwrap(),
            vec!["GET", "a\"b\\c\n"]
        );
        assert_eq!(
            parse_command_line(r#"GET 'it\'s'"#).unwrap(),
            vec!["GET", "it's"]
        );
        assert_eq!(parse_command_line(r#"GET \x"#).unwrap(), vec!["GET", "x"]);
        assert_eq!(
            parse_command_line(r#"GET "\x41\x42""#).unwrap(),
            vec!["GET", "AB"]
        );
        assert_eq!(parse_command_line(r#"GET "1""#).unwrap(), vec!["GET", "1"]);
        assert_eq!(parse_command_line("GET ''").unwrap(), vec!["GET", ""]);
        assert!(parse_command_line("GET \"abc").is_err());
        assert!(parse_command_line("GET \"ab\"c").is_err());
        assert!(parse_command_line("   ").is_err());
    }

    #[test]
    fn parses_command_info_flags_and_subcommands() {
        let entry = array(vec![
            text("get"),
            Value::Int(2),
            array(vec![simple("readonly"), simple("fast")]),
            Value::Int(1),
            Value::Int(1),
            Value::Int(1),
            array(vec![simple("@read")]),
            array(vec![]),
            array(vec![]),
            array(vec![]),
        ]);
        let reply = array(vec![entry]);
        let info = parse_command_info_reply(&reply).unwrap();
        assert_eq!(info.name, "get");
        assert!(allows_read(&info, &["GET".into(), "key".into()]));
    }

    #[test]
    fn rejects_write_admin_blocking_and_unknown_commands() {
        let set = parse_command_entry(&array(vec![
            text("set"),
            Value::Int(-3),
            array(vec![simple("write"), simple("denyoom")]),
            Value::Int(1),
            Value::Int(1),
            Value::Int(1),
        ]))
        .unwrap();
        assert!(!allows_read(&set, &["SET".into(), "k".into(), "v".into()]));

        let config = parse_command_entry(&array(vec![
            text("config"),
            Value::Int(-2),
            array(vec![]),
            Value::Int(0),
            Value::Int(0),
            Value::Int(0),
            array(vec![]),
            array(vec![]),
            array(vec![]),
            array(vec![array(vec![
                text("config|get"),
                Value::Int(-3),
                array(vec![simple("admin"), simple("noscript")]),
                Value::Int(0),
                Value::Int(0),
                Value::Int(0),
                array(vec![]),
                array(vec![]),
                array(vec![]),
                array(vec![]),
            ])]),
        ]))
        .unwrap();
        assert!(!allows_read(&config, &["CONFIG".into(), "GET".into()]));

        let object = parse_command_entry(&array(vec![
            text("object"),
            Value::Int(-2),
            array(vec![]),
            Value::Int(0),
            Value::Int(0),
            Value::Int(0),
            array(vec![]),
            array(vec![]),
            array(vec![]),
            array(vec![
                array(vec![
                    text("object|usage"),
                    Value::Int(3),
                    array(vec![simple("readonly")]),
                    Value::Int(2),
                    Value::Int(2),
                    Value::Int(1),
                ]),
                array(vec![
                    text("object|help"),
                    Value::Int(2),
                    array(vec![simple("loading"), simple("stale")]),
                    Value::Int(0),
                    Value::Int(0),
                    Value::Int(0),
                ]),
            ]),
        ]))
        .unwrap();
        assert!(allows_read(
            &object,
            &["OBJECT".into(), "USAGE".into(), "k".into()]
        ));
        assert!(!allows_read(&object, &["OBJECT".into()]));
        assert!(!allows_read(&object, &["OBJECT".into(), "HELP".into()]));
        assert!(!allows_read(&object, &["OBJECT".into(), "NOPE".into()]));

        let blocking = parse_command_entry(&array(vec![
            text("xread"),
            Value::Int(-4),
            array(vec![simple("readonly"), simple("blocking")]),
            Value::Int(0),
            Value::Int(0),
            Value::Int(0),
        ]))
        .unwrap();
        assert!(!allows_read(
            &blocking,
            &["XREAD".into(), "STREAMS".into(), "s".into(), "0".into()]
        ));

        assert!(parse_command_info_reply(&array(vec![Value::Nil])).is_none());
        assert!(!allows_read(&CommandInfo::default(), &["GET".into()]));
    }

    #[test]
    fn maps_scalar_and_array_results() {
        let get = result_for(&["GET".into(), "k".into()], &text("bar"));
        assert_eq!(get.columns.len(), 1);
        assert_eq!(get.rows, vec![vec![Cell::text("bar")]]);

        let missing = result_for(&["GET".into(), "k".into()], &Value::Nil);
        assert_eq!(missing.columns.len(), 1);
        assert!(missing.rows.is_empty());

        let count = result_for(&["EXISTS".into()], &Value::Int(2));
        assert_eq!(count.columns[0].kind, ColumnKind::Number);
        assert_eq!(count.rows, vec![vec![Cell::text("2")]]);

        let mget = result_for(
            &["MGET".into()],
            &array(vec![text("a"), Value::Nil, text("b")]),
        );
        assert_eq!(
            mget.rows,
            vec![
                vec![Cell::text("a")],
                vec![Cell::Null],
                vec![Cell::text("b")]
            ]
        );

        let binary = result_for(&["GET".into()], &Value::BulkString(vec![0xff, 0xfe]));
        assert_eq!(binary.rows, vec![vec![Cell::Binary(2)]]);

        let scan = result_for(
            &["SCAN".into()],
            &array(vec![text("0"), array(vec![text("a"), text("b")])]),
        );
        assert_eq!(
            scan.rows,
            vec![vec![Cell::text("a")], vec![Cell::text("b")]]
        );

        let hgetall = result_for(
            &["HGETALL".into()],
            &array(vec![text("f1"), text("v1"), text("f2"), text("v2")]),
        );
        assert_eq!(
            hgetall.rows,
            vec![
                vec![Cell::text("f1"), Cell::text("v1")],
                vec![Cell::text("f2"), Cell::text("v2")]
            ]
        );

        let zrange = result_for(
            &["ZRANGE".into(), "k".into(), "WITHSCORES".into()],
            &array(vec![text("m1"), text("1.5"), text("m2"), text("2")]),
        );
        assert_eq!(zrange.columns.len(), 2);
        assert_eq!(zrange.columns[1].kind, ColumnKind::Number);
        assert_eq!(
            zrange.rows,
            vec![
                vec![Cell::text("m1"), Cell::text("1.5")],
                vec![Cell::text("m2"), Cell::text("2")]
            ]
        );
    }

    #[test]
    fn maps_key_values_for_every_type() {
        let string = key_rows("string", &text("hello"));
        assert_eq!(string, vec![vec![Cell::text("hello")]]);
        assert!(key_rows("string", &Value::Nil).is_empty());

        let hash = key_rows("hash", &array(vec![text("a"), text("1")]));
        assert_eq!(hash, vec![vec![Cell::text("a"), Cell::text("1")]]);
        assert_eq!(key_columns("hash").len(), 2);

        let list = key_rows("list", &array(vec![text("x"), text("y")]));
        assert_eq!(
            list,
            vec![
                vec![Cell::text("0"), Cell::text("x")],
                vec![Cell::text("1"), Cell::text("y")]
            ]
        );
        assert_eq!(key_columns("list")[0].kind, ColumnKind::Number);

        let set = key_rows("set", &array(vec![text("m")]));
        assert_eq!(set, vec![vec![Cell::text("m")]]);

        let zset = key_rows("zset", &array(vec![text("m"), text("1.5")]));
        assert_eq!(zset, vec![vec![Cell::text("m"), Cell::text("1.5")]]);
        assert_eq!(key_columns("zset")[1].kind, ColumnKind::Number);

        let stream = key_rows(
            "stream",
            &array(vec![array(vec![
                text("1-0"),
                array(vec![text("f"), text("v")]),
            ])]),
        );
        assert_eq!(
            stream,
            vec![vec![Cell::text("1-0"), Cell::text("{\"f\":\"v\"}")]]
        );
        assert_eq!(key_columns("stream").len(), 2);

        assert!(key_rows("none", &Value::Nil).is_empty());
    }

    #[test]
    fn escapes_stream_json_fields() {
        let rows = key_rows(
            "stream",
            &array(vec![array(vec![
                text("2-0"),
                array(vec![text("quote"), text("a\"b\n")]),
            ])]),
        );
        assert_eq!(
            rows,
            vec![vec![
                Cell::text("2-0"),
                Cell::text("{\"quote\":\"a\\\"b\\n\"}")
            ]]
        );
    }

    #[test]
    fn denies_dangerous_commands_even_if_readonly() {
        assert!(denied_command("KEYS"));
        assert!(denied_command("keys"));
        assert!(denied_command("CONFIG"));
        assert!(denied_command("EVAL"));
        assert!(!denied_command("GET"));
        assert!(!denied_command("SCAN"));
    }
}
