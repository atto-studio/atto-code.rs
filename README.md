# atto-code.rs

Headless and terminal coding agent for [Atto Studio](https://github.com/atto-studio).

**Rust prototype.** Run `cargo run -- 'sample edit'` for an escaped preview using a scripted local provider. The CLI does not execute commands or change files. The broader capabilities and acceptance criteria below remain design goals.

## Local checks

With stable Rust and Cargo installed, run `cargo test --all-targets` from the repository root. The first build fetches pinned Git dependencies.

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
