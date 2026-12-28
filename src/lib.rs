//! Headless and terminal coding agent for [Atto Studio](https://github.com/atto-studio).
//!
//! This crate is the CLI-facing layer: it consumes the harness and agent runtime
//! contracts but adds no desktop dependencies. The implemented surface is a
//! deterministic, reviewable patch workflow:
//!
//! * a task runs inside an isolated Git worktree,
//! * every proposed patch names the exact expected content digest and is
//!   rejected when the file changed underneath it,
//! * noninteractive and CI runs fail closed unless approval was supplied,
//! * credentials are redacted from all output, and
//! * every step is cancellable through a cooperative token.
//!
//! Interactive chat streaming against a live model provider is not implemented
//! here; the provider layer lives in `atto-studio-models`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Maximum accepted patch file size.
pub const MAX_PATCH_BYTES: usize = 1_048_576;
/// Maximum replacement size.
pub const MAX_REPLACEMENT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum worktree identifier length.
pub const MAX_WORKTREE_ID: usize = 64;

/// Maximum sample length accepted by the compatibility preview helper.
pub const MAX_PREVIEW_BYTES: usize = 4_096;

/// Render a local scripted edit preview without touching files or executing
/// commands. Retained from the earlier prototype contract; the full workflow is
/// [`run_task`] plus [`apply_patch`].
///
/// # Errors
///
/// Returns [`CodeError::ReplacementTooLarge`] when `text` exceeds
/// [`MAX_PREVIEW_BYTES`]. The preview transforms nothing and performs no I/O.
pub fn preview(text: String) -> Result<String, CodeError> {
    if text.len() > MAX_PREVIEW_BYTES {
        return Err(CodeError::ReplacementTooLarge);
    }
    Ok(text)
}

/// Process exit status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExitStatus {
    /// The task completed successfully.
    Success,
    /// The task failed for an operational reason.
    Failure,
    /// Approval was missing or explicitly denied.
    Denied,
    /// The command line was invalid.
    Usage,
    /// Cancellation was observed.
    Cancelled,
}

impl ExitStatus {
    /// Numeric process exit code.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Success => 0,
            Self::Failure => 1,
            Self::Denied => 2,
            Self::Usage => 64,
            Self::Cancelled => 130,
        }
    }
}

/// Structured CLI errors. Messages never include file contents or secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodeError {
    /// Repository path is not a Git work tree.
    NotARepository,
    /// Worktree identifier is invalid.
    InvalidWorktreeId,
    /// Worktree already exists.
    WorktreeExists,
    /// Patch path is absolute or escapes the worktree.
    PathEscape,
    /// Patch file exceeds [`MAX_PATCH_BYTES`].
    PatchTooLarge,
    /// Patch JSON is malformed.
    PatchMalformed,
    /// Patch replacement exceeds [`MAX_REPLACEMENT_BYTES`].
    ReplacementTooLarge,
    /// The target file no longer matches the expected digest.
    StalePatch {
        /// Expected digest.
        expected: String,
        /// Actual digest.
        actual: String,
    },
    /// The target path is a symlink.
    SymlinkDenied,
    /// Approval is required.
    ApprovalRequired,
    /// Git invocation failed.
    GitFailed,
    /// Filesystem operation failed.
    Io,
    /// Cancellation was observed.
    Cancelled,
}

impl CodeError {
    /// Stable snake_case code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotARepository => "not_a_repository",
            Self::InvalidWorktreeId => "invalid_worktree_id",
            Self::WorktreeExists => "worktree_exists",
            Self::PathEscape => "path_escape",
            Self::PatchTooLarge => "patch_too_large",
            Self::PatchMalformed => "patch_malformed",
            Self::ReplacementTooLarge => "replacement_too_large",
            Self::StalePatch { .. } => "stale_patch",
            Self::SymlinkDenied => "symlink_denied",
            Self::ApprovalRequired => "approval_required",
            Self::GitFailed => "git_failed",
            Self::Io => "io",
            Self::Cancelled => "cancelled",
        }
    }

    /// Exit status that corresponds to this error.
    #[must_use]
    pub const fn exit_status(&self) -> ExitStatus {
        match self {
            Self::ApprovalRequired => ExitStatus::Denied,
            Self::Cancelled => ExitStatus::Cancelled,
            _ => ExitStatus::Failure,
        }
    }
}

