//! Redaction for trace payloads.
//!
//! Sanitizes values before they are persisted to events or surfaced in errors
//! (spec §9/§15: "redacted arguments/result"; "Redact traces, errors and
//! exports"). Redaction is conservative: sensitive-looking keys are masked, and
//! any exact match against a known secret value is masked everywhere.

use serde_json::Value;

const MASK: &str = "«redacted»";

/// Keys whose values are always masked regardless of nesting.
fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["password", "secret", "token", "apikey", "api_key", "authorization", "credential", "bearer"]
        .iter()
        .any(|s| k.contains(s))
}

/// Return a redacted copy of `value`. `secret_values` are masked by exact match.
pub fn redact(value: &Value, secret_values: &[String]) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if is_sensitive_key(k) {
                    out.insert(k.clone(), Value::String(MASK.into()));
                } else {
                    out.insert(k.clone(), redact(v, secret_values));
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(|v| redact(v, secret_values)).collect()),
        Value::String(s) => {
            if !s.is_empty() && secret_values.iter().any(|sv| sv == s) {
                Value::String(MASK.into())
            } else {
                Value::String(s.clone())
            }
        }
        other => other.clone(),
    }
}
