//! External contract tests for the `atto-code` library and CLI.
//!
//! The library side pins `preview`'s pass-through behavior, its 4096-byte
//! ceiling, the stable snake_case error codes, and the redaction filter.
//! The CLI side pins the process contract a shell can rely on: exit codes
//! and stdout/stderr shape.

use std::path::{Path, PathBuf};
use std::process::Command;

fn cli(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_atto-code"))
        .args(args)
        .output()
        .expect("failed to run atto-code");
    (
        out.status.code().expect("process exited via signal"),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// A fresh empty Git repository that removes itself on drop.
struct TempRepo(PathBuf);

impl TempRepo {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "atto-code-contract-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system time after epoch")
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).expect("create temp repo dir");
        let status = Command::new("git")
            .arg("-C")
            .arg(&path)
            .args(["init", "-q"])
            .status()
            .expect("failed to run git init");
        assert!(status.success(), "git init failed in {}", path.display());
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------
// Library: preview
// ---------------------------------------------------------------------------

#[test]
fn preview_passes_small_text_through() {
    assert_eq!(atto_code::preview("hello".into()), Ok("hello".to_owned()));
}

#[test]
fn preview_accepts_exactly_4096_bytes() {
    let text = "x".repeat(4096);
    assert_eq!(atto_code::preview(text.clone()), Ok(text));
}

#[test]
fn preview_rejects_4097_bytes() {
    let text = "x".repeat(4097);
    assert_eq!(
        atto_code::preview(text),
        Err(atto_code::CodeError::ReplacementTooLarge)
    );
}

#[test]
fn preview_of_empty_string_is_success() {
    // Empty text is a real sample, not exhaustion; only a missing item stops.
    assert_eq!(atto_code::preview(String::new()), Ok(String::new()));
}

// ---------------------------------------------------------------------------
// Library: error codes and redaction
// ---------------------------------------------------------------------------

#[test]
fn error_codes_are_stable_snake_case() {
    use atto_code::CodeError;
    assert_eq!(CodeError::NotARepository.code(), "not_a_repository");
    assert_eq!(CodeError::PatchTooLarge.code(), "patch_too_large");
    assert_eq!(
        CodeError::StalePatch {
            expected: String::new(),
            actual: String::new(),
        }
        .code(),
        "stale_patch"
    );
    // Approval and cancellation map onto their own exit statuses.
    assert_eq!(
        CodeError::ApprovalRequired.exit_status(),
        atto_code::ExitStatus::Denied
    );
    assert_eq!(
        CodeError::Cancelled.exit_status(),
        atto_code::ExitStatus::Cancelled
    );
}

#[test]
fn redact_hides_token_shaped_values() {
    assert_eq!(
        atto_code::redact("key ghp_abc123XYZ end"),
        "key [REDACTED] end"
    );
    // Plain text without token-shaped values survives untouched.
    assert_eq!(atto_code::redact("plain text"), "plain text");
}

// ---------------------------------------------------------------------------
// CLI: usage, version, unknown commands
// ---------------------------------------------------------------------------

#[test]
fn cli_without_argument_exits_64_with_usage() {
    let (code, stdout, stderr) = cli(&[]);
    assert_eq!(code, 64);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("USAGE"),
        "stderr must explain usage: {stderr:?}"
    );
}

#[test]
fn cli_version_exits_zero() {
    let (code, stdout, stderr) = cli(&["--version"]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(stdout, format!("atto-code {}\n", env!("CARGO_PKG_VERSION")));
}

#[test]
fn cli_unknown_command_exits_64() {
    let (code, stdout, stderr) = cli(&["bogus"]);
    assert_eq!(code, 64);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("unknown command"),
        "stderr must name the unknown command: {stderr:?}"
    );
}

// ---------------------------------------------------------------------------
// CLI: check
// ---------------------------------------------------------------------------

#[test]
fn check_reports_clean_repository() {
    let repo = TempRepo::new("clean");
    let (code, stdout, stderr) = cli(&[
        "check",
        "--repo",
        repo.path().to_str().expect("temp path is utf-8"),
    ]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(stdout, "clean\n");
}

#[test]
fn check_reports_dirty_repository() {
    let repo = TempRepo::new("dirty");
    std::fs::write(repo.path().join("untracked.txt"), b"x").expect("write file");
    let (code, stdout, stderr) = cli(&[
        "check",
        "--repo",
        repo.path().to_str().expect("temp path is utf-8"),
    ]);
    assert_eq!(code, 1);
    assert!(stderr.is_empty());
    assert_eq!(stdout, "dirty\n");
}

#[test]
fn check_missing_repository_exits_one_with_error_code() {
    let (code, stdout, stderr) = cli(&["check", "--repo", "/atto/no/such/repo"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        stderr.contains("not_a_repository"),
        "stderr must carry the stable error code: {stderr:?}"
    );
}
