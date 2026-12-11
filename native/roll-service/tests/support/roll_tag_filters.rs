#![allow(dead_code)]

use serde_json::Value;

pub fn ids_from_response(body: &Value, key: &str) -> Vec<i32> {
    body[key]
        .as_array()
        .unwrap_or(&vec![])
        .iter()
        .filter_map(|v| v.as_i64().map(|n| n as i32))
        .collect()
}
