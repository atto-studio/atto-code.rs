//! `atto-code` command-line entry point.

use atto_code::{
    is_clean, is_git_repository, redact, require_approval, review, run_task, Approval, CancelToken,
    CodeError, ExitStatus, ProposedPatch, Worktree,
};
use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;

const USAGE: &str = "\
atto-code - headless coding agent for Atto Studio

USAGE:
    atto-code apply --repo <DIR> --patch <FILE> [--approve] [--interactive]
                    [--worktree-id <ID>] [--cancel-file <FILE>] [--keep]
    atto-code check --repo <DIR>
    atto-code --help
    atto-code --version

apply:
    Creates a detached Git worktree, re-validates the patch against the
    expected SHA-256, applies it atomically, and reports the result.
    Noninteractive runs fail closed (exit 2) unless --approve is given.

check:
    Exits 1 when the repository has uncommitted changes, 0 when clean.

Exit codes: 0 success, 1 failure, 2 denied, 64 usage, 130 cancelled.
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let status = match dispatch(&args) {
        Ok(status) => status,
        Err(error) => {
            eprintln!(
                "atto-code: {}: {}",
                error.code(),
                redact(&error.to_string())
            );
            error.exit_status()
        }
    };
    std::process::exit(status.code());
}

fn dispatch(args: &[String]) -> Result<ExitStatus, CodeError> {
    match args.first().map(String::as_str) {
        Some("--help" | "-h" | "help") => {
            print!("{USAGE}");
            Ok(ExitStatus::Success)
        }
        Some("--version" | "-V" | "version") => {
            println!("atto-code {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitStatus::Success)
        }
        Some("apply") => apply(&args[1..]),
        Some("check") => check(&args[1..]),
        Some(other) => {
            eprintln!("atto-code: unknown command {:?}", redact(other));
            eprintln!("{USAGE}");
            Ok(ExitStatus::Usage)
        }
        None => {
            eprintln!("{USAGE}");
            Ok(ExitStatus::Usage)
        }
    }
}

#[derive(Default)]
struct ApplyArgs {
    repo: Option<PathBuf>,
    patch: Option<PathBuf>,
    worktree_id: Option<String>,
    approve: bool,
    interactive: bool,
    cancel_file: Option<PathBuf>,
    keep: bool,
}

fn parse_apply(args: &[String]) -> Option<ApplyArgs> {
    let mut parsed = ApplyArgs::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--repo" => {
                index += 1;
                parsed.repo = Some(PathBuf::from(args.get(index)?.as_str()));
            }
            "--patch" => {
                index += 1;
                parsed.patch = Some(PathBuf::from(args.get(index)?.as_str()));
            }
            "--worktree-id" => {
                index += 1;
                parsed.worktree_id = Some(args.get(index)?.clone());
            }
            "--cancel-file" => {
                index += 1;
                parsed.cancel_file = Some(PathBuf::from(args.get(index)?.as_str()));
            }
            "--approve" => parsed.approve = true,
            "--interactive" => parsed.interactive = true,
            "--keep" => parsed.keep = true,
            other => {
                eprintln!("atto-code: unknown option {:?}", redact(other));
                return None;
            }
        }
        index += 1;
    }
    Some(parsed)
}

fn apply(args: &[String]) -> Result<ExitStatus, CodeError> {
    let Some(parsed) = parse_apply(args) else {
        eprintln!("{USAGE}");
        return Ok(ExitStatus::Usage);
    };
    let repo = parsed.repo.unwrap_or_else(|| PathBuf::from("."));
    let Some(patch_path) = parsed.patch else {
        eprintln!("atto-code: --patch is required");
        return Ok(ExitStatus::Usage);
    };
    if !is_git_repository(&repo) {
        return Err(CodeError::NotARepository);
    }
    let bytes = std::fs::read(&patch_path).map_err(|_| CodeError::Io)?;
    let patch = ProposedPatch::parse(&bytes)?;
    let cancel = parsed
        .cancel_file
        .map_or_else(CancelToken::new, CancelToken::from_sentinel);
    cancel.check()?;

    println!("{}", redact(&review(&patch)));

    let approval = if parsed.approve {
        Approval::Granted
    } else if parsed.interactive {
        prompt_approval()?
    } else {
        Approval::Missing
    };
    require_approval(approval, parsed.interactive)?;

    let worktree_id = parsed
        .worktree_id
        .unwrap_or_else(|| format!("task-{}", std::process::id()));
    let report = run_task(&repo, &worktree_id, &patch, approval, &cancel)?;
    if let Some(outcome) = &report.patch {
        println!(
            "applied {} (changed={}, sha256={})",
            redact(&outcome.path),
            outcome.changed,
            outcome.sha256
        );
    }
    println!("verification: {}", redact(&report.verification));
    if !parsed.keep {
        let worktree = Worktree {
            repo,
            path: report.worktree,
        };
        worktree.remove()?;
    }
    Ok(report.status)
}

fn prompt_approval() -> Result<Approval, CodeError> {
    if !std::io::stdin().is_terminal() {
        return Ok(Approval::Missing);
    }
    print!("apply this patch? [y/N] ");
    std::io::stdout().flush().map_err(|_| CodeError::Io)?;
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|_| CodeError::Io)?;
    let answer = line.trim().to_ascii_lowercase();
    if answer == "y" || answer == "yes" {
        Ok(Approval::Granted)
    } else {
        Ok(Approval::Denied)
    }
}

fn check(args: &[String]) -> Result<ExitStatus, CodeError> {
    let mut repo = PathBuf::from(".");
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--repo" => {
                index += 1;
                repo = PathBuf::from(args.get(index).ok_or(CodeError::Io)?.as_str());
            }
            other => {
                eprintln!("atto-code: unknown option {:?}", redact(other));
                return Ok(ExitStatus::Usage);
            }
        }
        index += 1;
    }
    if !is_git_repository(&repo) {
        return Err(CodeError::NotARepository);
    }
    if is_clean(&repo)? {
        println!("clean");
        Ok(ExitStatus::Success)
    } else {
        println!("dirty");
        Ok(ExitStatus::Failure)
    }
}
