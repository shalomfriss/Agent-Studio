//! Artifact store tests: round-trip, text preview, path-name sanitization
//! (block untrusted paths), and the size cap.

use agent_studio_lib::{artifacts, db, util};
use sqlx::SqlitePool;

async fn fresh_pool() -> SqlitePool {
    let path = std::env::temp_dir().join(format!("{}.db", util::new_id("arttest")));
    db::init_pool(&path).await.unwrap()
}

#[tokio::test]
async fn create_and_preview_roundtrip() {
    let pool = fresh_pool().await;
    let meta = artifacts::create(&pool, "notes.md", "text/markdown", b"# Hello".to_vec()).await.unwrap();
    assert_eq!(meta.name, "notes.md");
    assert_eq!(meta.size, 7);
    assert!(meta.content_hash.starts_with("sha256:"));

    let text = artifacts::text(&pool, &meta.id).await.unwrap();
    assert_eq!(text, "# Hello");

    artifacts::delete(&pool, &meta.id).await.unwrap();
    assert!(artifacts::meta(&pool, &meta.id).await.is_err());
}

#[tokio::test]
async fn path_traversal_names_are_sanitized() {
    let pool = fresh_pool().await;
    let meta = artifacts::create(&pool, "../../etc/passwd", "text/plain", b"x".to_vec()).await.unwrap();
    assert_eq!(meta.name, "passwd", "path components must be stripped");
}

#[tokio::test]
async fn oversize_is_rejected() {
    let pool = fresh_pool().await;
    let big = vec![0u8; artifacts::MAX_ARTIFACT_BYTES + 1];
    assert!(artifacts::create(&pool, "big.bin", "application/octet-stream", big).await.is_err());
}
