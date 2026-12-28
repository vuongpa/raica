use std::{ops::Range, str::FromStr};

use serde_json::{Map, Value};

pub const FIND_KEYS: [&str; 7] = [
    "collection",
    "filter",
    "projection",
    "sort",
    "limit",
    "skip",
    "maxTimeMS",
];

pub const AGGREGATE_KEYS: [&str; 3] = ["collection", "pipeline", "maxTimeMS"];

pub const READ_STAGES: [&str; 27] = [
    "$match",
    "$project",
    "$group",
    "$sort",
    "$limit",
    "$skip",
    "$unwind",
    "$lookup",
    "$addFields",
    "$set",
    "$count",
    "$facet",
    "$bucket",
    "$bucketAuto",
    "$replaceRoot",
    "$replaceWith",
    "$sample",
    "$sortByCount",
    "$geoNear",
    "$redact",
    "$indexStats",
    "$collStats",
    "$densify",
    "$fill",
    "$documents",
    "$unionWith",
    "$graphLookup",
];

pub const FILTER_OPERATORS: [&str; 20] = [
    "$eq",
    "$ne",
    "$gt",
    "$gte",
    "$lt",
    "$lte",
    "$in",
    "$nin",
    "$all",
    "$elemMatch",
    "$exists",
    "$type",
    "$size",
    "$mod",
    "$regex",
    "$not",
    "$and",
    "$or",
    "$nor",
    "$expr",
];

const BLOCKED_KEYS: [&str; 10] = [
    "$where",
    "$function",
    "$accumulator",
    "$eval",
    "$out",
    "$merge",
    "$changeStream",
    "$currentOp",
    "$listSessions",
    "$listLocalSessions",
];

const DESTRUCTIVE_COMMANDS: [&str; 8] = [
    "delete",
    "drop",
    "remove",
    "dropDatabase",
    "killOp",
    "shutdown",
    "renameCollection",
    "createUser",
];

pub fn mongo_reads(text: &str) -> bool {
    let Some(value) = parse(text) else {
        return false;
    };
    if has_blocked(&value) {
        return false;
    }
    let Some(object) = value.as_object() else {
        return false;
    };
    if object.contains_key("pipeline") {
        aggregate_ok(object)
    } else {
        find_ok(object)
    }
}

pub fn mongo_filter_reads(filter: &str) -> bool {
    let trimmed = filter.trim();
    if trimmed.is_empty() {
        return true;
    }
    match parse(trimmed) {
        Some(value @ Value::Object(_)) => !has_blocked(&value),
        _ => false,
    }
}

pub fn mongo_pipeline_reads(pipeline: &str) -> bool {
    let trimmed = pipeline.trim();
    if trimmed.is_empty() {
        return false;
    }
    match parse(trimmed) {
        Some(value @ Value::Array(_)) => !has_blocked(&value) && pipeline_value_ok(&value),
        _ => false,
    }
}

const SKIP_WARN: u64 = 10_000;

pub fn mongo_large_skip(text: &str) -> Option<u64> {
    let Some(Value::Object(object)) = parse(text) else {
        return None;
    };
    let mut skips = Vec::new();
    if let Some(value) = object.get("skip").and_then(Value::as_u64) {
        skips.push(value);
    }
    if let Some(Value::Array(stages)) = object.get("pipeline") {
        for stage in stages.iter().filter_map(Value::as_object) {
            if let Some(value) = stage.get("$skip").and_then(Value::as_u64) {
                skips.push(value);
            }
        }
    }
    skips.into_iter().max().filter(|value| *value > SKIP_WARN)
}

pub(super) fn mongo_one_statement(text: &str) -> bool {
    matches!(parse(text), Some(Value::Object(_)))
}

pub(super) fn mongo_statements(script: &str) -> Vec<Range<usize>> {
    let trimmed = script.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let start = script.len() - script.trim_start().len();
    let end = script.trim_end().len();
    std::iter::once(start..end).collect()
}

pub(super) fn mongo_destructive(text: &str) -> bool {
    if let Some(Value::Object(object)) = parse(text) {
        if object
            .keys()
            .any(|key| DESTRUCTIVE_COMMANDS.contains(&key.as_str()))
        {
            return true;
        }
        return has_write_stage(&Value::Object(object));
    }
    let head = text
        .trim_start()
        .split(|c: char| c.is_whitespace() || matches!(c, '{' | '[' | '"'))
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    DESTRUCTIVE_COMMANDS.contains(&head.as_str())
}

