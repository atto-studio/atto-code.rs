# atto-code.rs architecture

Status: design notes for the current prototype. The README remains the
authority on scope.

## Role in the workspace

`atto-code` is the headless coding-agent slice of the stack: a library
(`preview`, patch application, worktree isolation, redaction) and a CLI
binary that composes them into a process contract a shell can rely on.

## The library

```rust
pub fn preview(text: String) -> Result<String, CodeError>
```

`preview` is the smallest entry point: it passes the text through and
enforces a 4096-byte ceiling. The interesting properties:

- Empty input is a success (`Ok("")`) — an empty string is a real sample.
- 4096 bytes is accepted; 4097 is `CodeError::ReplacementTooLarge`.
- The function is total: every failure mode is a `CodeError` variant.

`CodeError` carries two stable surfaces:

- `code()` — a snake_case string (`not_a_repository`, `patch_too_large`,
  `stale_patch`, …) used on stderr so scripts can match on it.
- `exit_status()` — the process exit class: `Success` (0), `Failure` (1),
  `Denied` (2), `Usage` (64), `Cancelled` (130).

The larger library surface supports the `apply` command:
`ProposedPatch` (parses and re-validates a patch against its expected
SHA-256), `Worktree` (detached isolation), `CancelToken` (cancellation
driven by a sentinel file), `Approval` / `require_approval` (fail-closed
noninteractive runs), `run_task` (apply + verify + report), `is_clean` /
`is_git_repository`, and `redact` (hides token-shaped values and sensitive
environment values from anything printed).

## The CLI

```
atto-code apply --repo <DIR> --patch <FILE> [--approve] [--interactive]
                [--worktree-id <ID>] [--cancel-file <FILE>] [--keep]
atto-code check --repo <DIR>
atto-code --help
atto-code --version
```

| Situation | stdout | stderr | Exit |
|---|---|---|---|
| No arguments / unknown command | — | usage | 64 |
| `--version` | `atto-code <version>` | — | 0 |
| `check` on a clean repo | `clean` | — | 0 |
| `check` on a dirty repo | `dirty` | — | 1 |
| `apply` denied approval | — | `denied` code | 2 |
| Domain failure | — | `atto-code: <code>: <message>` | 1 |
| Cancelled | — | `atto-code: cancelled: …` | 130 |

Errors on stderr always have the shape `atto-code: <code>: <message>`,
where `<code>` is the stable snake_case code and `<message>` is redacted.
The process contract is pinned in `tests/contract.rs` via
`env!("CARGO_BIN_EXE_atto-code")`, so a change to exit codes or output
shape must update a test.

## Design rules

- **Stable error codes on stderr.** Scripts match on `not_a_repository`,
  not on prose. Debug formatting of raw values never reaches the terminal
  unredacted.
- **Exit codes carry the failure class.** 64 = usage (the caller is wrong),
  1 = domain failure, 2 = approval denied, 130 = cancelled, 0 = success.
  No exit code means "something went wrong" generically.
- **Fail closed.** Noninteractive `apply` without `--approve` is denied
  (exit 2); a stale patch SHA-256 stops the apply rather than forcing it.
- **Redaction is defense in depth.** `redact` filters token-shaped values
  and sensitive environment values from every string the CLI prints, but
  is not a guarantee that arbitrary content is safe to publish.

## Consumers

- Shell users and scripts (the CLI).
- `atto-studio-integration.rs` exercises the same crates at library level.