use std::collections::HashSet;

use raica_ui::{TreeNode, theme::Tone};
use serde_json::Value;

const PREVIEW: usize = 160;

const WRAPPERS: &[(&str, &str)] = &[
    ("{\"$oid\":", "objectId"),
    ("{\"$symbol\":", "symbol"),
    ("{\"$undefined\":", "undefined"),
    ("{\"$minKey\":", "minKey"),
    ("{\"$maxKey\":", "maxKey"),
    ("{\"$timestamp\":", "timestamp"),
    ("{\"$binary\":", "binary"),
    ("{\"$numberDecimal\":", "decimal"),
    ("{\"$date\":", "date"),
    ("{\"$regularExpression\":", "regex"),
    ("{\"$code\":", "javascript"),
    ("{\"$dbPointer\":", "dbPointer"),
];

pub struct DocNode {
    pub id: String,
    pub label: String,
    pub type_name: &'static str,
    pub value: String,
    pub expandable: bool,
    pub expanded: bool,
    pub children: Vec<DocNode>,
}

pub struct Document {
    pub nodes: Vec<DocNode>,
    pub truncated: HashSet<String>,
}

impl Document {
    pub fn empty() -> Self {
        Self {
            nodes: Vec::new(),
            truncated: HashSet::new(),
        }
    }
}

pub fn parse(text: &str) -> Option<Value> {
    let text = text.trim_start();
    if !text.starts_with('{') && !text.starts_with('[') {
        return None;
    }
    serde_json::from_str(text).ok()
}

pub fn type_tag(text: &str) -> Option<&'static str> {
    let text = text.trim_start();
    match text.chars().next()? {
        '{' => Some(
            WRAPPERS
                .iter()
                .find(|(prefix, _)| text.starts_with(prefix))
                .map_or("object", |(_, name)| *name),
        ),
        '[' => Some("array"),
        '"' => Some("string"),
        't' | 'f' if text == "true" || text == "false" => Some("bool"),
        'n' if text == "null" => Some("null"),
        '-' | '0'..='9' => Some("number"),
        _ => None,
    }
}

pub fn build(value: &Value, full: &HashSet<String>) -> Document {
    let mut truncated = HashSet::new();
    let nodes = match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| build_node(key, value, key, 0, full, &mut truncated))
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, value)| {
                let label = index.to_string();
                build_node(&label, value, &label, 0, full, &mut truncated)
            })
            .collect(),
        _ => Vec::new(),
    };
    Document { nodes, truncated }
}

fn build_node(
    label: &str,
    value: &Value,
    id: &str,
    depth: usize,
    full: &HashSet<String>,
    truncated: &mut HashSet<String>,
) -> DocNode {
    if let Some(node) = extended(label, value, id, depth, full, truncated) {
        return node;
    }
    let (type_name, children) = match value {
        Value::Object(map) => (
            "object",
            map.iter()
                .map(|(key, value)| {
                    build_node(key, value, &join(id, key), depth + 1, full, truncated)
                })
                .collect(),
        ),
        Value::Array(items) => (
            "array",
            items
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    let label = index.to_string();
                    build_node(&label, value, &join(id, &label), depth + 1, full, truncated)
                })
                .collect(),
        ),
        Value::String(_) => ("string", Vec::new()),
        Value::Number(_) => ("number", Vec::new()),
        Value::Bool(_) => ("bool", Vec::new()),
        Value::Null => ("null", Vec::new()),
    };
    let (value, _) = match value {
        Value::String(text) => preview(text, id, full, truncated),
        Value::Number(number) => (number.to_string(), false),
        Value::Bool(flag) => (flag.to_string(), false),
        Value::Null => (String::new(), false),
        _ => (String::new(), false),
    };
    let expandable = !children.is_empty();
    DocNode {
        id: id.to_string(),
        label: label.to_string(),
        type_name,
        value,
        expandable,
        expanded: depth == 0 && expandable,
        children,
    }
}