impl fmt::Display for CodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StalePatch { expected, actual } => {
                write!(f, "stale patch: expected {expected}, found {actual}")
            }
            other => f.write_str(match other {
                Self::NotARepository => "not a git repository",
                Self::InvalidWorktreeId => "invalid worktree identifier",
                Self::WorktreeExists => "worktree already exists",
                Self::PathEscape => "patch path escapes the worktree",
                Self::PatchTooLarge => "patch file too large",
                Self::PatchMalformed => "patch is malformed",
                Self::ReplacementTooLarge => "replacement too large",
                Self::SymlinkDenied => "refusing to write through a symlink",
                Self::ApprovalRequired => "approval required for noninteractive run",
                Self::GitFailed => "git command failed",
                Self::Io => "filesystem error",
                Self::Cancelled => "cancelled",
                Self::StalePatch { .. } => "stale patch",
            }),
        }
    }
}

impl std::error::Error for CodeError {}

/// Cooperative cancellation shared between the CLI and running steps.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    /// Create a token.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Request cancellation.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Fail if cancellation was requested.
    pub fn check(&self) -> Result<(), CodeError> {
        if self.is_cancelled() {
            Err(CodeError::Cancelled)
        } else {
            Ok(())
        }
    }

    /// Cancellation driven by the existence of `path`.
    #[must_use]
    pub fn from_sentinel(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let token = Self::new();
        if path.exists() {
            token.cancel();
        }
        token
    }
}

/// Redact credentials and secret-looking tokens from text.
///
/// This is a defense-in-depth output filter, not a guarantee that arbitrary
/// content is safe to publish.
#[must_use]
pub fn redact(input: &str) -> String {
    let mut output = redact_env_values(input);
    for prefix in [
        "sk-",
        "sk_live_",
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "ghr_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AKIA",
    ] {
        output = redact_prefixed(&output, prefix);
    }
    output = redact_after(&output, "Bearer ");
    output = redact_after(&output, "Basic ");
    output
}

fn redact_env_values(input: &str) -> String {
    let mut output = input.to_string();
    for (name, value) in std::env::vars() {
        let upper = name.to_ascii_uppercase();
        let sensitive = [
            "SECRET",
            "TOKEN",
            "PASSWORD",
            "PASSWD",
            "API_KEY",
            "PRIVATE_KEY",
        ]
        .iter()
        .any(|marker| upper.contains(marker));
        if sensitive && value.len() >= 8 {
            output = output.replace(&value, "[REDACTED]");
        }
    }
    output
}

fn redact_prefixed(input: &str, prefix: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find(prefix) {
        let boundary = index == 0
            || rest[..index]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
        if !boundary {
            let split = index + prefix.len();
            output.push_str(&rest[..split]);
            rest = &rest[split..];
            continue;
        }
        output.push_str(&rest[..index]);
        output.push_str("[REDACTED]");
        let tail = &rest[index + prefix.len()..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    output.push_str(rest);
    output
}

fn redact_after(input: &str, marker: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find(marker) {
        output.push_str(&rest[..index + marker.len()]);
        output.push_str("[REDACTED]");
        let tail = &rest[index + marker.len()..];
        let end = tail
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',')
            .unwrap_or(tail.len());
        rest = &tail[end..];
    }
    output.push_str(rest);
    output
}

/// A reviewable file replacement proposed by a coding task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedPatch {
    /// Worktree-relative path.
    pub path: String,
    /// SHA-256 of the current file content.
    pub expected_sha256: String,
    /// Complete replacement content.
    pub replacement: String,
}

impl ProposedPatch {
    /// Parse and validate a patch document.
    pub fn parse(bytes: &[u8]) -> Result<Self, CodeError> {
        if bytes.len() > MAX_PATCH_BYTES {
            return Err(CodeError::PatchTooLarge);
        }
        let patch: Self = serde_json::from_slice(bytes).map_err(|_| CodeError::PatchMalformed)?;
        patch.validate()?;
        Ok(patch)
    }

