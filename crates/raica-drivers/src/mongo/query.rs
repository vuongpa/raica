use mongodb::bson::Document;
use raica_domain::{
    Error, Result, Sort,
    sql::{mongo_filter_reads, mongo_pipeline_reads},
};
use serde_json::{Map, Value};

use super::values::document_from_value;

const FIND_KEYS: [&str; 7] = [
    "collection",
    "filter",
    "projection",
    "sort",
    "limit",
    "skip",
    "maxTimeMS",
];

pub(super) struct FindQuery {
    pub(super) collection: String,
    pub(super) filter: Document,
    pub(super) projection: Option<Document>,
    pub(super) sort: Option<Document>,
    pub(super) limit: Option<u32>,
    pub(super) skip: Option<u32>,
    pub(super) max_time: Option<u32>,
}

pub(super) struct AggregateQuery {
    pub(super) collection: String,
    pub(super) pipeline: Vec<Document>,
    pub(super) max_time: Option<u32>,
}

pub(super) enum Query {
    Find(Box<FindQuery>),
    Aggregate(AggregateQuery),
}

fn query_error(message: impl Into<String>) -> Error {
    Error::Query(message.into())
}

pub(super) fn unsafe_filter() -> Error {
    Error::Refused(raica_domain::Refusal::UnsafeFilter)
}

fn serialized(value: &Value, label: &str) -> Result<String> {
    serde_json::to_string(value)
        .map_err(|error| query_error(format!("MongoDB {label} could not be serialized: {error}")))
}

fn collection_of(object: &Map<String, Value>) -> Result<String> {
    match object.get("collection") {
        Some(Value::String(name)) if !name.trim().is_empty() => Ok(name.clone()),
        _ => Err(query_error(
            "MongoDB query needs a non-empty collection name",
        )),
    }
}

fn object_option(object: &Map<String, Value>, key: &str) -> Result<Option<Document>> {
    match object.get(key) {
        None => Ok(None),
        Some(value @ Value::Object(_)) => document_from_value(value).map(Some),
        Some(_) => Err(query_error(format!("MongoDB {key} must be an object"))),
    }
}

fn count_option(object: &Map<String, Value>, key: &str) -> Result<Option<u32>> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::Number(number)) => match number.as_u64() {
            Some(value) if value <= u32::MAX as u64 => Ok(Some(value as u32)),
            _ => Err(query_error(format!(
                "MongoDB {key} must be a non-negative integer"
            ))),
        },
        Some(_) => Err(query_error(format!(
            "MongoDB {key} must be a non-negative integer"
        ))),
    }
}

fn parse_find(object: &Map<String, Value>, collection: String) -> Result<Query> {
    for key in object.keys() {
        if !FIND_KEYS.contains(&key.as_str()) {
            return Err(query_error(format!(
                "Unknown MongoDB find option \"{key}\""
            )));
        }
    }
    let filter = match object.get("filter") {
        None => Document::new(),
        Some(value @ Value::Object(_)) => {
            let text = serialized(value, "filter")?;
            if !mongo_filter_reads(&text) {
                return Err(unsafe_filter());
            }
            document_from_value(value)?
        }
        Some(_) => return Err(query_error("MongoDB filter must be an object")),
    };
    let projection = object_option(object, "projection")?;
    let sort = object_option(object, "sort")?.filter(|document| !document.is_empty());
    let limit = count_option(object, "limit")?;
    let skip = count_option(object, "skip")?;
    let max_time = count_option(object, "maxTimeMS")?;
    Ok(Query::Find(Box::new(FindQuery {
        collection,
        filter,
        projection,
        sort,
        limit,
        skip,
        max_time,
    })))
}

fn parse_aggregate(object: &Map<String, Value>, collection: String) -> Result<Query> {
    if object
        .keys()
        .any(|key| key != "collection" && key != "pipeline" && key != "maxTimeMS")
    {
        return Err(query_error(
            "An aggregate query cannot mix pipeline with find options",
        ));
    }
    let Some(pipeline_value) = object.get("pipeline") else {
        return Err(query_error("MongoDB aggregate query needs a pipeline"));
    };
    if !pipeline_value.is_array() {
        return Err(query_error("MongoDB pipeline must be an array"));
    }
    let text = serialized(pipeline_value, "pipeline")?;
    if !mongo_pipeline_reads(&text) {
        return Err(unsafe_filter());
    }
    let stages = pipeline_value
        .as_array()
        .ok_or_else(|| query_error("MongoDB pipeline must be an array"))?;
    let mut pipeline = Vec::with_capacity(stages.len());
    for stage in stages {
        if !stage.is_object() {
            return Err(query_error("MongoDB pipeline stages must be objects"));
        }
        pipeline.push(document_from_value(stage)?);
    }
    let max_time = count_option(object, "maxTimeMS")?;
    Ok(Query::Aggregate(AggregateQuery {
        collection,
        pipeline,
        max_time,
    }))
}

pub(super) fn parse_query(text: &str) -> Result<Query> {
    let value: Value = serde_json::from_str(text)
        .map_err(|error| query_error(format!("Invalid MongoDB query: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| query_error("MongoDB query must be a JSON object"))?;
    let collection = collection_of(object)?;
    if object.contains_key("pipeline") {
        parse_aggregate(object, collection)
    } else {
        parse_find(object, collection)
    }
}

pub(super) fn page_filter(filter: Option<&str>) -> Result<Document> {
    let text = filter.unwrap_or_default().trim();
    if text.is_empty() {
        return Ok(Document::new());
    }
    if !mongo_filter_reads(text) {
        return Err(unsafe_filter());
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|error| query_error(format!("Invalid MongoDB filter: {error}")))?;
    if !value.is_object() {
        return Err(unsafe_filter());
    }
    document_from_value(&value)
}

pub(super) fn sort_document(sort: &[Sort]) -> Document {
    let mut document = Document::new();
    for item in sort {
        if item.column.is_empty() {
            continue;
        }
        document.insert(
            item.column.clone(),
            if item.descending { -1i32 } else { 1i32 },
        );
    }
    if !document.is_empty() && !document.contains_key("_id") {
        document.insert("_id", 1i32);
    }
    document
}
