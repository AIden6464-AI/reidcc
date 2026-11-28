//! JSON as Reidcc's files keep it: serde_json, with the few small reads the screens need (a value as
//! text, Python-style truthiness). reid.json is written with two-space indentation and key order kept,
//! and every unknown key stays where it was (SPEC-0.2.7 Stage 4).

use serde_json::Value;

/// A file's JSON, or why it can't be read.
pub fn load(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// Two-space indentation, no trailing newline; `save_json` adds that.
pub fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| "null".into())
}

pub fn compact(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

/// A string as JSON (quotes included), for the `-c` values Codex takes.
pub fn quote(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into())
}

/// The value as the screens show it: strings as they are, everything else as JSON.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        other => compact(other),
    }
}

/// Python truthiness, which reid.json's switches were written for: off is false, 0, "" or an empty
/// list/object; "off" is a string, so it is true.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
    }
}
