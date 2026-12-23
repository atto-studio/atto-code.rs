//! Integration tests for the headless coding agent CLI.

use atto_code::{
    apply_patch, is_clean, is_git_repository, redact, review, run_task, Approval, CancelToken,
    CodeError, ExitStatus, ProposedPatch, Worktree,
};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "atto-code-{tag}-{}-{}",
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

fn patch_for(content: &str, replacement: &str) -> ProposedPatch {
    ProposedPatch {
        path: "src/lib.rs".into(),
        expected_sha256: sha256(content.as_bytes()),
        replacement: replacement.into(),
    }
}

#[test]
fn redacts_known_credential_shapes() {
    let text = "token sk-abcdefgh12345678 and ghp_ABCDEFGHIJKLMNOPQRST and Bearer abc.def-123";
    let redacted = redact(text);
    assert!(!redacted.contains("sk-abcdefgh12345678"));
    assert!(!redacted.contains("ghp_ABCDEFGHIJKLMNOPQRST"));
    assert!(!redacted.contains("abc.def-123"));
    assert!(redacted.contains("[REDACTED]"));
    assert_eq!(redact("plenty of normal text"), "plenty of normal text");
    assert_eq!(redact("tasksk-abcdefgh"), "tasksk-abcdefgh");
}

#[test]
fn redacts_sensitive_environment_values() {
    std::env::set_var("ATTO_CODE_TEST_SECRET_TOKEN", "super-secret-value-123");
    let redacted = redact("leaked: super-secret-value-123 here");
    assert!(!redacted.contains("super-secret-value-123"));
    assert!(redacted.contains("[REDACTED]"));
    std::env::remove_var("ATTO_CODE_TEST_SECRET_TOKEN");
}

#[test]
fn patch_validation_rejects_escapes_and_bad_digests() {
    for path in ["../escape.rs", "/etc/passwd", "", "a/../../b"] {
        let patch = ProposedPatch {
            path: path.into(),
            expected_sha256: sha256(b""),
            replacement: "x".into(),
        };
        assert_eq!(
            patch.validate().expect_err("escape").code(),
            "path_escape",
            "path {path:?}"
        );
    }
    let bad_digest = ProposedPatch {
        path: "src/lib.rs".into(),
        expected_sha256: "not-a-digest".into(),
        replacement: "x".into(),
    };
    assert_eq!(
        bad_digest.validate().expect_err("digest").code(),
        "patch_malformed"
    );
    let oversized = ProposedPatch {
        path: "src/lib.rs".into(),
        expected_sha256: sha256(b""),
        replacement: "x".repeat(atto_code::MAX_REPLACEMENT_BYTES + 1),
    };
    assert_eq!(
        oversized.validate().expect_err("size").code(),
        "replacement_too_large"
    );
    let huge = vec![b' '; atto_code::MAX_PATCH_BYTES + 1];
    assert_eq!(
        ProposedPatch::parse(&huge).expect_err("huge").code(),
        "patch_too_large"
    );
    let garbage = b"{not json";
    assert_eq!(
        ProposedPatch::parse(garbage).expect_err("json").code(),
        "patch_malformed"
    );
}

#[test]
fn apply_patch_checks_expected_digest_and_writes_atomically() {
    let base = temp_dir("apply");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let stale = apply_patch(
        &repo,
        &patch_for("something else", "pub fn answer() -> u32 { 42 }\n"),
    )
    .expect_err("stale");
    assert!(matches!(stale, CodeError::StalePatch { .. }));
    assert_eq!(stale.code(), "stale_patch");
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        original
    );

    let fresh = patch_for(&original, "pub fn answer() -> u32 { 42 }\n");
    let outcome = apply_patch(&repo, &fresh).expect("apply");
    assert!(outcome.changed);
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        "pub fn answer() -> u32 { 42 }\n"
    );
    let same = patch_for(
        "pub fn answer() -> u32 { 42 }\n",
        "pub fn answer() -> u32 { 42 }\n",
    );
    assert!(!apply_patch(&repo, &same).expect("noop").changed);
    std::fs::remove_dir_all(&base).ok();
}