fn parse(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    Value::from_str(trimmed).ok()
}

fn has_blocked(value: &Value) -> bool {
    match value {
        Value::Object(object) => object
            .iter()
            .any(|(key, nested)| BLOCKED_KEYS.contains(&key.as_str()) || has_blocked(nested)),
        Value::Array(items) => items.iter().any(has_blocked),
        _ => false,
    }
}

fn has_write_stage(value: &Value) -> bool {
    match value {
        Value::Object(object) => object.iter().any(|(key, nested)| {
            matches!(key.as_str(), "$out" | "$merge") || has_write_stage(nested)
        }),
        Value::Array(items) => items.iter().any(has_write_stage),
        _ => false,
    }
}

fn collection_ok(object: &Map<String, Value>) -> bool {
    object
        .get("collection")
        .and_then(Value::as_str)
        .is_some_and(|name| !name.trim().is_empty())
}

fn bounded_count(object: &Map<String, Value>, key: &str) -> bool {
    match object.get(key) {
        None => true,
        Some(Value::Number(number)) => number
            .as_u64()
            .is_some_and(|value| value <= u32::MAX as u64),
        Some(_) => false,
    }
}

fn find_ok(object: &Map<String, Value>) -> bool {
    if !collection_ok(object) {
        return false;
    }
    if object.keys().any(|key| !FIND_KEYS.contains(&key.as_str())) {
        return false;
    }
    ["filter", "projection", "sort"]
        .iter()
        .all(|key| object.get(*key).is_none_or(|value| value.is_object()))
        && ["limit", "skip", "maxTimeMS"]
            .iter()
            .all(|key| bounded_count(object, key))
}

fn aggregate_ok(object: &Map<String, Value>) -> bool {
    if !collection_ok(object) {
        return false;
    }
    if object
        .keys()
        .any(|key| !AGGREGATE_KEYS.contains(&key.as_str()))
    {
        return false;
    }
    object.get("pipeline").is_some_and(pipeline_value_ok) && bounded_count(object, "maxTimeMS")
}

fn pipeline_value_ok(value: &Value) -> bool {
    let Some(stages) = value.as_array() else {
        return false;
    };
    stages.iter().all(stage_ok)
}

