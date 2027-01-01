// JSON value model for the adapted JSON-LD expansion core.
// Derived from moxml/canon-rs src/json/mod.rs (MIT License,
// Copyright (c) 2026 Ribose Inc.), trimmed to the expansion surface.

/// A JSON number: exact integer or IEEE 754 double.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonNumber {
    /// Exact integer (within `i128`).
    Int(i128),
    /// IEEE 754 double.
    Float(f64),
}

impl JsonNumber {
    /// Converts to a `serde_json::Number` when representable.
    pub fn to_serde_json(&self) -> serde_json::Value {
        match self {
            JsonNumber::Int(value) => i64::try_from(*value)
                .map(|value| serde_json::Value::Number(value.into()))
                .unwrap_or_else(|_| serde_json::Value::String(value.to_string())),
            JsonNumber::Float(value) => serde_json::Number::from_f64(*value)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null),
        }
    }
}

/// A parsed JSON value tree. Objects preserve source key order.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    /// `null`.
    Null,
    /// `true` / `false`.
    Bool(bool),
    /// Number.
    Number(JsonNumber),
    /// String.
    String(String),
    /// Array.
    Array(Vec<JsonValue>),
    /// Object as ordered (key, value) pairs.
    Object(Vec<(String, JsonValue)>),
}

impl JsonValue {
    /// Look up an object entry by key.
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// String view when the value is a JSON string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Converts to a `serde_json::Value`.
    pub fn to_serde_json(&self) -> serde_json::Value {
        match self {
            JsonValue::Null => serde_json::Value::Null,
            JsonValue::Bool(flag) => serde_json::Value::Bool(*flag),
            JsonValue::Number(number) => number.to_serde_json(),
            JsonValue::String(text) => serde_json::Value::String(text.clone()),
            JsonValue::Array(items) => {
                serde_json::Value::Array(items.iter().map(JsonValue::to_serde_json).collect())
            }
            JsonValue::Object(entries) => serde_json::Value::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.to_serde_json()))
                    .collect(),
            ),
        }
    }
}

include!("json_parser.rs");
