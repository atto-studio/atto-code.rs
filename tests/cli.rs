//! End-to-end tests for the `atto-code` binary and its exit codes.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-code-cli-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.canonicalize().expect("canonical")
}

fn git(repo: &Path, args: &[&str]) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn init_repo(base: &Path) -> Option<PathBuf> {
    let repo = base.join("repo");
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    std::fs::write(repo.join("src/lib.rs"), "pub fn answer() -> u32 { 41 }\n").expect("write");
    if !git(&repo, &["init", "-q"]) {
        return None;
    }
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["config", "user.name", "Atto Test"]);
    git(&repo, &["config", "core.autocrlf", "false"]);
    git(&repo, &["config", "core.eol", "lf"]);
    git(&repo, &["add", "."]);
    if !git(&repo, &["commit", "-qm", "initial"]) {
        return None;
    }
    Some(repo)
}

fn sha256(bytes: &[u8]) -> String {
    let digest: [u8; 32] = Sha256::digest(bytes).into();
    let mut out = String::new();
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn write_patch(dir: &Path, content: &str, replacement: &str) -> PathBuf {
    let path = dir.join("patch.json");
    let patch = serde_json::json!({
        "path": "src/lib.rs",
        "expected_sha256": sha256(content.as_bytes()),
        "replacement": replacement,
    });
    std::fs::write(&path, serde_json::to_vec(&patch).expect("json")).expect("write patch");
    path
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_atto-code"))
        .args(args)
        .output()
        .expect("run atto-code")
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

#[test]
fn help_and_version_succeed() {
    let help = run(&["--help"]);
    assert_eq!(code(&help), 0);
    assert!(String::from_utf8_lossy(&help.stdout).contains("atto-code"));
    let version = run(&["--version"]);
    assert_eq!(code(&version), 0);
    assert!(String::from_utf8_lossy(&version.stdout).contains(env!("CARGO_PKG_VERSION")));
    let unknown = run(&["frobnicate"]);
    assert_eq!(code(&unknown), 64);
}

#[test]
fn noninteractive_run_without_approval_fails_closed() {
    let base = temp_dir("denied");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = write_patch(&base, &original, "changed\n");
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
    ]);
    assert_eq!(
        code(&output),
        2,
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stderr).contains("approval_required"));
    assert!(!repo.join(".atto-worktrees").exists());
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        original
    );
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn approved_run_applies_in_worktree_and_keeps_original_clean() {
    let base = temp_dir("approved");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = write_patch(&base, &original, "pub fn answer() -> u32 { 42 }\n");
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
        "--approve",
        "--worktree-id",
        "cli-task",
        "--keep",
    ]);
    assert_eq!(
        code(&output),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("applied src/lib.rs"));
    assert!(stdout.contains("verification:"));
    assert_eq!(
        std::fs::read_to_string(repo.join(".atto-worktrees/cli-task/src/lib.rs")).expect("read"),
        "pub fn answer() -> u32 { 42 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        original
    );
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn approved_run_without_keep_cleans_up_the_worktree() {
    let base = temp_dir("cleanup");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = write_patch(&base, &original, "changed\n");
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
        "--approve",
        "--worktree-id",
        "cli-cleanup",
    ]);
    assert_eq!(
        code(&output),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!repo.join(".atto-worktrees/cli-cleanup").exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn stale_patch_exits_with_failure() {
    let base = temp_dir("stale");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let patch = write_patch(&base, "not the current content", "changed\n");
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
        "--approve",
    ]);
    assert_eq!(code(&output), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("stale_patch"));
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cancellation_sentinel_exits_130() {
    let base = temp_dir("cancelled");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = write_patch(&base, &original, "changed\n");
    let sentinel = base.join("cancel");
    std::fs::write(&sentinel, b"1").expect("sentinel");
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
        "--approve",
        "--cancel-file",
        sentinel.to_str().expect("path"),
    ]);
    assert_eq!(code(&output), 130);
    assert!(String::from_utf8_lossy(&output.stderr).contains("cancelled"));
    assert!(!repo.join(".atto-worktrees").exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn check_reports_clean_and_dirty_repositories() {
    let base = temp_dir("check");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let clean = run(&["check", "--repo", repo.to_str().expect("path")]);
    assert_eq!(code(&clean), 0);
    assert!(String::from_utf8_lossy(&clean.stdout).contains("clean"));
    std::fs::write(repo.join("src/lib.rs"), "dirty\n").expect("write");
    let dirty = run(&["check", "--repo", repo.to_str().expect("path")]);
    assert_eq!(code(&dirty), 1);
    assert!(String::from_utf8_lossy(&dirty.stdout).contains("dirty"));
    let missing = run(&["check", "--repo", base.join("nope").to_str().expect("path")]);
    assert_eq!(code(&missing), 1);
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn output_never_contains_credentials() {
    let base = temp_dir("redact");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = write_patch(
        &base,
        &original,
        "const TOKEN: &str = \"sk-live-abcdefgh12345678\";\n",
    );
    let output = run(&[
        "apply",
        "--repo",
        repo.to_str().expect("path"),
        "--patch",
        patch.to_str().expect("path"),
        "--approve",
        "--keep",
        "--worktree-id",
        "redact-task",
    ]);
    assert_eq!(code(&output), 0);
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!combined.contains("sk-live-abcdefgh12345678"));
    std::fs::remove_dir_all(&base).ok();
}
