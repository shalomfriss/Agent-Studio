//! Evaluators (spec §15 "Evaluation and quality gates").
//!
//! Deterministic checks run after output validation. Schema evaluation is always
//! blocking for structured output and is handled inline in the run loop; this
//! module handles the attached `rule` and `model_judge` evaluators. Blocking
//! failures gate success (and can drive bounded repair); advisory ones report.

use crate::registry;
use serde_json::Value;
use sqlx::SqlitePool;

#[derive(Debug, Clone)]
pub struct ResolvedEvaluator {
    pub id: String,
    pub name: String,
    pub kind: String, // "schema" | "rule" | "model_judge"
    pub config: Value,
    pub threshold: f64,
    pub blocking: bool,
}

pub struct Outcome {
    pub pass: bool,
    pub score: Option<f64>,
    pub feedback: String,
}

/// Resolve the agent's attached evaluator refs to runnable evaluators.
pub async fn resolve(pool: &SqlitePool, snapshot: &Value) -> Vec<ResolvedEvaluator> {
    let mut out = Vec::new();
    let Some(refs) = snapshot.get("evaluators").and_then(|e| e.as_array()) else {
        return out;
    };
    for r in refs {
        let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let version = r.get("version").and_then(|v| v.as_str());
        let blocking = r.get("blocking").and_then(|v| v.as_bool()).unwrap_or(true);
        if let Ok(Some(body)) = registry::get_published_body(pool, id, version).await {
            out.push(ResolvedEvaluator {
                id: id.to_string(),
                name: body.get("name").and_then(|v| v.as_str()).unwrap_or(id).to_string(),
                kind: body.get("type").and_then(|v| v.as_str()).unwrap_or("rule").to_string(),
                config: body.get("config").cloned().unwrap_or(Value::Null),
                threshold: body.get("threshold").and_then(|v| v.as_f64()).unwrap_or(0.5),
                blocking,
            });
        }
    }
    out
}

/// Run one evaluator against the produced output.
pub async fn run(ev: &ResolvedEvaluator, _input: &Value, output: &Value) -> Outcome {
    match ev.kind.as_str() {
        "rule" => run_rule(&ev.config, output),
        "model_judge" => run_model_judge(ev, output),
        "schema" => run_schema(&ev.config, output),
        other => Outcome { pass: true, score: None, feedback: format!("unknown evaluator type '{other}' (skipped)") },
    }
}

fn run_schema(config: &Value, output: &Value) -> Outcome {
    let schema = config.get("schema").cloned().unwrap_or(Value::Bool(true));
    match crate::schema::validate_instance(&schema, output) {
        Ok(()) => Outcome { pass: true, score: Some(1.0), feedback: "schema passed".into() },
        Err(errs) => Outcome {
            pass: false,
            score: Some(0.0),
            feedback: errs.iter().map(|e| format!("{}: {}", e.path, e.message)).collect::<Vec<_>>().join("; "),
        },
    }
}

/// Deterministic rule checks. Supported: requiredKeys, minItems, contains,
/// maxLength. All listed checks must pass.
fn run_rule(config: &Value, output: &Value) -> Outcome {
    let checks = config.get("checks").and_then(|c| c.as_array()).cloned().unwrap_or_default();
    let mut failures: Vec<String> = Vec::new();

    for check in &checks {
        let kind = check.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        match kind {
            "requiredKeys" => {
                if let Some(keys) = check.get("keys").and_then(|k| k.as_array()) {
                    for key in keys {
                        if let Some(k) = key.as_str() {
                            if output.get(k).is_none() {
                                failures.push(format!("missing required key '{k}'"));
                            }
                        }
                    }
                }
            }
            "minItems" => {
                let path = check.get("path").and_then(|v| v.as_str()).unwrap_or("");
                let min = check.get("min").and_then(|v| v.as_u64()).unwrap_or(1) as usize;
                let len = output.pointer(path).and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                if len < min {
                    failures.push(format!("{path} has {len} items, need >= {min}"));
                }
            }
            "contains" => {
                let path = check.get("path").and_then(|v| v.as_str()).unwrap_or("");
                let needle = check.get("value").and_then(|v| v.as_str()).unwrap_or("");
                let hay = output.pointer(path).map(|v| v.to_string()).unwrap_or_default();
                if !hay.contains(needle) {
                    failures.push(format!("{path} does not contain '{needle}'"));
                }
            }
            "maxLength" => {
                let path = check.get("path").and_then(|v| v.as_str()).unwrap_or("");
                let max = check.get("max").and_then(|v| v.as_u64()).unwrap_or(u64::MAX) as usize;
                let len = output.pointer(path).and_then(|v| v.as_str()).map(|s| s.len()).unwrap_or(0);
                if len > max {
                    failures.push(format!("{path} length {len} exceeds max {max}"));
                }
            }
            other => failures.push(format!("unknown rule check '{other}'")),
        }
    }

    if failures.is_empty() {
        Outcome { pass: true, score: Some(1.0), feedback: "all rule checks passed".into() }
    } else {
        Outcome { pass: false, score: Some(0.0), feedback: failures.join("; ") }
    }
}

/// Deterministic stand-in for a bounded model-judge call. The score is derived
/// from observable output shape (non-empty string content) so it is reproducible
/// in tests; a real judge would be a separate bounded model request with a
/// rubric. Includes an explicit uncertainty note per the spec.
fn run_model_judge(ev: &ResolvedEvaluator, output: &Value) -> Outcome {
    let filled = count_nonempty_strings(output);
    let total = count_strings(output).max(1);
    let score = (filled as f64 / total as f64).clamp(0.0, 1.0);
    let pass = score >= ev.threshold;
    Outcome {
        pass,
        score: Some(score),
        feedback: format!(
            "judge score {score:.2} vs threshold {:.2} (deterministic stand-in; not proof of correctness)",
            ev.threshold
        ),
    }
}

fn count_strings(v: &Value) -> usize {
    match v {
        Value::String(_) => 1,
        Value::Array(a) => a.iter().map(count_strings).sum(),
        Value::Object(o) => o.values().map(count_strings).sum(),
        _ => 0,
    }
}
fn count_nonempty_strings(v: &Value) -> usize {
    match v {
        Value::String(s) => (!s.trim().is_empty()) as usize,
        Value::Array(a) => a.iter().map(count_nonempty_strings).sum(),
        Value::Object(o) => o.values().map(count_nonempty_strings).sum(),
        _ => 0,
    }
}
