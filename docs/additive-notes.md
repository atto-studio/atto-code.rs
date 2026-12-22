# Additive notes

This crate (`atto-code`) gained additive-only coverage in
`tests/additive_contracts.rs`. No existing source, manifest, or documentation
was modified; the new tests exercise only the public API and pin behaviour
observed in the current implementation.

## What the crate does

Headless coding agent: patch validation, redaction, approval and worktrees.

## Behaviour pinned by the additive tests

- Redaction replaces prefixed secrets and bearer tokens with `[REDACTED]`; approval is fail-closed in both interactive and non-interactive modes.
- Boundary values are tested at the documented limits (empty, oversized,
  traversal, and malformed inputs are rejected fail-closed).
- Error paths return structured errors rather than panicking.

## Running

```sh
cargo test --test additive_contracts
cargo clippy --all-targets --all-features -- -D warnings
```

## Future work

- Windows execution is not yet exercised (NOT_EXECUTED in the README).
- Licensing and `publish = false` status are pending upstream decisions.
