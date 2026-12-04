//! Small shared helpers.

use sha2::{Digest, Sha256};

/// Current timestamp as an RFC 3339 / ISO-8601 string (UTC).
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// RFC 3339 timestamp `ms` milliseconds in the future (UTC).
pub fn now_plus_ms(ms: u64) -> String {
    let t = chrono::Utc::now() + chrono::Duration::milliseconds(ms as i64);
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Generate a fresh opaque id with a kind prefix, e.g. `agent_9f2c...`.
pub fn new_id(prefix: &str) -> String {
    let uuid = uuid::Uuid::new_v4().simple().to_string();
    format!("{prefix}_{}", &uuid[..12])
}

/// Content hash over a canonical JSON string (sha256, hex).
pub fn content_hash(canonical_json: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(canonical_json.as_bytes());
    let digest = hasher.finalize();
    format!("sha256:{}", hex(&digest))
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// Slugify a human name into a stable, URL-safe slug.
pub fn slugify(name: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "untitled".to_string()
    } else {
        trimmed
    }
}