#[cfg(unix)]
#[test]
fn apply_patch_refuses_symlinks() {
    let base = temp_dir("symlink");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let outside = base.join("outside.rs");
    std::fs::write(&outside, "outside\n").expect("write");
    std::os::unix::fs::symlink(&outside, repo.join("src/link.rs")).expect("symlink");
    let patch = ProposedPatch {
        path: "src/link.rs".into(),
        expected_sha256: sha256(b"outside\n"),
        replacement: "overwritten\n".into(),
    };
    assert_eq!(
        apply_patch(&repo, &patch).expect_err("symlink").code(),
        "symlink_denied"
    );
    assert_eq!(
        std::fs::read_to_string(&outside).expect("read"),
        "outside\n"
    );
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn run_task_denies_missing_and_denied_approval() {
    let base = temp_dir("approval");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = patch_for(&original, "changed\n");
    for approval in [Approval::Missing, Approval::Denied] {
        assert_eq!(
            run_task(&repo, "denied", &patch, approval, &CancelToken::new())
                .expect_err("denied")
                .code(),
            "approval_required"
        );
        assert!(!repo.join(".atto-worktrees/denied").exists());
    }
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        original
    );
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn run_task_isolates_changes_in_a_worktree() {
    let base = temp_dir("worktree");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    assert!(is_git_repository(&repo));
    assert!(is_clean(&repo).expect("clean"));
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = patch_for(&original, "pub fn answer() -> u32 { 42 }\n");
    let report = run_task(
        &repo,
        "task-1",
        &patch,
        Approval::Granted,
        &CancelToken::new(),
    )
    .expect("task");
    assert_eq!(report.status, ExitStatus::Success);
    assert_eq!(report.worktree, repo.join(".atto-worktrees/task-1"));
    assert_eq!(
        std::fs::read_to_string(report.worktree.join("src/lib.rs")).expect("read"),
        "pub fn answer() -> u32 { 42 }\n"
    );
    assert_eq!(
        std::fs::read_to_string(repo.join("src/lib.rs")).expect("read"),
        original
    );
    assert!(!is_clean(&report.worktree).expect("status"));
    let worktree = Worktree {
        repo: repo.clone(),
        path: report.worktree.clone(),
    };
    worktree.remove().expect("remove");
    assert!(!report.worktree.exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cancelled_task_does_not_modify_the_worktree() {
    let base = temp_dir("cancel");
    let Some(repo) = init_repo(&base) else {
        return;
    };
    let original = std::fs::read_to_string(repo.join("src/lib.rs")).expect("read");
    let patch = patch_for(&original, "cancelled\n");
    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        run_task(&repo, "cancel", &patch, Approval::Granted, &cancel)
            .expect_err("cancelled")
            .code(),
        "cancelled"
    );
    assert!(!repo.join(".atto-worktrees/cancel").exists());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn invalid_worktree_ids_and_missing_repos_are_rejected() {
    let base = temp_dir("ids");
    let not_repo = base.join("plain");
    std::fs::create_dir_all(&not_repo).expect("mkdir");
    assert_eq!(
        Worktree::create(&not_repo, "x")
            .expect_err("not repo")
            .code(),
        "not_a_repository"
    );
    let Some(repo) = init_repo(&base) else {
        return;
    };
    for id in ["", "../escape", "bad id", "a/b", "."] {
        assert_eq!(
            Worktree::create(&repo, id).expect_err("bad id").code(),
            "invalid_worktree_id"
        );
    }
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn review_contains_no_replacement_secrets() {
    let patch = patch_for("old", "let token = \"sk-abcdefgh12345678\";\n");
    let text = review(&patch);
    assert!(text.contains("src/lib.rs"));
    assert!(text.contains("replacement bytes"));
    assert!(!text.contains("sk-abcdefgh12345678"));
}

#[test]
fn prototype_preview_rejects_input_over_the_sample_bound() {
    assert_eq!(
        atto_code::preview("x".repeat(4_097)),
        Err(atto_code::CodeError::ReplacementTooLarge)
    );
    assert_eq!(
        atto_code::preview("sample edit".into()),
        Ok("sample edit".into())
    );
}