fn extended(
    label: &str,
    value: &Value,
    id: &str,
    depth: usize,
    full: &HashSet<String>,
    truncated: &mut HashSet<String>,
) -> Option<DocNode> {
    let Value::Object(map) = value else {
        return None;
    };
    if let Some(code) = map.get("$code").and_then(Value::as_str) {
        let children = map
            .get("$scope")
            .map(|scope| {
                vec![build_node(
                    "scope",
                    scope,
                    &join(id, "scope"),
                    depth + 1,
                    full,
                    truncated,
                )]
            })
            .unwrap_or_default();
        let (value, _) = preview(code, id, full, truncated);
        let expandable = !children.is_empty();
        return Some(DocNode {
            id: id.to_string(),
            label: label.to_string(),
            type_name: "javascript",
            value,
            expandable,
            expanded: depth == 0 && expandable,
            children,
        });
    }
    let mut entries = map.iter();
    let (key, body) = entries.next()?;
    if entries.next().is_some() {
        return None;
    }
    let (type_name, text) = match key.as_str() {
        "$oid" => ("objectId", body.as_str()?.to_string()),
        "$symbol" => ("symbol", body.as_str()?.to_string()),
        "$undefined" => ("undefined", String::new()),
        "$minKey" => ("minKey", String::new()),
        "$maxKey" => ("maxKey", String::new()),
        "$timestamp" => ("timestamp", compact(body)),
        "$binary" => (
            "binary",
            body.get("base64").and_then(Value::as_str)?.to_string(),
        ),
        "$numberDecimal" => ("decimal", body.as_str()?.to_string()),
        "$date" => (
            "date",
            match body {
                Value::String(text) => text.clone(),
                other => compact(other),
            },
        ),
        "$regularExpression" => {
            let pattern = body.get("pattern").and_then(Value::as_str).unwrap_or("");
            let options = body.get("options").and_then(Value::as_str).unwrap_or("");
            let mut text = format!("/{pattern}");
            if !options.is_empty() {
                text.push_str(&format!("/{options}"));
            }
            ("regex", text)
        }
        "$dbPointer" => {
            let namespace = body.get("$ref").and_then(Value::as_str).unwrap_or("");
            let id = match body.get("$id") {
                Some(Value::String(id)) => id.clone(),
                Some(other) => compact(other),
                None => String::new(),
            };
            ("dbPointer", format!("{namespace} · {id}"))
        }
        _ => return None,
    };
    let (value, _) = preview(&text, id, full, truncated);
    Some(DocNode {
        id: id.to_string(),
        label: label.to_string(),
        type_name,
        value,
        expandable: false,
        expanded: false,
        children: Vec::new(),
    })
}

fn preview(
    value: &str,
    id: &str,
    full: &HashSet<String>,
    truncated: &mut HashSet<String>,
) -> (String, bool) {
    if full.contains(id) || value.chars().count() <= PREVIEW {
        return (value.to_string(), false);
    }
    truncated.insert(id.to_string());
    let cut: String = value.chars().take(PREVIEW).collect();
    (format!("{cut}…"), true)
}

fn join(id: &str, key: &str) -> String {
    format!("{id}.{key}")
}

fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