fn stage_ok(stage: &Value) -> bool {
    let Some(object) = stage.as_object() else {
        return false;
    };
    if object.len() != 1 {
        return false;
    }
    let Some((name, body)) = object.iter().next() else {
        return false;
    };
    if !READ_STAGES.contains(&name.as_str()) {
        return false;
    }
    match name.as_str() {
        "$lookup" => match body {
            Value::Object(lookup) => lookup.get("pipeline").is_none_or(pipeline_value_ok),
            _ => false,
        },
        "$unionWith" => match body {
            Value::String(collection) => !collection.trim().is_empty(),
            Value::Object(union) => union.get("pipeline").is_none_or(pipeline_value_ok),
            _ => false,
        },
        "$facet" => match body {
            Value::Object(facets) => facets.values().all(pipeline_value_ok),
            _ => false,
        },
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mongo_reads_accepts_one_find_or_read_pipeline() {
        for statement in [
            r#"{"collection":"users"}"#,
            r#"{"collection":"users","filter":{"name":"a"}}"#,
            r#"{"collection":"users","filter":{"$expr":{"$gt":["$a",1]}},"projection":{"_id":0},"sort":{"a":-1},"limit":10,"skip":5}"#,
            r#"{"collection":"users","maxTimeMS":100}"#,
            r#"{"collection":"users","filter":{"a":1},"maxTimeMS":4294967295}"#,
            r#"{"collection":"orders","pipeline":[{"$match":{"x":1}}],"maxTimeMS":250}"#,
            r#"{"collection":"orders","pipeline":[{"$match":{"x":1}},{"$group":{"_id":"$k","n":{"$sum":1}}}]}"#,
            r#"{"collection":"orders","pipeline":[{"$lookup":{"from":"users","localField":"u","foreignField":"_id","as":"user","pipeline":[{"$match":{"ok":true}}]}}]}"#,
            r#"{"collection":"orders","pipeline":[{"$facet":{"a":[{"$match":{"x":1}}],"b":[{"$count":"n"}]}}]}"#,
            r#"{"collection":"orders","pipeline":[{"$unionWith":{"collection":"archive","pipeline":[{"$match":{"x":1}}]}}]}"#,
            r#"{"collection":"orders","pipeline":[{"$redact":"$$KEEP"},{"$documents":[{"a":1}]}]}"#,
        ] {
            assert!(mongo_reads(statement), "{statement}");
        }
    }

    #[test]
    fn the_suggested_vocabulary_is_vocabulary_the_guard_allows() {
        for stage in READ_STAGES {
            let mut body = Map::new();
            body.insert(stage.to_string(), Value::Object(Map::new()));
            assert!(stage_ok(&Value::Object(body)), "{stage}");
        }
        for operator in FILTER_OPERATORS {
            let statement = format!(r#"{{"collection":"c","filter":{{"{operator}":1}}}}"#);
            assert!(!BLOCKED_KEYS.contains(&operator), "{operator}");
            assert!(mongo_reads(&statement), "{statement}");
        }
    }

    #[test]
    fn mongo_reads_rejects_raw_commands_arrays_and_writes() {
        for statement in [
            "",
            "   ",
            "[]",
            "[{\"collection\":\"c\"}]",
            r#"{"find":"users","filter":{}}"#,
            r#"{"collection":"","filter":{}}"#,
            r#"{"collection":"c"} {"collection":"d"}"#,
            r#"{"collection":"c","filter":[]}"#,
            r#"{"collection":"c","limit":-1}"#,
            r#"{"collection":"c","limit":"1"}"#,
            r#"{"collection":"c","skip":1.5}"#,
            r#"{"collection":"c","maxTimeMS":-1}"#,
            r#"{"collection":"c","maxTimeMS":"100"}"#,
            r#"{"collection":"c","maxTimeMS":1.5}"#,
            r#"{"collection":"c","pipeline":[{"$match":{}}],"maxTimeMS":-1}"#,
            r#"{"collection":"c","update":{"$set":{"a":1}}}"#,
            r#"{"collection":"c","delete":{}}"#,
            r#"{"collection":"c","command":"ping"}"#,
            r#"{"collection":"c","pipeline":[],"filter":{}}"#,
            r#"{"collection":"c","pipeline":{}}"#,
            r#"{"collection":"c","pipeline":[{"$out":"x"}]}"#,
            r#"{"collection":"c","pipeline":[{"$merge":{"into":"x"}}]}"#,
            r#"{"collection":"c","pipeline":[{"$match":{"x":1}},{"$out":"x"}]}"#,
            r#"{"collection":"c","pipeline":[{"$lookup":{"from":"u","as":"u","pipeline":[{"$out":"x"}]}}]}"#,
            r#"{"collection":"c","pipeline":[{"$facet":{"a":[{"$merge":{"into":"x"}}]}}]}"#,
            r#"{"collection":"c","pipeline":[{"$unionWith":{"collection":"u","pipeline":[{"$out":"x"}]}}]}"#,
            r#"{"collection":"c","pipeline":[{"$changeStream":{}}]}"#,
            r#"{"collection":"c","pipeline":[{"$match":{"x":1},"$limit":1}]}"#,
            r#"{"collection":"c","filter":{"$where":"this.a == 1"}}"#,
            r#"{"collection":"c","filter":{"$expr":{"$function":{"body":"function(){return true}"}}}}"#,
            r#"{"collection":"c","pipeline":[{"$group":{"_id":null,"x":{"$accumulator":{}}}}]}"#,
            r#"{"collection":"c","filter":{"nested":{"$eval":"return 1"}}}"#,
            r#"{"collection":"c","filter":{"$out":"x"}}"#,
            r#"{"collection":"c",}#"#,
        ] {
            assert!(!mongo_reads(statement), "{statement}");
        }
    }

    #[test]
    fn mongo_reads_checks_keys_at_every_depth() {
        for statement in [
            r#"{"collection":"c","filter":{"$where":"true"}}"#,
            r#"{"collection":"c","filter":{"$and":[{"a":{"$where":"true"}}]}}"#,
            r#"{"collection":"c","filter":{"$expr":{"$function":{"body":"x"}}}}"#,
            r#"{"collection":"c","filter":{"$and":[{"$or":[{"$accumulator":{}}]}]}}"#,
            r#"{"collection":"c","filter":{"a":{"b":{"$eval":"x"}}}}"#,
            r#"{"collection":"c","pipeline":[{"$lookup":{"from":"u","as":"u","pipeline":[{"$match":{"$where":"x"}}]}}]}"#,
        ] {
            assert!(!mongo_reads(statement), "{statement}");
        }
    }

    #[test]
    fn mongo_filter_reads_accepts_empty_and_plain_objects_only() {
        for filter in [
            "",
            "   ",
            "{}",
            r#"{"name":"a","age":{"$gt":1}}"#,
            r#"{"$and":[{"a":1},{"b":{"$in":[1,2]}}]}"#,
        ] {
            assert!(mongo_filter_reads(filter), "{filter}");
        }
        for filter in [
            "[]",
            "null",
            "not json",
            r#"{"$where":"true"}"#,
            r#"{"$and":[{"a":{"$function":{"body":"x"}}}]}"#,
            r#"{"x":{"y":{"$accumulator":{}}}}"#,
            r#"{"a":{"$expr":{"$eval":"x"}}}"#,
            r#"{"$out":"x"}"#,
            r#"{"$merge":"x"}"#,
            r#"{"a":1} {"b":2}"#,
        ] {
            assert!(!mongo_filter_reads(filter), "{filter}");
        }
    }

    #[test]
    fn mongo_pipeline_reads_accepts_only_read_stages() {
        for pipeline in [
            "[]",
            r#"[{"$match":{"a":1}}]"#,
            r#"[{"$match":{"a":1}},{"$project":{"_id":0}},{"$sort":{"a":1}},{"$limit":3},{"$skip":1}]"#,
            r#"[{"$lookup":{"from":"u","as":"u","pipeline":[{"$match":{"x":1}}]}}]"#,
            r#"[{"$facet":{"a":[{"$count":"n"}]}}]"#,
            r#"[{"$unionWith":{"collection":"u"}}]"#,
            r#"[{"$graphLookup":{"from":"u","startWith":"$a","connectFromField":"a","connectToField":"b","as":"x"}}]"#,
        ] {
            assert!(mongo_pipeline_reads(pipeline), "{pipeline}");
        }
        for pipeline in [
            "",
            "{}",
            r#"[{}]"#,
            r#"[{"$match":{"a":1},"$limit":1}]"#,
            r#"[{"$out":"x"}]"#,
            r#"[{"$merge":{"into":"x"}}]"#,
            r#"[{"$changeStream":{}}]"#,
            r#"[{"$facet":{"a":[{"$out":"x"}]}}]"#,
            r#"[{"$lookup":{"from":"u","as":"u","pipeline":[{"$merge":"x"}]}}]"#,
            r#"[{"$group":{"_id":null,"x":{"$accumulator":{}}}}]"#,
            r#"[{"$match":{"$where":"x"}}]"#,
            r#"[{"$unknown":{}}]"#,
            r#"[{"$match":{}},{"$project":{"$where":"x"}}]"#,
        ] {
            assert!(!mongo_pipeline_reads(pipeline), "{pipeline}");
        }
    }

    #[test]
    fn a_skip_past_the_warning_threshold_is_reported() {
        assert_eq!(
            mongo_large_skip(r#"{"collection":"c","skip":25000}"#),
            Some(25_000)
        );
        assert_eq!(
            mongo_large_skip(
                r#"{"collection":"c","pipeline":[{"$sort":{"a":1}},{"$skip":90000},{"$limit":10}]}"#
            ),
            Some(90_000)
        );
        for quiet in [
            r#"{"collection":"c","skip":500}"#,
            r#"{"collection":"c","skip":10000}"#,
            r#"{"collection":"c","pipeline":[{"$skip":10000}]}"#,
            r#"{"collection":"c","skip":"25000"}"#,
            r#"{"collection":"c","filter":{"skip":25000}}"#,
            "not json",
        ] {
            assert_eq!(mongo_large_skip(quiet), None, "{quiet}");
        }
    }
}
