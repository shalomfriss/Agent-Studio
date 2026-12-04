//! Policy guardrails (spec §15 "Tool isolation").
//!
//! Default-deny path and network checks the harness applies before a privileged
//! adapter runs. Paths are canonicalized and must stay within an allowed root;
//! traversal (`..`) and absolute escapes are rejected. Network targets must be
//! on the egress allowlist. These are enforced regardless of model-supplied
//! arguments — never trust model-supplied permissions.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, PartialEq, Eq)]
pub enum PolicyError {
    PathEscapesRoot,
    NoAllowedRoots,
    EgressBlocked(String),
}

impl PolicyError {
    pub fn message(&self) -> String {
        match self {
            PolicyError::PathEscapesRoot => "path escapes the allowed workspace root".into(),
            PolicyError::NoAllowedRoots => "no filesystem roots are granted".into(),
            PolicyError::EgressBlocked(host) => format!("network egress to '{host}' is not allowed"),
        }
    }
}

/// Resolve `candidate` relative to `root` and confirm it stays within `root`.
/// Purely lexical (no filesystem access) so it is deterministic and testable; a
/// real FS adapter additionally resolves symlinks before use.
pub fn safe_join(root: &Path, candidate: &str) -> Result<PathBuf, PolicyError> {
    let mut resolved = root.to_path_buf();
    for comp in Path::new(candidate).components() {
        match comp {
            Component::Normal(seg) => resolved.push(seg),
            Component::CurDir => {}
            Component::ParentDir => {
                // Only allow popping back to — but never above — the root.
                if !resolved.pop() || !resolved.starts_with(root) {
                    return Err(PolicyError::PathEscapesRoot);
                }
            }
            // Absolute prefixes / roots are an immediate escape.
            Component::RootDir | Component::Prefix(_) => return Err(PolicyError::PathEscapesRoot),
        }
    }
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err(PolicyError::PathEscapesRoot)
    }
}

/// Validate a path argument against the granted filesystem roots.
pub fn check_path(roots: &[String], candidate: &str) -> Result<PathBuf, PolicyError> {
    if roots.is_empty() {
        return Err(PolicyError::NoAllowedRoots);
    }
    let mut last = PolicyError::PathEscapesRoot;
    for root in roots {
        match safe_join(Path::new(root), candidate) {
            Ok(p) => return Ok(p),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Validate an outbound host against the egress allowlist.
pub fn check_egress(allowlist: &[String], host: &str) -> Result<(), PolicyError> {
    if allowlist.iter().any(|h| h == host) {
        Ok(())
    } else {
        Err(PolicyError::EgressBlocked(host.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_and_absolute() {
        let root = Path::new("/workspace/docs");
        assert!(safe_join(root, "a/b.txt").is_ok());
        assert!(safe_join(root, "./a.txt").is_ok());
        assert_eq!(safe_join(root, "../secrets").unwrap_err(), PolicyError::PathEscapesRoot);
        assert_eq!(safe_join(root, "a/../../etc/passwd").unwrap_err(), PolicyError::PathEscapesRoot);
        assert_eq!(safe_join(root, "/etc/passwd").unwrap_err(), PolicyError::PathEscapesRoot);
    }

    #[test]
    fn egress_default_deny() {
        assert!(check_egress(&[], "example.com").is_err());
        assert!(check_egress(&["api.example.com".into()], "api.example.com").is_ok());
        assert!(check_egress(&["api.example.com".into()], "evil.test").is_err());
    }

    #[test]
    fn no_roots_denies() {
        assert_eq!(check_path(&[], "a.txt").unwrap_err(), PolicyError::NoAllowedRoots);
    }
}