pub fn tree_nodes(nodes: &[DocNode]) -> Vec<TreeNode> {
    nodes
        .iter()
        .map(|node| {
            let mut tree = TreeNode::new(node.id.clone(), node.label.clone())
                .tag(node.type_name, Tone::Neutral);
            if !node.value.is_empty() {
                tree = tree.detail(node.value.clone());
            }
            if node.expandable {
                tree = tree.expandable(node.expanded);
            }
            tree.children(tree_nodes(&node.children))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str, full: &HashSet<String>) -> Document {
        match parse(text) {
            Some(value) => build(&value, full),
            None => Document::empty(),
        }
    }

    #[test]
    fn parse_accepts_objects_and_arrays_only() {
        assert!(parse("{\"a\":1}").is_some());
        assert!(parse("[1,2]").is_some());
        assert!(parse("\"text\"").is_none());
        assert!(parse("5").is_none());
        assert!(parse("Document({\"a\": 1})").is_none());
        assert!(parse("{oops").is_none());
    }

    #[test]
    fn type_tags_name_scalars_and_wrappers() {
        assert_eq!(type_tag("{\"a\":1}"), Some("object"));
        assert_eq!(type_tag("[1]"), Some("array"));
        assert_eq!(type_tag("\"hi\""), Some("string"));
        assert_eq!(type_tag("true"), Some("bool"));
        assert_eq!(type_tag("false"), Some("bool"));
        assert_eq!(type_tag("-1.5"), Some("number"));
        assert_eq!(type_tag("null"), Some("null"));
        assert_eq!(type_tag("Document({\"a\":1})"), None);
        assert_eq!(type_tag("{\"$oid\":\"x\"}"), Some("objectId"));
        assert_eq!(type_tag("{\"$symbol\":\"s\"}"), Some("symbol"));
        assert_eq!(type_tag("{\"$undefined\":true}"), Some("undefined"));
        assert_eq!(type_tag("{\"$minKey\":1}"), Some("minKey"));
        assert_eq!(type_tag("{\"$maxKey\":1}"), Some("maxKey"));
        assert_eq!(
            type_tag("{\"$timestamp\":{\"t\":1,\"i\":2}}"),
            Some("timestamp")
        );
        assert_eq!(
            type_tag("{\"$binary\":{\"base64\":\"AA==\",\"subType\":\"00\"}}"),
            Some("binary")
        );
        assert_eq!(type_tag("{\"$numberDecimal\":\"1.5\"}"), Some("decimal"));
        assert_eq!(
            type_tag("{\"$date\":{\"$numberLong\":\"1\"}}"),
            Some("date")
        );
        assert_eq!(
            type_tag("{\"$regularExpression\":{\"pattern\":\"a\",\"options\":\"i\"}}"),
            Some("regex")
        );
        assert_eq!(type_tag("{\"$code\":\"x\"}"), Some("javascript"));
        assert_eq!(
            type_tag("{\"$dbPointer\":{\"$ref\":\"a\",\"$id\":1}}"),
            Some("dbPointer")
        );
    }

    #[test]
    fn tree_lists_fields_with_types_and_values() {
        let full = HashSet::new();
        let document = doc(
            "{\"_id\":\"a\",\"age\":30,\"ok\":true,\"tags\":[\"x\",\"y\"],\"nil\":null}",
            &full,
        );
        let labels: Vec<&str> = document.nodes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels, ["_id", "age", "ok", "tags", "nil"]);
        assert_eq!(document.nodes[0].type_name, "string");
        assert_eq!(document.nodes[0].value, "a");
        assert_eq!(document.nodes[1].type_name, "number");
        assert_eq!(document.nodes[1].value, "30");
        assert_eq!(document.nodes[2].type_name, "bool");
        assert_eq!(document.nodes[2].value, "true");
        assert_eq!(document.nodes[4].type_name, "null");
        assert!(document.nodes[4].value.is_empty());
        let tags = &document.nodes[3];
        assert_eq!(tags.type_name, "array");
        assert!(tags.expandable);
        assert!(tags.expanded);
        assert_eq!(tags.children.len(), 2);
        assert_eq!(tags.children[0].label, "0");
        assert_eq!(tags.children[0].value, "x");
        assert_eq!(tags.children[0].id, "tags.0");
        assert!(!tags.children[0].expandable);
        assert!(document.truncated.is_empty());
    }

    #[test]
    fn nested_documents_expand_only_at_the_top() {
        let full = HashSet::new();
        let document = doc("{\"addr\":{\"city\":{\"name\":\"Hanoi\"}}}", &full);
        let addr = &document.nodes[0];
        assert_eq!(addr.type_name, "object");
        assert!(addr.expandable && addr.expanded);
        let city = &addr.children[0];
        assert_eq!(city.label, "city");
        assert!(city.expandable && !city.expanded);
        assert_eq!(city.children[0].label, "name");
        assert_eq!(city.children[0].id, "addr.city.name");
        assert_eq!(city.children[0].value, "Hanoi");
    }

    #[test]
    fn extended_values_become_typed_leaves() {
        let full = HashSet::new();
        let document = doc(
            "{\"id\":{\"$oid\":\"5f8e\"},\"when\":{\"$date\":{\"$numberLong\":\"1700000000000\"}},\"ts\":{\"$timestamp\":{\"t\":7,\"i\":9}},\"money\":{\"$numberDecimal\":\"2.5\"},\"re\":{\"$regularExpression\":{\"pattern\":\"ab\",\"options\":\"i\"}},\"js\":{\"$code\":\"x+1\",\"$scope\":{\"a\":1}},\"bin\":{\"$binary\":{\"base64\":\"AA==\",\"subType\":\"00\"}}}",
            &full,
        );
        let id = &document.nodes[0];
        assert_eq!(id.type_name, "objectId");
        assert_eq!(id.value, "5f8e");
        assert!(!id.expandable);
        let when = &document.nodes[1];
        assert_eq!(when.type_name, "date");
        assert_eq!(when.value, "{\"$numberLong\":\"1700000000000\"}");
        let ts = &document.nodes[2];
        assert_eq!(ts.type_name, "timestamp");
        assert_eq!(ts.value, "{\"t\":7,\"i\":9}");
        let money = &document.nodes[3];
        assert_eq!(money.type_name, "decimal");
        assert_eq!(money.value, "2.5");
        let re = &document.nodes[4];
        assert_eq!(re.type_name, "regex");
        assert_eq!(re.value, "/ab/i");
        let js = &document.nodes[5];
        assert_eq!(js.type_name, "javascript");
        assert_eq!(js.value, "x+1");
        assert!(js.expandable && js.expanded);
        let scope = &js.children[0];
        assert_eq!(scope.label, "scope");
        assert_eq!(scope.type_name, "object");
        assert_eq!(scope.id, "js.scope");
        let bin = &document.nodes[6];
        assert_eq!(bin.type_name, "binary");
        assert_eq!(bin.value, "AA==");
    }

    #[test]
    fn long_values_truncate_until_activated() {
        let long = "y".repeat(200);
        let text = format!("{{\"s\":\"{long}\"}}");
        let full = HashSet::new();
        let document = doc(&text, &full);
        let node = &document.nodes[0];
        assert_eq!(node.value.chars().count(), PREVIEW + 1);
        assert!(node.value.ends_with('…'));
        assert!(document.truncated.contains("s"));
        let mut expanded = HashSet::new();
        expanded.insert("s".to_string());
        let document = doc(&text, &expanded);
        assert_eq!(document.nodes[0].value, long);
        assert!(document.truncated.is_empty());
    }

    #[test]
    fn empty_containers_are_leaves() {
        let full = HashSet::new();
        let document = doc("{\"o\":{},\"a\":[]}", &full);
        assert_eq!(document.nodes[0].type_name, "object");
        assert!(!document.nodes[0].expandable);
        assert!(!document.nodes[0].expanded);
        assert_eq!(document.nodes[1].type_name, "array");
        assert!(!document.nodes[1].expandable);
    }

    #[test]
    fn tree_nodes_mirror_the_document() {
        let full = HashSet::new();
        let document = doc("{\"a\":{\"$oid\":\"x\"},\"b\":[1]}", &full);
        let tree = tree_nodes(&document.nodes);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].id(), "a");
        assert_eq!(tree[1].id(), "b");
    }
}
