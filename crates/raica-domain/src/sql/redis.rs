use std::ops::Range;

const READ_COMMANDS: &[&str] = &[
    "GET",
    "MGET",
    "GETRANGE",
    "GETBIT",
    "STRLEN",
    "EXISTS",
    "TYPE",
    "TTL",
    "PTTL",
    "EXPIRETIME",
    "PEXPIRETIME",
    "SCAN",
    "HGET",
    "HMGET",
    "HGETALL",
    "HKEYS",
    "HVALS",
    "HLEN",
    "HSCAN",
    "HSTRLEN",
    "HEXISTS",
    "LLEN",
    "LRANGE",
    "LINDEX",
    "LPOS",
    "SSCAN",
    "SMEMBERS",
    "SCARD",
    "SISMEMBER",
    "SMISMEMBER",
    "SRANDMEMBER",
    "ZSCORE",
    "ZMSCORE",
    "ZRANGE",
    "ZRANGEBYSCORE",
    "ZRANGEBYLEX",
    "ZREVRANGE",
    "ZREVRANGEBYSCORE",
    "ZREVRANGEBYLEX",
    "ZCARD",
    "ZCOUNT",
    "ZRANK",
    "ZREVRANK",
    "ZSCAN",
    "ZLEXCOUNT",
    "XLEN",
    "XRANGE",
    "XREVRANGE",
    "XREAD",
    "XPENDING",
    "XINFO",
    "BITCOUNT",
    "BITPOS",
    "PFCOUNT",
    "GEOPOS",
    "GEODIST",
    "GEOHASH",
    "GEOSEARCH",
    "RANDOMKEY",
    "DBSIZE",
    "TIME",
    "LASTSAVE",
];

const OBJECT_READS: &[&str] = &["ENCODING", "REFCOUNT", "IDLETIME", "FREQ"];

const DESTRUCTIVE_COMMANDS: &[&str] = &[
    "DEL",
    "UNLINK",
    "FLUSHALL",
    "FLUSHDB",
    "SHUTDOWN",
    "MIGRATE",
    "RESTORE",
    "RENAME",
    "RENAMENX",
    "MOVE",
    "SWAPDB",
    "EVAL",
    "EVALSHA",
    "EVAL_RO",
    "EVALSHA_RO",
    "FCALL",
    "FCALL_RO",
    "FUNCTION",
    "SCRIPT",
    "DEBUG",
    "CONFIG",
    "ACL",
    "CLIENT",
    "MONITOR",
    "SUBSCRIBE",
    "PSUBSCRIBE",
    "MULTI",
    "EXEC",
    "DISCARD",
    "WATCH",
    "SORT",
    "BITOP",
    "COPY",
    "GETDEL",
    "MSET",
    "MSETNX",
    "XGROUP",
    "PFMERGE",
    "ZUNIONSTORE",
    "ZINTERSTORE",
    "SINTERSTORE",
    "SUNIONSTORE",
    "SDIFFSTORE",
    "GEOSEARCHSTORE",
    "KEYS",
];

pub fn redis_reads(text: &str) -> bool {
    parse_line(text).is_some_and(|args| read_command(&args))
}

pub(super) fn redis_switches_database(text: &str) -> bool {
    if text.contains(['"', '\'']) {
        return false;
    }
    let Some(args) = parse_line(text) else {
        return false;
    };
    let [command, database] = args.as_slice() else {
        return false;
    };
    command.eq_ignore_ascii_case("SELECT")
        && !database.is_empty()
        && database.bytes().all(|byte| byte.is_ascii_digit())
        && database.parse::<u32>().is_ok()
}

pub(super) fn redis_destructive(text: &str) -> bool {
    let Some(args) = parse_line(text) else {
        return false;
    };
    let Some(command) = args.first() else {
        return false;
    };
    DESTRUCTIVE_COMMANDS.contains(&command.to_ascii_uppercase().as_str())
}

pub(super) fn redis_statements(script: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for line in script.split('\n') {
        let end = start + line.len();
        let raw = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !trimmed.starts_with('#') {
            let offset = raw.len() - raw.trim_start().len();
            let from = start + offset;
            let to = from + trimmed.len();
            ranges.push(from..to);
        }
        start = end + 1;
    }
    ranges
}

pub(super) fn parse_line(text: &str) -> Option<Vec<String>> {
    if text.contains(['\n', '\r']) {
        return None;
    }
    let mut args = Vec::new();
    let mut chars = text.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let Some(&first) = chars.peek() else {
            break;
        };
        if first == ';' || first == '#' {
            return None;
        }
        if first == '-' {
            let mut look = chars.clone();
            look.next();
            if look.peek() == Some(&'-') {
                return None;
            }
        }
        let mut arg = String::new();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                break;
            }
            if c == ';' {
                return None;
            }
            chars.next();
            if c == '"' || c == '\'' {
                let mut closed = false;
                while let Some(ch) = chars.next() {
                    if ch == '\\' {
                        let escaped = chars.next()?;
                        arg.push(match escaped {
                            'n' => '\n',
                            'r' => '\r',
                            't' => '\t',
                            'b' => '\u{8}',
                            'a' => '\u{7}',
                            other => other,
                        });
                    } else if ch == c {
                        closed = true;
                        break;
                    } else {
                        arg.push(ch);
                    }
                }
                if !closed {
                    return None;
                }
            } else {
                arg.push(c);
            }
        }
        args.push(arg);
    }
    (!args.is_empty()).then_some(args)
}

