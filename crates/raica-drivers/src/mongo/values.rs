use std::collections::HashMap;

use mongodb::bson::{Bson, DateTime, Document};
use raica_domain::{Cell, Column, ColumnDetail, ColumnKind, Error, Result};

pub(super) fn type_name(value: &Bson) -> &'static str {
    match value {
        Bson::Double(_) => "double",
        Bson::String(_) => "string",
        Bson::Array(_) => "array",
        Bson::Document(_) => "object",
        Bson::Boolean(_) => "bool",
        Bson::Null => "null",
        Bson::RegularExpression(_) => "regex",
        Bson::JavaScriptCode(_) | Bson::JavaScriptCodeWithScope(_) => "javascript",
        Bson::Int32(_) => "int",
        Bson::Int64(_) => "long",
        Bson::Timestamp(_) => "timestamp",
        Bson::Binary(_) => "binary",
        Bson::ObjectId(_) => "objectId",
        Bson::DateTime(_) => "date",
        Bson::Symbol(_) => "symbol",
        Bson::Decimal128(_) => "decimal",
        Bson::Undefined => "undefined",
        Bson::MaxKey => "maxKey",
        Bson::MinKey => "minKey",
        Bson::DbPointer(_) => "dbPointer",
    }
}

fn column_kind(value: &Bson) -> ColumnKind {
    match value {
        Bson::Double(_) | Bson::Int32(_) | Bson::Int64(_) | Bson::Decimal128(_) => {
            ColumnKind::Number
        }
        Bson::String(_)
        | Bson::Symbol(_)
        | Bson::ObjectId(_)
        | Bson::RegularExpression(_)
        | Bson::JavaScriptCode(_) => ColumnKind::Text,
        Bson::Boolean(_) => ColumnKind::Bool,
        Bson::DateTime(_) | Bson::Timestamp(_) => ColumnKind::Temporal,
        Bson::Document(_) | Bson::Array(_) | Bson::JavaScriptCodeWithScope(_) => ColumnKind::Json,
        Bson::Binary(_) => ColumnKind::Binary,
        _ => ColumnKind::Other,
    }
}

fn datetime_text(date: DateTime) -> String {
    date.try_to_rfc3339_string()
        .unwrap_or_else(|_| date.timestamp_millis().to_string())
}

fn json_text(value: &Bson) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| format!("{value:?}"))
}

pub(super) fn cell(value: Option<&Bson>) -> Cell {
    let Some(value) = value else {
        return Cell::Null;
    };
    match value {
        Bson::Null | Bson::Undefined => Cell::Null,
        Bson::String(text) => Cell::text(text.as_str()),
        Bson::Symbol(text) => Cell::text(text.as_str()),
        Bson::Boolean(flag) => Cell::text(if *flag { "true" } else { "false" }),
        Bson::Int32(number) => Cell::text(number.to_string()),
        Bson::Int64(number) => Cell::text(number.to_string()),
        Bson::Double(number) => Cell::text(number.to_string()),
        Bson::Decimal128(number) => Cell::text(number.to_string()),
        Bson::ObjectId(id) => Cell::text(id.to_hex()),
        Bson::DateTime(date) => Cell::text(datetime_text(*date)),
        Bson::Binary(binary) => Cell::Binary(binary.bytes.len()),
        Bson::RegularExpression(regex) => Cell::text(regex.pattern.as_str()),
        Bson::JavaScriptCode(code) => Cell::text(code.as_str()),
        Bson::Document(_)
        | Bson::Array(_)
        | Bson::JavaScriptCodeWithScope(_)
        | Bson::Timestamp(_)
        | Bson::MaxKey
        | Bson::MinKey
        | Bson::DbPointer(_) => Cell::text(json_text(value)),
    }
}

pub(super) fn document_from_value(value: &serde_json::Value) -> Result<Document> {
    mongodb::bson::to_document(value)
        .map_err(|error| Error::Query(format!("MongoDB document could not be converted: {error}")))
}

struct Inferred {
    name: String,
    type_name: Option<String>,
    kind: ColumnKind,
    nullable: bool,
}

fn infer(docs: &[Document]) -> Vec<Inferred> {
    let mut fields: Vec<Inferred> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for doc in docs {
        for (key, value) in doc {
            let position = match index.get(key) {
                Some(position) => *position,
                None => {
                    let position = fields.len();
                    fields.push(Inferred {
                        name: key.clone(),
                        type_name: None,
                        kind: ColumnKind::Other,
                        nullable: false,
                    });
                    index.insert(key.clone(), position);
                    position
                }
            };
            let field = &mut fields[position];
            match value {
                Bson::Null | Bson::Undefined => {}
                _ if field.type_name.is_none() => {
                    field.type_name = Some(type_name(value).to_string());
                    field.kind = column_kind(value);
                }
                _ => {}
            }
        }
    }
    for field in &mut fields {
        field.nullable = docs.iter().any(|doc| {
            matches!(
                doc.get(&field.name),
                None | Some(Bson::Null) | Some(Bson::Undefined)
            )
        });
    }
    if let Some(position) = fields.iter().position(|field| field.name == "_id")
        && position != 0
    {
        let id = fields.remove(position);
        fields.insert(0, id);
    }
    fields
}

pub(super) fn columns_from_docs(docs: &[Document]) -> Vec<Column> {
    infer(docs)
        .into_iter()
        .map(|field| Column {
            name: field.name,
            type_name: field.type_name.unwrap_or_else(|| "null".to_string()),
            kind: field.kind,
        })
        .collect()
}

pub(super) fn columns_detail(docs: &[Document]) -> Vec<ColumnDetail> {
    let mut fields = infer(docs);
    if !fields.iter().any(|field| field.name == "_id") {
        fields.insert(
            0,
            Inferred {
                name: "_id".to_string(),
                type_name: Some("objectId".to_string()),
                kind: ColumnKind::Text,
                nullable: false,
            },
        );
    }
    fields
        .into_iter()
        .map(|field| ColumnDetail {
            primary_key: field.name == "_id",
            name: field.name,
            type_name: field.type_name.unwrap_or_else(|| "null".to_string()),
            nullable: field.nullable,
            default: None,
        })
        .collect()
}

pub(super) fn document_row(doc: &Document, columns: &[Column]) -> Vec<Cell> {
    columns
        .iter()
        .map(|column| cell(doc.get(&column.name)))
        .collect()
}
