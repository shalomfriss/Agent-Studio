//! JSON Schema 2020-12 helpers.
//!
//! The spec mandates JSON Schema 2020-12 as the internal contract dialect and
//! says to "reject unsupported schema features explicitly, rather than silently
//! weakening validation". We use the `jsonschema` crate to (a) confirm a value
//! is a usable schema and (b) validate instances against it at publish/runtime.

use crate::error::{FieldError, FieldErrors};
use serde_json::Value;

/// Returns true when `value` compiles as a JSON Schema. Field errors are
/// appended under `base_path` when it does not.
pub fn check_is_schema(value: &Value, base_path: &str, errors: &mut FieldErrors) {
    if !value.is_object() {
        errors.add(base_path, "must be a JSON Schema object");
        return;
    }
    // A schema with no recognised keywords is allowed (equivalent to `true`),
    // but malformed structure (e.g. non-compiling `type`) must be rejected.
    match jsonschema::validator_for(value) {
        Ok(_) => {}
        Err(e) => errors.add(base_path, format!("invalid JSON Schema: {e}")),
    }
}

/// Validate an instance against a schema, returning field errors on failure.
pub fn validate_instance(schema: &Value, instance: &Value) -> Result<(), Vec<FieldError>> {
    let validator = jsonschema::validator_for(schema)
        .map_err(|e| vec![FieldError { path: "schema".into(), message: format!("invalid schema: {e}") }])?;

    let mut out = Vec::new();
    for err in validator.iter_errors(instance) {
        out.push(FieldError {
            path: json_pointer(&err),
            message: err.to_string(),
        });
    }
    if out.is_empty() {
        Ok(())
    } else {
        Err(out)
    }
}

fn json_pointer(err: &jsonschema::ValidationError) -> String {
    let p = err.instance_path.to_string();
    if p.is_empty() {
        "/".to_string()
    } else {
        p
    }
}