    /// Validate the patch without touching the filesystem.
    pub fn validate(&self) -> Result<(), CodeError> {
        validate_relative_path(&self.path)?;
        if self.expected_sha256.len() != 64
            || !self.expected_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(CodeError::PatchMalformed);
        }
        if self.replacement.len() > MAX_REPLACEMENT_BYTES {
            return Err(CodeError::ReplacementTooLarge);
        }
        Ok(())
    }

    /// Digest of the replacement content.
    #[must_use]
    pub fn replacement_sha256(&self) -> String {
        hex(&Sha256::digest(self.replacement.as_bytes()))
    }
}

fn validate_relative_path(value: &str) -> Result<(), CodeError> {
    if value.is_empty() || value.len() > 1_024 {
        return Err(CodeError::PathEscape);
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(CodeError::PathEscape);
    }
    for component in path.components() {
        match component {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(CodeError::PathEscape),
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Outcome of applying a patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchOutcome {
    /// Worktree-relative path.
    pub path: String,
    /// Whether the content changed.
    pub changed: bool,
    /// Digest of the resulting content.
    pub sha256: String,
}

/// Apply a patch inside a worktree after re-checking the expected digest.
pub fn apply_patch(worktree: &Path, patch: &ProposedPatch) -> Result<PatchOutcome, CodeError> {
    patch.validate()?;
    let target = worktree.join(&patch.path);
    let metadata = std::fs::symlink_metadata(&target).map_err(|_| CodeError::Io)?;
    if metadata.file_type().is_symlink() {
        return Err(CodeError::SymlinkDenied);
    }
    let mut current = Vec::new();
    std::fs::File::open(&target)
        .and_then(|mut file| file.read_to_end(&mut current))
        .map_err(|_| CodeError::Io)?;
    let actual = hex(&Sha256::digest(&current));
    if actual != patch.expected_sha256.to_ascii_lowercase() {
        return Err(CodeError::StalePatch {
            expected: patch.expected_sha256.to_ascii_lowercase(),
            actual,
        });
    }
    let replacement = patch.replacement.as_bytes();
    if replacement == current.as_slice() {
        return Ok(PatchOutcome {
            path: patch.path.clone(),
            changed: false,
            sha256: actual,
        });
    }
    let parent = target.parent().ok_or(CodeError::PathEscape)?;
    let name = target.file_name().ok_or(CodeError::PathEscape)?;
    let temp = parent.join(format!(
        ".{}.atto-code-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    std::fs::write(&temp, replacement).map_err(|_| CodeError::Io)?;
    std::fs::rename(&temp, &target).map_err(|_| {
        std::fs::remove_file(&temp).ok();
        CodeError::Io
    })?;
    Ok(PatchOutcome {
        path: patch.path.clone(),
        changed: true,
        sha256: patch.replacement_sha256(),
    })
}

/// A Git worktree isolated from the caller's checkout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// Repository root.
    pub repo: PathBuf,
    /// Worktree path.
    pub path: PathBuf,
}

impl Worktree {
    /// Create a detached worktree at `.atto-worktrees/<id>` from `HEAD`.
    pub fn create(repo: impl AsRef<Path>, id: &str) -> Result<Self, CodeError> {
        let repo = repo.as_ref();
        if !is_git_repository(repo) {
            return Err(CodeError::NotARepository);
        }
        validate_worktree_id(id)?;
        let path = repo.join(".atto-worktrees").join(id);
        if path.exists() {
            return Err(CodeError::WorktreeExists);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| CodeError::Io)?;
        }
        // Prefer a repo-relative destination: Git for Windows rejects some
        // absolute Windows paths for nested worktrees. Fall back to the
        // absolute path if the relative form is refused.
        let relative = Path::new(".atto-worktrees").join(id);
        let add = |dest: &str| {
            run_git(
                repo,
                &[
                    "worktree".into(),
                    "add".into(),
                    "--detach".into(),
                    dest.into(),
                    "HEAD".into(),
                ],
            )
        };
        if add(&relative.to_string_lossy()).is_err() {
            add(&path.to_string_lossy())?;
        }
        Ok(Self {
            repo: repo.to_path_buf(),
            path,
        })
    }

    /// Remove the worktree, discarding its changes.
    pub fn remove(&self) -> Result<(), CodeError> {
        let remove = |dest: &str| {
            run_git(
                &self.repo,
                &[
                    "worktree".into(),
                    "remove".into(),
                    "--force".into(),
                    dest.into(),
                ],
            )
        };
        if let Ok(stripped) = self.path.strip_prefix(&self.repo) {
            if remove(&stripped.to_string_lossy()).is_ok() {
                return Ok(());
            }
        }
        remove(&self.path.to_string_lossy())?;
        Ok(())
    }
}

fn validate_worktree_id(id: &str) -> Result<(), CodeError> {
    if id.is_empty()
        || id.len() > MAX_WORKTREE_ID
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        || id == "."
        || id == ".."
    {
        return Err(CodeError::InvalidWorktreeId);
    }
    Ok(())
}

/// Whether `path` is inside a Git work tree.
#[must_use]
pub fn is_git_repository(path: &Path) -> bool {
    run_git(path, &["rev-parse".into(), "--is-inside-work-tree".into()])
        .map(|out| out.trim() == "true")
        .unwrap_or(false)
}

fn run_git(repo: &Path, args: &[String]) -> Result<String, CodeError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|_| CodeError::GitFailed)?;
    if !output.status.success() {
        return Err(CodeError::GitFailed);
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Check that the worktree has no unstaged or untracked changes.
pub fn is_clean(worktree: &Path) -> Result<bool, CodeError> {
    let status = run_git(
        worktree,
        &[
            "status".into(),
            "--porcelain".into(),
            "--untracked-files=normal".into(),
        ],
    )?;
    Ok(status.trim().is_empty())
}

/// Approval supplied for a patch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    /// The user approved the patch.
    Granted,
    /// The user declined the patch.
    Denied,
    /// No approval channel was available.
    Missing,
}

/// Enforce fail-closed approval for noninteractive execution.
pub fn require_approval(approval: Approval, interactive: bool) -> Result<(), CodeError> {
    match approval {
        Approval::Granted => Ok(()),
        Approval::Denied | Approval::Missing if interactive => Err(CodeError::ApprovalRequired),
        Approval::Denied | Approval::Missing => Err(CodeError::ApprovalRequired),
    }
}

/// Result of a complete coding task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskReport {
    /// Final status.
    pub status: ExitStatus,
    /// Patch outcome when a patch was applied.
    pub patch: Option<PatchOutcome>,
    /// Verification detail (no secrets).
    pub verification: String,
    /// Worktree that holds the applied change.
    pub worktree: PathBuf,
}

/// Run a deterministic coding task: create a worktree, apply one reviewed
/// patch, verify cleanliness, and optionally keep the worktree for inspection.
pub fn run_task(
    repo: &Path,
    worktree_id: &str,
    patch: &ProposedPatch,
    approval: Approval,
    cancel: &CancelToken,
) -> Result<TaskReport, CodeError> {
    cancel.check()?;
    require_approval(approval, false)?;
    let worktree = Worktree::create(repo, worktree_id)?;
    cancel.check()?;
    let outcome = apply_patch(&worktree.path, patch)?;
    cancel.check()?;
    let dirty = !is_clean(&worktree.path)?;
    Ok(TaskReport {
        status: ExitStatus::Success,
        patch: Some(outcome),
        verification: if dirty {
            "worktree has the expected applied change".into()
        } else {
            "no content change".into()
        },
        worktree: worktree.path,
    })
}

/// Render a short human-readable review of a patch.
#[must_use]
pub fn review(patch: &ProposedPatch) -> String {
    let mut lines = Vec::new();
    lines.push(format!("file: {}", patch.path));
    lines.push(format!("expected sha256: {}", patch.expected_sha256));
    lines.push(format!("replacement bytes: {}", patch.replacement.len()));
    lines.push(format!(
        "replacement sha256: {}",
        patch.replacement_sha256()
    ));
    lines.join("\n")
}
