# atto-code.rs

Headless and terminal coding agent for [Atto Studio](https://github.com/atto-studio).

> Status: local hardened scaffold of the headless coding workflow and `atto-code` CLI, verified against temporary Git repositories. Nothing is published; Linux CI passed on GitHub Actions; Windows and other non-host platforms are NOT_EXECUTED.

## Implementation status

- Isolated Git worktrees per task; argv-only `git` invocations.
- Proposed patches name the expected content digest and are rejected when the file changed underneath them.
- Noninteractive/CI runs fail closed without explicit approval; deterministic exit codes for review/apply outcomes.
- Cooperative cancellation and credential redaction from output.
- CLI supports review/apply flows with `--approve`/`--interactive` options.
- Compatibility `preview` helper from the earlier prototype contract: a bounded in-memory preview that performs no I/O or command execution.

## Build and test

Use a current stable Rust toolchain (verified with rustc/cargo 1.98.0):

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-targets --all-features
```

## Verification record

- Date: 2026-12-20
- Platform: macOS 26.6.2 arm64 (Apple Silicon)
- Toolchain: rustc 1.98.0 (88d9e12ae 2026-08-18), cargo 1.98.0 (797e8a9bc 2026-08-05)
- Implementation revision: `aa7f00c74ba5b32424da7622b5e8484ec8af7332` (this README status update is the following documentation-only commit)
- Source audit: no `LICENSE` file added (licensing pending); `#![forbid(unsafe_code)]`; crate lints deny `clippy::all` and `missing_docs`; shell-interpolation greps clean; `src` has no `unwrap`/`expect` (test code uses `expect` only in tests).
- Evidence labels: `VERIFIED` = command executed locally with the stated outcome; `FAILED` = executed and failed (none at final verification); `NOT_EXECUTED` = not run or not available.

| Check | Outcome |
| --- | --- |
| Formatting: `cargo fmt --all -- --check` | VERIFIED (pass) |
| Lints: `cargo clippy --all-targets --all-features -- -D warnings` | VERIFIED (pass) |
| Tests: `cargo test --all-targets --all-features` | VERIFIED (19 (11 in `tests/code.rs`, 8 in `tests/cli.rs`) passed, 0 failed) |
| GitHub Actions CI on `ubuntu-latest` | VERIFIED (run 50700503569 passed for revision `0814dcf141ed38cf02b937cee0106bce1ed7cd90`) |
| Windows builds/tests | NOT_EXECUTED (no Windows runner configured) |

## Known limitations and non-claims

- Interactive chat streaming against a live model provider is not implemented; provider adapters belong to `atto-studio-models`.
- Requires a Git executable in the host environment; only macOS arm64 was exercised.
- Linux CI passed on GitHub Actions; Windows execution is NOT_EXECUTED.


## Scope and ownership

CLI consumes shared harness; no desktop dependencies.

## Planned capabilities

- Interactive and noninteractive modes, streaming, patch review and exit codes.
- CI operation and worktree isolation.

## Security and correctness requirements

Noninteractive mode fails closed on missing approval; never expose credentials in output. Fail closed on invalid input or missing authorization. Record actionable errors without secrets.

## Initial acceptance criteria

Mock coding task in temporary Git repo; test denied commands, cancellation and exit status. Record exact source revisions, commands, platform and actual outcomes; distinguish VERIFIED, FAILED and NOT_EXECUTED.

## Dependencies and integration

- [Desktop IDE](https://github.com/atto-studio/atto-studio.rs)
- [Harness](https://github.com/atto-studio/atto-harness.rs)
- [Agent runtime](https://github.com/atto-studio/atto-agent.rs)
- [Internal protocol](https://github.com/atto-studio/atto-studio-protocol.rs)
- [Atto language and tooling](https://github.com/atto-lang): canonical syntax and upstream compiler services.

Links identify integration boundaries, not released dependencies. Pin compatible revisions once interfaces exist.

## Roadmap

1. Define architecture, interfaces and threat model.
2. Create minimal buildable scaffolding and deterministic fixtures.
3. Implement acceptance criteria and negative tests.
4. Qualify applicable macOS, Linux and Windows targets, including ARM64 and x86-64, before claiming support.

## Contributing and licensing

Use focused pull requests with reproducible evidence. Do not commit secrets or private source. Report suspected vulnerabilities privately to maintainers rather than publishing exploit details. License selection and a dedicated disclosure channel remain pending; public visibility is not a license grant.
