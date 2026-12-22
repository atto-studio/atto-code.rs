//! Additive contract tests for `atto-code` (public API only, no new deps).

use atto_code::{
    preview, redact, require_approval, review, Approval, CancelToken, CodeError, ExitStatus,
    ProposedPatch, MAX_PREVIEW_BYTES,
};
use std::path::PathBuf;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-code-additive-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn patch(path: &str, sha: &str, replacement: &str) -> ProposedPatch {
    ProposedPatch {
        path: path.to_string(),
        expected_sha256: sha.to_string(),
        replacement: replacement.to_string(),
    }
}

#[test]
fn exit_status_codes_are_stable() {
    assert_eq!(ExitStatus::Success.code(), 0);
    assert_eq!(ExitStatus::Failure.code(), 1);
    assert_eq!(ExitStatus::Denied.code(), 2);
    assert_eq!(ExitStatus::Usage.code(), 64);
    assert_eq!(ExitStatus::Cancelled.code(), 130);
}

#[test]
fn preview_is_identity_within_bound_and_rejects_oversize() {
    assert_eq!(preview("hello".to_string()).expect("preview"), "hello");
    assert_eq!(
        preview("x".repeat(MAX_PREVIEW_BYTES)).expect("at bound"),
        "x".repeat(MAX_PREVIEW_BYTES)
    );
    assert!(matches!(
        preview("x".repeat(MAX_PREVIEW_BYTES + 1)),
        Err(CodeError::ReplacementTooLarge)
    ));
}

#[test]
fn redact_removes_prefixed_secrets_and_bearer_tokens() {
    let out = redact("key sk-abc123XYZ and Bearer abcdef token");
    assert!(!out.contains("sk-abc123XYZ"), "{out}");
    assert!(!out.contains("abcdef"), "{out}");
    assert!(out.contains("[REDACTED]"), "{out}");
    assert_eq!(redact("plain text"), "plain text");
}

#[test]
fn patch_validation_rejects_traversal_and_bad_digests() {
    let good = patch("src/main.rs", &"a".repeat(64), "fn main() {}");
    good.validate().expect("valid patch");
    assert!(patch("../escape.rs", &"a".repeat(64), "x")
        .validate()
        .is_err());
    assert!(patch("/absolute.rs", &"a".repeat(64), "x")
        .validate()
        .is_err());
    assert!(patch("ok.rs", "short", "x").validate().is_err());
    assert!(patch("ok.rs", &"z".repeat(64), "x")
        .validate()
        .is_err());
    assert!(patch("", &"a".repeat(64), "x").validate().is_err());
    // Parse round-trip through JSON.
    let json = serde_json::to_string(&good).expect("serialize");
    let parsed = ProposedPatch::parse(json.as_bytes()).expect("parse");
    assert_eq!(parsed.path, "src/main.rs");
    assert!(ProposedPatch::parse(b"not json").is_err());
}

#[test]
fn review_lists_path_and_digests() {
    let p = patch("a.txt", &"b".repeat(64), "hello");
    let text = review(&p);
    assert!(text.contains("file: a.txt"), "{text}");
    assert!(text.contains("replacement bytes: 5"), "{text}");
    assert_eq!(p.replacement_sha256().len(), 64);
}

#[test]
fn approval_is_fail_closed_and_cancel_token_is_sticky() {
    require_approval(Approval::Granted, false).expect("granted");
    assert!(require_approval(Approval::Denied, true).is_err());
    assert!(require_approval(Approval::Missing, false).is_err());
    assert!(require_approval(Approval::Missing, true).is_err());

    let token = CancelToken::new();
    assert!(!token.is_cancelled());
    token.check().expect("not cancelled");
    token.cancel();
    token.cancel();
    assert!(token.is_cancelled());
    assert!(token.check().is_err());
    let dir = temp_dir("sentinel");
    assert!(!CancelToken::from_sentinel(dir.join("nope")).is_cancelled());
    std::fs::write(dir.join("stop"), b"").expect("sentinel");
    assert!(CancelToken::from_sentinel(dir.join("stop")).is_cancelled());
}

#[test]
fn non_repository_is_not_a_git_repository() {
    let dir = temp_dir("plain");
    assert!(!atto_code::is_git_repository(&dir));
}