fn read_command(args: &[String]) -> bool {
    let Some((command, rest)) = args.split_first() else {
        return false;
    };
    let command = command.to_ascii_uppercase();
    match command.as_str() {
        "OBJECT" => rest
            .first()
            .is_some_and(|sub| OBJECT_READS.contains(&sub.to_ascii_uppercase().as_str())),
        "MEMORY" => rest
            .first()
            .is_some_and(|sub| sub.eq_ignore_ascii_case("USAGE")),
        _ => READ_COMMANDS.contains(&command.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redis_reads_accepts_only_allowlisted_single_commands() {
        for statement in [
            "GET key",
            "get \"a b\"",
            "MGET a b c",
            "SCAN 0 MATCH user:* COUNT 10",
            "HGETALL hash",
            "LRANGE list 0 -1",
            "ZRANGE z 0 10",
            "ZREVRANGEBYSCORE z +inf -inf",
            "XRANGE stream - +",
            "XINFO STREAM stream",
            "XPENDING stream group",
            "TTL key",
            "TYPE key",
            "EXISTS a b",
            "STRLEN key",
            "OBJECT ENCODING key",
            "OBJECT refcount key",
            "MEMORY USAGE key",
            "BITCOUNT key",
            "GEOHASH key member",
            "GEOSEARCH key FROMMEMBER m BYRADIUS 1 km",
            "RANDOMKEY",
            "DBSIZE",
            "TIME",
            "LASTSAVE",
            "  GET key",
            "GET 'key;with:semicolon'",
        ] {
            assert!(redis_reads(statement), "{statement}");
            assert!(parse_line(statement).is_some(), "{statement}");
        }
    }

    #[test]
    fn redis_reads_rejects_every_write_admin_and_multi_command_form() {
        for statement in [
            "SET key value",
            "DEL key",
            "INCR counter",
            "EXPIRE key 10",
            "PERSIST key",
            "RENAME a b",
            "MOVE a 1",
            "SELECT 1",
            "PING",
            "INFO",
            "COMMAND",
            "CONFIG GET *",
            "CONFIG SET maxmemory 1",
            "CLIENT LIST",
            "ACL LIST",
            "EVAL \"return 1\" 0",
            "EVALSHA abc 0",
            "FCALL f 0",
            "FUNCTION LIST",
            "SCRIPT LOAD \"return 1\"",
            "MULTI",
            "EXEC",
            "DISCARD",
            "WATCH key",
            "DEBUG SLEEP 1",
            "MONITOR",
            "SUBSCRIBE ch",
            "PSUBSCRIBE ch",
            "KEYS *",
            "SORT key STORE out",
            "BITOP AND dst a b",
            "COPY a b",
            "RENAME a b",
            "FLUSHALL",
            "FLUSHDB",
            "SHUTDOWN",
            "MIGRATE host 6379 key 0 1000",
            "RESTORE key 0 payload",
            "GETDEL key",
            "GETEX key",
            "HSET h f v",
            "LPUSH l v",
            "ZADD z 1 m",
            "SADD s m",
            "XADD stream * f v",
            "XDEL stream id",
            "XTRIM stream MAXLEN 1",
            "XGROUP CREATE stream g 0",
            "PFADD key a",
            "PFMERGE dst a",
            "GEOADD key 1 2 m",
            "GEOSEARCHSTORE dst src FROMMEMBER m BYRADIUS 1 km",
            "ZUNIONSTORE dst 2 a b",
            "WAIT 1 100",
            "WAITAOF 1 100",
            "OBJECT HELP",
            "OBJECT",
            "MEMORY STATS",
            "GET key\nSET other value",
            "GET key\r\nSET other value",
            "GET key\n",
            "GET key; DEL other",
            "GET key ; DEL other",
            "SET key \"value\"",
            "SET \"key\" value",
            "-- comment GET key",
            "# comment GET key",
            "GET key # comment",
            "GET key -- comment",
            "",
            "   ",
            "GET \"unterminated",
        ] {
            assert!(!redis_reads(statement), "{statement}");
        }
    }

    #[test]
    fn redis_finds_and_parses_quoted_arguments() {
        assert_eq!(
            parse_line(r#"SET "a b" 'c\'d' "e\nf" tail"#),
            Some(vec![
                "SET".to_string(),
                "a b".to_string(),
                "c'd".to_string(),
                "e\nf".to_string(),
                "tail".to_string()
            ])
        );
        assert_eq!(parse_line("GET;SET"), None);
        assert_eq!(
            parse_line("GET \"a;b\""),
            Some(vec!["GET".into(), "a;b".into()])
        );
        assert_eq!(
            parse_line("GET \"a\"b"),
            Some(vec!["GET".into(), "ab".into()])
        );
    }

    #[test]
    fn redis_switches_database_only_with_one_non_negative_select() {
        for statement in ["SELECT 0", "select 2", "SELECT 15"] {
            assert!(redis_switches_database(statement), "{statement}");
        }
        for statement in [
            "SELECT",
            "SELECT -1",
            "SELECT 1 2",
            "SELECT x",
            "SELECT \"1\"",
            "SELECT 1;",
            "SELECT 1; GET a",
            "SELECT 1\n",
            "GET key",
            "",
        ] {
            assert!(!redis_switches_database(statement), "{statement}");
        }
    }

    #[test]
    fn redis_splits_scripts_by_line_and_skips_blanks_and_comments() {
        let script = "GET a\n\n# note\n  SET b c\r\n  HGETALL h  \n";
        let found: Vec<&str> = redis_statements(script)
            .into_iter()
            .map(|range| &script[range])
            .collect();
        assert_eq!(found, ["GET a", "SET b c", "HGETALL h"]);
    }
}
